//! The 0.2.0 request baseline: for a fixed set of inputs, the exact chat request body
//! the app sends. Later versions must send the same bytes for the same inputs.
//!
//! Each case is a pair of files in `tests/fixtures/baseline-0.2.0/`:
//! `<case>.input.json` (what the app was given) and `<case>.request.json` (the body on
//! the wire, byte for byte). To regenerate after an intended change, run
//! `STUDYPAL_BLESS_BASELINE=1 cargo test baseline` and review the diff.

use super::*;
use std::path::PathBuf;
use studypal_harness::agent::context::AnsweredTurn;
use studypal_harness::modules::tutor::{DEFAULT_STYLE, LEGACY_STYLE, STYLES};
use studypal_harness::registry::capability::Kind;
use studypal_harness::testing::{FakeProvider, Script};

/// Tiny stand-ins for camera frames and photos. They are not real images.
const PAGE: &str = "data:image/jpeg;base64,cGFnZS0x";
const PAGE_2: &str = "data:image/jpeg;base64,cGFnZS0y";
const ROI: &str = "data:image/jpeg;base64,cm9pLTE=";
const PHOTO: &str = "data:image/png;base64,cGhvdG8tMQ==";
const PHOTO_2: &str = "data:image/webp;base64,cGhvdG8tMg==";

#[derive(Deserialize)]
pub(super) struct Case {
    /// `live` (camera session: spoken or typed) or `text` (the chat page).
    mode: String,
    options: Options,
    /// The history the page hands over: all earlier chat messages, or a live
    /// session's starting history.
    #[serde(default)]
    history: Vec<Previous>,
    /// Questions answered earlier in this live session, in order.
    #[serde(default)]
    events: Vec<Event>,
    question: String,
    scene: Scene,
}

#[derive(Deserialize)]
struct Event {
    question: String,
    answer: String,
    scene: Scene,
}

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/baseline-0.2.0")
}

/// The request body as the app puts it on the wire.
pub(super) fn wire(case: &Case) -> Result<Vec<u8>> {
    turn_wire(case, None)
}

/// The history the turn is given: the chat page's pairs, or a live session's history
/// after the questions answered in it.
fn turns(case: &Case) -> Result<(Kind, Vec<AnsweredTurn>)> {
    Ok(match case.mode.as_str() {
        "live" => {
            let mut history = crate::live_turn::LiveHistory::new(case.history.clone());
            for event in &case.events {
                history.turn_page(event.scene.page_id);
                history.push(AnsweredTurn::from_scene(
                    0,
                    event.question.clone(),
                    event.answer.clone(),
                    &event.scene,
                ));
            }
            history.turn_page(case.scene.page_id);
            (Kind::Live, history.snapshot())
        }
        "text" => (Kind::Text, crate::tutor_turn::previous_turns(&case.history)),
        other => anyhow::bail!("unknown mode {other}"),
    })
}

