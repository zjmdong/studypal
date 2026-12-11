//! The chat page must not notice the move to the harness: for the same streamed answer,
//! the events of the old path (0.2.0's `reply`) and the new one are the same: kinds,
//! captions with their separators, audio, order and the end, with `ms` only checked to
//! never go back. Both paths talk to the same local mock chat and speech service.
//!
//! The old path's events are kept in `tests/fixtures/text-events-0.2.0.json`, so the
//! comparison still holds once the old path is removed (H-14b). The file is written
//! from the old path when it is missing.

use super::*;
use crate::test_server::*;
use std::path::PathBuf;
use std::time::Duration;

struct Case {
    name: &'static str,
    script: Script,
    speak: bool,
    /// Stop the answer when its first caption arrives.
    stop_at_first: bool,
}

const QUESTION: &str = "这道题第二步为什么要两边同时除以 3？";

fn history() -> Vec<Previous> {
    vec![Previous(
        "先看第一步。".into(),
        "第一步是移项。".into(),
        Vec::new(),
    )]
}

fn answer() -> String {
    json!({"sentences": [
        {"display": "因为要把 $x$ 的系数化成 1。", "speech": "因为要把 x 的系数化成一。"},
        {"display": "### 小结", "speech": "小结一下。"},
        {"display": "- 两边同时除以 **3**\n- 得到 $x = 2$", "speech": "两边同时除以三，得到 x 等于二。"},
        {"display": "小派觉得你已经会了。", "speech": "小派觉得你已经会了。"}
    ]})
    .to_string()
}

fn cases() -> Vec<Case> {
    let answer = answer();
    let half = answer.chars().count() / 2;
    let first_half: String = answer.chars().take(half).collect();
    let stalled = {
        let mut pieces = chunks(&first_half, 12);
        pieces.last_mut().unwrap().1 = Duration::from_secs(3);
        pieces.extend(chunks(&answer.chars().skip(half).collect::<String>(), 12));
        pieces
    };
    vec![
        Case {
            name: "speech-on",
            script: Script::stream(chunks(&answer, 9), Some("stop")),
            speak: true,
            stop_at_first: false,
        },
        Case {
            name: "speech-off",
            script: Script::stream(chunks(&answer, 9), Some("stop")),
            speak: false,
            stop_at_first: false,
        },
        Case {
            name: "stopped",
            script: Script::stream(stalled, Some("stop")),
            speak: false,
            stop_at_first: true,
        },
        Case {
            name: "cut-off",
            script: Script::stream(chunks(&first_half, 9), Some("length")),
            speak: false,
            stop_at_first: false,
        },
        Case {
            name: "connection-ended",
            script: Script::stream(chunks(&first_half, 9), None),
            speak: false,
            stop_at_first: false,
        },
        Case {
            name: "empty-sentence",
            script: Script::stream(
                chunks(
                    r#"{"sentences":[{"display":"好。","speech":"好。"},{"display":"","speech":""}]}"#,
                    9,
                ),
                Some("stop"),
            ),
            speak: true,
            stop_at_first: false,
        },
    ]
}

fn sink(
    events: &Arc<Events>,
    stop: Option<CancellationToken>,
) -> impl Fn(&str, Value) + Send + Sync + 'static {
    let events = events.clone();
    move |kind: &str, data: Value| {
        events.push(kind, data);
        if kind == "answer" {
            if let Some(stop) = &stop {
                stop.cancel();
            }
        }
    }
}

