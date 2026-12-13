//! The chat page must not notice the move to the harness: for the same streamed answer,
//! the events of the old path (0.2.0's `reply`) and the new one are the same: kinds,
//! captions with their separators, audio, order and the end, with `ms` only checked to
//! never go back. The new path talks to a local mock chat and speech service.
//!
//! The old path's events were recorded in `tests/fixtures/text-events-0.2.0.json` (H-14a)
//! before the old path was removed (H-14b).

use super::*;
use crate::test_server::*;
use std::path::PathBuf;
use std::time::Duration;
use studypal_harness::testing::{FakeProvider, Script as Model};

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
        history: &previous_turns(&pairs),
        conversation: "text",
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
    let recorded: serde_json::Map<String, Value> =
        serde_json::from_slice(&std::fs::read(fixture()).unwrap()).unwrap();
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

async fn spoken(
    fake: &FakeProvider,
    turn: Option<Active>,
) -> (Result<TurnStatus, String>, Arc<Events>) {
    let url = serve(Script::stream(Vec::new(), None));
    let speech = Cloud::new(options(&url)).unwrap().speech_queue();
    let settings = Options {
        turn,
        wake_words: vec!["小派".into()],
        ..Default::default()
    };
    let selection = selection(&settings).unwrap();
    assert!(selection.tools_with_json);
    let events = Arc::new(Events::default());
    let notify: Notify = Arc::new(sink(&events, None));
    let status = run(
        fake,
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
    (status.map(|a| a.status), events)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passage_read_aloud_finishes_before_complete() {
    // The model calls read_aloud on DeepSeek, then answers. The passage is read once,
    // the answer after it is read once the passage ends, and complete waits for both.
    let call = r#"{"text":"Listen carefully.","pace":"slow"}"#;
    let fake = FakeProvider::with([
        Model::call("call-1", "read_aloud", call),
        Model::answer(&answer()),
    ]);
    let (status, events) = spoken(&fake, None).await;
    assert_eq!(status, Ok(TurnStatus::Completed));
    let requests = fake.requests();
    assert_eq!(requests[0].tools[0].name, "read_aloud");
    // Everything was spoken before the turn returned.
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
    // The mock speaks 4 bytes per request.
    assert_eq!(total, 4 * 5, "the passage, then each of the four sentences");
}

#[tokio::test(flavor = "multi_thread")]
async fn immediate_format_failure_after_a_sentence_keeps_its_caption_with_speech_on() {
    // Both chunks arrive before the speech consumer gets a chance to run.
    let fake = FakeProvider::with([
        Model::answer(r#"{"sentences":[{"display":"好。","speech":"好。"},"#),
        Model::answer(&answer()),
    ]);
    let (status, events) = spoken(&fake, None).await;
    assert_eq!(status, Err("模型未返回完整的字幕与朗读稿".into()));
    assert_eq!(fake.calls(), 1);
    let events = events.0.lock().unwrap();
    let captions = events
        .iter()
        .filter(|(k, _)| k == "answer")
        .map(|(_, d)| &d["text"]);
    assert_eq!(captions.collect::<Vec<_>>(), ["好。"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_format_retry_after_a_passage_is_queued_even_without_a_caption() {
    let fake = FakeProvider::with([
        Model::call("call-1", "read_aloud", r#"{"text":"Listen carefully."}"#),
        Model::answer("{"),
        Model::answer(&answer()),
    ]);
    let (status, events) = spoken(&fake, None).await;
    assert_eq!(status, Err("模型未返回完整的字幕与朗读稿".into()));
    assert_eq!(fake.calls(), 2);
    // The failed reply now gets one local error caption, never a second reading.
    let events = events.0.lock().unwrap();
    let answers: Vec<_> = events.iter().filter(|(k, _)| k == "answer").collect();
    assert_eq!(answers.len(), 1);
    assert!(answers[0].1["text"]
        .as_str()
        .is_some_and(|text| !text.is_empty()));
}

#[tokio::test(flavor = "multi_thread")]
async fn format_retry_speaks_once_and_persists_both_charges_on_one_turn() {
    use studypal_harness::llm::FinishReason;

    assert!(crate::test_mode::data_dir().is_none());
    let dir = tempfile::tempdir().unwrap();
    let db = crate::conversations::Database::open(Ok(dir.path().to_owned()));
    let active = db.bind("text", "first".into()).await.unwrap();
    active
        .store
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','synthetic',0,0);
             INSERT INTO conversations(id,client_id,project_id,kind,created_at,updated_at)
             VALUES('text','text','p','text',0,0);",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let fake = FakeProvider::with([
        Model::new()
            .text(r#"{"sentences":[{"display":"坏句","speech":""}]}"#)
            .usage(7, 3, 5)
            .done(FinishReason::Stop),
        Model::new()
            .text(r#"{"sentences":[{"display":"好。","speech":"好。"}]}"#)
            .usage(15, 8, 3)
            .done(FinishReason::Stop),
    ]);
    let (status, events) = spoken(&fake, Some(active.clone())).await;
    assert_eq!(status, Ok(TurnStatus::Completed));
    assert_eq!(fake.calls(), 2);
    let events = events.0.lock().unwrap();
    let payloads = |kind: &'static str| {
        events
            .iter()
            .filter_map(move |(k, d)| (k == kind).then_some(d))
    };
    assert_eq!(
        payloads("answer").map(|d| &d["text"]).collect::<Vec<_>>(),
        ["好。"]
    );
    let audio: usize = payloads("audio")
        .map(|d| STANDARD.decode(d["data"].as_str().unwrap()).unwrap().len())
        .sum();
    assert_eq!(audio, 4, "one speech request");
    let receipts: Vec<_> = payloads("usage").cloned().collect();
    assert_eq!(receipts.len(), 2);
    let total: i64 = receipts
        .iter()
        .map(|r| (r["cost"]["amount"].as_f64().unwrap() * 1e9).round() as i64)
        .sum();
    assert!(total > 0);
    active
        .store
        .read(|c| {
            let (count,input,cached,output,cost,raw):(i64,i64,i64,i64,i64,String) = c.query_row(
            "SELECT count(*), input_tokens, cached_tokens, output_tokens, cost_cny, request_usage
             FROM turns WHERE runtime_id IS NOT NULL",
            [],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)),
        )?;
            assert_eq!((count, input, cached, output, cost), (1, 22, 11, 8, total));
            assert_eq!(serde_json::from_str::<Vec<Value>>(&raw).unwrap(), receipts);
            Ok(())
        })
        .unwrap();
}