/// The request a question sends through the harness (H-14a text, H-14b live), from the
/// same input. With `speech`, the student's audio is on and `read_aloud` may be offered.
pub(super) fn turn_wire(case: &Case, speech: Option<Arc<SpeechQueue>>) -> Result<Vec<u8>> {
    let selection = crate::tutor_turn::selection(&case.options).map_err(anyhow::Error::msg)?;
    let fake = FakeProvider::with([Script::answer(
        r#"{"sentences":[{"display":"好。","speech":"好。"}]}"#,
    )]);
    let (kind, history) = turns(case)?;
    let input = crate::tutor_turn::TutorTurn {
        options: &case.options,
        kind,
        conversation: "baseline",
        question: &case.question,
        scene: &case.scene,
        history: &history,
        voice: speech.map(|queue| crate::tutor_turn::Voice {
            queue,
            mute: CancellationToken::new(),
        }),
        started: Instant::now(),
        offset_ms: 0,
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(crate::tutor_turn::run(
            &fake,
            &selection,
            input,
            Arc::new(|_: &str, _: Value| {}),
            None,
            &CancellationToken::new(),
        ))
        .ok();
    let sent = fake.requests();
    ensure!(sent.len() == 1, "the turn sent {} requests", sent.len());
    Ok(serde_json::to_vec(&sent[0].body(&selection.wire))?)
}

/// What the settings page sends for a built-in profile.
pub(super) fn preset(prompt: &str) -> String {
    prompt.trim().replace("\r\n", "\n")
}

fn official(prompt: &str) -> Value {
    json!({
        "apis": {"chat": {"url": "https://api.deepseek.com", "model": "", "key": ""}},
        "systemPrompt": prompt,
        "preferences": "",
        "wakeWords": ["小派"],
    })
}

fn compatible(prompt: &str) -> Value {
    json!({
        "apis": {"chat": {"url": "https://llm.example.com/v1", "model": "example-vision-1", "key": ""}},
        "systemPrompt": prompt,
        "preferences": "我是高二学生，物理比较弱。讲题时多画受力分析。",
        "wakeWords": ["小派", "Hey Pal"],
    })
}

fn scene(page_id: u64) -> Value {
    json!({"page_id": page_id})
}

fn attachment(name: &str, images: &[&str], text: &str) -> Value {
    json!({"name": name, "images": images, "text": text})
}

fn pair(i: usize) -> Value {
    json!([
        format!("第 {i} 个问题是什么意思？"),
        format!("这是第 {i} 个回答。")
    ])
}

fn pair_with(i: usize, files: Value) -> Value {
    json!([
        format!("第 {i} 张图里这一步对吗？"),
        format!("第 {i} 张图的这一步是对的。"),
        files
    ])
}

fn event(i: usize, scene: Value) -> Value {
    json!({"question": format!("这一步第 {i} 次怎么做？"), "answer": format!("第 {i} 次：先移项。"), "scene": scene})
}

/// Every case, by name. The inputs are written next to the requests.
fn cases() -> Vec<(String, Value)> {
    let auto = preset(DEFAULT_STYLE);
    let mut cases = Vec::new();
    for (index, (_, prompt)) in STYLES.iter().enumerate() {
        let name = ["auto", "hints", "mistakes", "answer", "teach", "review"][index];
        cases.push((
            format!("text-style-{name}"),
            json!({"mode": "text", "options": official(&preset(prompt)),
                   "question": "这道题第二步为什么要两边同时除以 3？", "scene": scene(0)}),
        ));
    }
    cases.push((
        "text-style-legacy".into(),
        json!({"mode": "text", "options": official(&preset(LEGACY_STYLE)),
               "question": "这道题第二步为什么要两边同时除以 3？", "scene": scene(0)}),
    ));
    cases.push((
        "text-custom-prompt".into(),
        json!({"mode": "text",
               "options": compatible("你是一位耐心的物理老师。\n先问我卡在哪里，再一步步提示，不要直接给答案。"),
               "question": "小派，斜面上的物块为什么会下滑？", "scene": scene(0)}),
    ));
    cases.push((
        "text-english".into(),
        json!({"mode": "text", "options": official(&auto),
               "question": "Why do we divide both sides by 3 here?", "scene": scene(0)}),
    ));
    cases.push((
        "text-history".into(),
        json!({"mode": "text", "options": official(&auto),
               "history": [pair(1), pair_with(2, json!([attachment("题图.png", &[PHOTO], "")])), pair(3)],
               "question": "那第三步呢？", "scene": scene(0)}),
    ));
    let mut long: Vec<Value> = (1..=14).map(pair).collect();
    long[1] = pair_with(2, json!([attachment("旧题图.png", &[PHOTO], "")]));
    long[7] = pair_with(8, json!([attachment("错题.png", &[PHOTO_2], "")]));
    long[10] = pair_with(
        11,
        json!([attachment("讲义.pdf", &[PHOTO], "第 1 页\n一元一次方程")]),
    );
    cases.push((
        "text-history-window".into(),
        json!({"mode": "text", "options": official(&auto), "history": long,
               "question": "总结一下刚才这几题的方法。", "scene": scene(0)}),
    ));
    cases.push((
        "text-attachments".into(),
        json!({"mode": "text", "options": compatible(&auto),
               "question": "帮我看看这两道题哪里错了。",
               "scene": {"page_id": 0, "attachments": [
                   attachment("作业.jpg", &[PHOTO, PHOTO_2], ""),
                   attachment("错题本.pdf", &[], "第 3 题：解方程 2x + 1 = 7，我得 x = 4。")]}}),
    ));
    cases.push((
        "live-example".into(),
        json!({"mode": "live", "options": official(&auto),
               "question": "这一步怎么来的？", "scene": {"page_id": 0, "example": true}}),
    ));
    cases.push((
        "live-page-roi".into(),
        json!({"mode": "live", "options": official(&auto),
               "question": "我指的这一步对吗？", "scene": {"page_id": 1, "page": PAGE, "roi": ROI}}),
    ));
    cases.push((
        "live-page-only".into(),
        json!({"mode": "live", "options": compatible(&auto),
               "question": "这页第一题怎么做？", "scene": {"page_id": 1, "page": PAGE}}),
    ));
    cases.push((
        "live-attachments-only".into(),
        json!({"mode": "live", "options": official(&auto),
               "question": "看一下我发的这张图。",
               "scene": {"page_id": 0, "attachments": [attachment("拍照.jpg", &[PHOTO], "")]}}),
    ));
    cases.push((
        "live-no-image".into(),
        json!({"mode": "live", "options": official(&auto),
               "question": "什么是一元一次方程？", "scene": scene(0)}),
    ));
    cases.push((
        "live-english".into(),
        json!({"mode": "live", "options": official(&auto),
               "question": "Is this step right?", "scene": {"page_id": 1, "page": PAGE, "roi": ROI}}),
    ));
    cases.push((
        "live-history-window".into(),
        json!({"mode": "live", "options": official(&auto),
               "history": (1..=7).map(pair).collect::<Vec<_>>(),
               "events": [event(1, json!({"page_id": 1, "page": PAGE})),
                          event(2, json!({"page_id": 1, "page": PAGE, "roi": ROI})),
                          event(3, json!({"page_id": 1}))],
               "question": "那下一步呢？", "scene": {"page_id": 1, "page": PAGE, "roi": ROI}}),
    ));
    cases.push((
        "live-page-turn".into(),
        json!({"mode": "live", "options": official(&auto),
               "events": [event(1, json!({"page_id": 1, "page": PAGE})),
                          event(2, json!({"page_id": 1, "page": PAGE}))],
               "question": "这一页第一题呢？", "scene": {"page_id": 2, "page": PAGE_2}}),
    ));
    cases.push((
        "live-page-lost".into(),
        json!({"mode": "live", "options": official(&auto),
               "events": [event(1, json!({"page_id": 1, "page": PAGE}))],
               "question": "刚才那题再讲一遍。", "scene": scene(0)}),
    ));
    cases.push((
        "live-older-attachment".into(),
        json!({"mode": "live", "options": official(&auto),
               "events": [event(1, json!({"page_id": 0, "attachments": [attachment("题目.png", &[PHOTO], "")]})),
                          event(2, json!({"page_id": 0})),
                          event(3, json!({"page_id": 0}))],
               "question": "回到刚才那张图，第二问呢？", "scene": scene(0)}),
    ));
    cases.push((
        "live-newer-pictures".into(),
        json!({"mode": "live", "options": official(&auto),
               "history": [pair_with(1, json!([attachment("旧图.png", &[PHOTO_2], "")]))],
               "events": [event(1, json!({"page_id": 1, "page": PAGE}))],
               "question": "继续。", "scene": scene(1)}),
    ));
    cases
}

fn input_path(name: &str) -> PathBuf {
    folder().join(format!("{name}.input.json"))
}

fn request_path(name: &str) -> PathBuf {
    folder().join(format!("{name}.request.json"))
}

/// Where two byte strings first differ, with a little context, for a readable failure.
pub(super) fn first_difference(expected: &[u8], actual: &[u8]) -> String {
    let at = expected
        .iter()
        .zip(actual)
        .position(|(a, b)| a != b)
        .unwrap_or(expected.len().min(actual.len()));
    let around = |bytes: &[u8]| {
        let start = at.saturating_sub(60);
        String::from_utf8_lossy(&bytes[start..(at + 60).min(bytes.len())]).into_owned()
    };
    format!(
        "first difference at byte {at}\n expected: …{}…\n   actual: …{}…",
        around(expected),
        around(actual)
    )
}

#[test]
fn baseline_requests_match() -> Result<()> {
    let cases = cases();
    if std::env::var_os("STUDYPAL_BLESS_BASELINE").is_some() {
        let folder = folder();
        if folder.exists() {
            std::fs::remove_dir_all(&folder)?;
        }
        std::fs::create_dir_all(&folder)?;
        for (name, input) in &cases {
            let case: Case = serde_json::from_value(input.clone())?;
            std::fs::write(
                input_path(name),
                serde_json::to_string_pretty(input)? + "\n",
            )?;
            std::fs::write(request_path(name), wire(&case)?)?;
        }
    }
    let mut stored: Vec<String> = std::fs::read_dir(folder())?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".input.json").map(str::to_owned)
        })
        .collect();
    stored.sort();
    let mut names: Vec<String> = cases.iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    assert_eq!(stored, names, "the fixture folder and the case list differ");
    for (name, input) in &cases {
        let text = std::fs::read_to_string(input_path(name))?;
        let saved: Value = serde_json::from_str(&text)?;
        assert_eq!(&saved, input, "{name}: the stored input changed");
        let case: Case = serde_json::from_str(&text)?;
        let expected = std::fs::read(request_path(name))?;
        let actual = wire(&case)?;
        assert!(
            expected == actual,
            "{name}: the request differs from the 0.2.0 baseline; {}",
            first_difference(&expected, &actual)
        );
    }
    Ok(())
}