/// 0.2.0's `ask_text`: `reply` with the last ten pairs, `complete` when it returns.
async fn old_path(case: &Case) -> Recording {
    let cloud = Cloud::new(options(&serve(case.script.clone()))).unwrap();
    let events = Arc::new(Events::default());
    let cancel = CancellationToken::new();
    let notify = sink(&events, case.stop_at_first.then(|| cancel.clone()));
    let speech = crate::cloud::speech_token(case.speak);
    let pairs = history();
    let scene = Scene::default();
    let result = tokio::select! {
        _ = cancel.cancelled() => Ok(None),
        result = cloud.reply(QUESTION, &scene, &pairs, &speech, 0, &notify) => {
            result.map(Some).map_err(|e| format!("{e:#}"))
        }
    };
    let end = match result {
        Ok(Some(_)) => {
            notify("complete", json!({}));
            "complete".to_owned()
        }
        Ok(None) => "cancelled".to_owned(),
        Err(message) => message,
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    events.recording(end)
}

/// The new `ask_text`: the harness turn, `complete` once it completed.
async fn new_path(case: &Case) -> Recording {
    let cloud = Cloud::new(options(&serve(case.script.clone()))).unwrap();
    let events = Arc::new(Events::default());
    let cancel = CancellationToken::new();
    let notify = sink(&events, case.stop_at_first.then(|| cancel.clone()));
    let notify: Notify = Arc::new(notify);
    let pairs = history();
    let scene = Scene::default();
    let ask = TextQuestion {
        question: QUESTION,
        scene: &scene,
        history: &pairs,
        speak: case.speak,
    };
    let result = answer_text(&cloud, ask, notify.clone(), None, &cancel).await;
    let end = match result {
        Ok(TurnStatus::Completed) => {
            notify("complete", json!({}));
            "complete".to_owned()
        }
        Ok(_) => "cancelled".to_owned(),
        Err(message) => message,
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    events.recording(end)
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text-events-0.2.0.json")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chat_page_sees_the_same_events() {
    let cases = cases();
    let mut old = serde_json::Map::new();
    for case in &cases {
        old.insert(
            case.name.into(),
            serde_json::to_value(old_path(case).await).unwrap(),
        );
    }
    if !fixture().exists() {
        let text = serde_json::to_string_pretty(&old).unwrap() + "\n";
        std::fs::write(fixture(), text).unwrap();
    }
    let recorded: serde_json::Map<String, Value> =
        serde_json::from_slice(&std::fs::read(fixture()).unwrap()).unwrap();
    assert_eq!(
        recorded, old,
        "the old path no longer matches its recording"
    );
    for case in &cases {
        let expected: Recording = serde_json::from_value(recorded[case.name].clone()).unwrap();
        let actual = new_path(case).await;
        assert_eq!(actual, expected, "{}", case.name);
    }
    // The recording covers what it should.
    let get = |name: &str| -> Recording { serde_json::from_value(recorded[name].clone()).unwrap() };
    let kinds = |r: &Recording| r.events.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
    assert_eq!(get("speech-on").end, "complete");
    assert!(kinds(&get("speech-on")).contains(&"audio".to_owned()));
    assert!(!kinds(&get("speech-off")).contains(&"audio".to_owned()));
    assert_eq!(get("stopped").end, "cancelled");
    assert_eq!(kinds(&get("stopped")), ["stage", "answer"]);
    assert_eq!(get("connection-ended").end, "回答连接提前结束，请重试");
    assert_eq!(get("empty-sentence").end, "模型返回空句");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passage_read_aloud_finishes_before_complete() {
    // The model calls read_aloud on DeepSeek, then answers. The passage is read once,
    // the answer after it is only shown, and complete waits for the passage.
    let url = serve(Script::stream(Vec::new(), None));
    let speech = Cloud::new(options(&url)).unwrap().speech_queue();
    let call = r#"{"text":"Listen carefully.","pace":"slow"}"#;
    let fake = studypal_harness::testing::FakeProvider::with([
        studypal_harness::testing::Script::call("call-1", "read_aloud", call),
        studypal_harness::testing::Script::answer(&answer()),
    ]);
    let mut settings = options(&url);
    settings.apis.chat.url = "https://api.deepseek.com".into();
    let selection = selection(&settings).unwrap();
    assert!(selection.tools_with_json);
    let events = Arc::new(Events::default());
    let notify: Notify = Arc::new(sink(&events, None));
    let status = run(
        &fake,
        &selection,
        TutorTurn {
            options: &settings,
            kind: Kind::Text,
            conversation: "text",
            question: QUESTION,
            scene: &Scene::default(),
            history: &[],
            voice: Some(Voice {
                queue: speech,
                mute: CancellationToken::new(),
            }),
            started: Instant::now(),
            offset_ms: 0,
        },
        notify,
        None,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(status.map(|a| a.status), Ok(TurnStatus::Completed));
    let requests = fake.requests();
    assert_eq!(requests[0].tools[0].name, "read_aloud");
    // Only the passage was spoken, before the turn returned.
    let recording = events.recording("complete".into());
    let audio = recording
        .events
        .iter()
        .filter(|(k, _)| k == "audio")
        .count();
    let captions = recording
        .events
        .iter()
        .filter(|(k, _)| k == "answer")
        .count();
    assert_eq!(captions, 4);
    assert!(audio >= 1);
    let total: usize = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(k, _)| k == "audio")
        .map(|(_, d)| STANDARD.decode(d["data"].as_str().unwrap()).unwrap().len())
        .sum();
    assert_eq!(total, 4, "the passage alone");
}