#[test]
fn live_history_rules() {
    use crate::live_turn::LiveHistory;
    let pair = |q: &str, files: usize| {
        Previous(
            q.into(),
            "答".into(),
            (0..files)
                .map(|_| Attachment {
                    name: "图".into(),
                    images: vec![PHOTO.into()],
                    text: String::new(),
                })
                .collect(),
        )
    };
    let answered = |q: &str, files: usize| {
        let Previous(question, answer, attachments) = pair(q, files);
        AnsweredTurn {
            seq: 0,
            page_id: 0,
            question,
            answer,
            attachments,
        }
    };
    let questions = |history: &LiveHistory| -> Vec<String> {
        history.turns().iter().map(|t| t.question.clone()).collect()
    };
    let mut history = LiveHistory::new((0..7).map(|i| pair(&i.to_string(), 0)).collect());
    assert_eq!(questions(&history), ["2", "3", "4", "5", "6"]);
    history.push(answered("7", 1));
    assert_eq!(questions(&history), ["3", "4", "5", "6", "7"]);
    history.push(answered("8", 1));
    assert!(
        history.turns()[3].attachments.is_empty(),
        "older pictures are dropped"
    );
    assert_eq!(history.turns()[4].attachments.len(), 1);
    history.push(answered("9", 0));
    assert_eq!(
        history.turns()[3].attachments.len(),
        1,
        "a reply without pictures keeps them"
    );
    history.turn_page(4);
    history.turn_page(0);
    history.turn_page(4);
    assert_eq!(
        history.turns().len(),
        5,
        "losing the page is not a new page"
    );
    history.turn_page(5);
    assert!(history.turns().is_empty(), "a new page starts afresh");
}

/// With the student's audio on, DeepSeek's own API also gets `read_aloud` and keeps JSON
/// mode; without it the body is the 0.2.0 one. Every other service gets no tools at all.
#[test]
fn read_aloud_is_offered_only_on_deepseek() -> Result<()> {
    use studypal_harness::channels::endpoint::Endpoint as SpeechEndpoint;
    let mut tried = 0;
    for (name, input) in cases() {
        let case: Case = serde_json::from_value(input)?;
        if case.mode != "text" {
            continue;
        }
        // An unset voice fails before sending anything: no network in tests.
        let voice = Synthesizer::new(reqwest::Client::new(), SpeechEndpoint::default(), "");
        let actual = turn_wire(&case, Some(Arc::new(SpeechQueue::new(voice))))?;
        let expected = std::fs::read(request_path(&name))?;
        let mut body: Value = serde_json::from_slice(&actual)?;
        if case.options.apis.chat.official()? {
            assert_eq!(body["tools"][0]["function"]["name"], "read_aloud", "{name}");
            assert_eq!(body["tool_choice"], "auto", "{name}");
            assert_eq!(
                body["response_format"],
                json!({"type": "json_object"}),
                "{name}"
            );
            let fields = body.as_object_mut().unwrap();
            fields.remove("tools");
            fields.remove("tool_choice");
            assert!(
                serde_json::to_vec(&body)? == expected,
                "{name}: only the tools may be added"
            );
        } else {
            assert!(
                actual == expected,
                "{name}: {}",
                first_difference(&expected, &actual)
            );
        }
        tried += 1;
    }
    assert_eq!(tried, 12);
    Ok(())
}
