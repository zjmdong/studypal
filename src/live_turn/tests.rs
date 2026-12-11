//! The live page must not notice the move to the harness: for the same recording,
//! transcript and streamed answer, the old path (0.2.0's `Cloud::turn` and `reply`) and
//! the new one send the same events (kinds, payloads, order, end; `ms` only checked to
//! never go back) and the same chat requests. Both talk to the same local mock service.
//!
//! The old path's results are kept in `tests/fixtures/live-events-0.2.0.json`, recorded
//! before the old path was removed.

use super::*;
use crate::test_server::*;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use studypal_harness::agent::events::TurnStatus;

const PAGE: &str = "data:image/jpeg;base64,cGFnZS0x";
const PAGE_2: &str = "data:image/jpeg;base64,cGFnZS0y";
const PHOTO: &str = "data:image/png;base64,cGhvdG8tMQ==";
const ECHO: &str = "第一步是把常数项移到等号右边，再合并同类项。";

fn answer() -> String {
    json!({"sentences": [
        {"display": "因为要把 $x$ 的系数化成 1。", "speech": "因为要把 x 的系数化成一。"},
        {"display": "### 小结", "speech": "小结一下。"},
        {"display": "- 两边同时除以 **3**\n- 得到 $x = 2$", "speech": "两边同时除以三，得到 x 等于二。"},
        {"display": "小派觉得你已经会了。", "speech": "小派觉得你已经会了。"}
    ]})
    .to_string()
}

fn scene(value: Value) -> Scene {
    serde_json::from_value(value).unwrap()
}

fn pairs() -> Vec<Previous> {
    vec![Previous("先看第一步。".into(), ECHO.into(), Vec::new())]
}

/// One question in a scenario.
#[derive(Clone)]
enum Ask {
    Spoken {
        scene: Value,
        endpoint_ms: u64,
    },
    Typed {
        question: &'static str,
        scene: Value,
    },
}

struct Case {
    name: &'static str,
    script: Script,
    asks: Vec<Ask>,
    speak: bool,
    /// Interrupt the (last) question when its first audio arrives.
    interrupt: bool,
}

fn asked(scene: Value) -> Ask {
    Ask::Spoken {
        scene,
        endpoint_ms: 1500,
    }
}

fn cases() -> Vec<Case> {
    let stream = || Script::stream(chunks(&answer(), 9), Some("stop"));
    let question = "小派，这道题第二步为什么要两边同时除以 3？";
    vec![
        Case {
            name: "spoken",
            script: stream().hearing(question),
            asks: vec![asked(json!({"page_id": 1, "page": PAGE}))],
            speak: true,
            interrupt: false,
        },
        Case {
            name: "typed",
            script: stream(),
            asks: vec![Ask::Typed {
                question: "这道题第二步为什么要两边同时除以 3？",
                scene: json!({"page_id": 0, "attachments": [{"name": "题目.png", "images": [PHOTO], "text": ""}]}),
            }],
            speak: false,
            interrupt: false,
        },
        Case {
            name: "page-turn",
            script: stream().hearing(question),
            asks: vec![
                asked(json!({"page_id": 1, "page": PAGE})),
                asked(json!({"page_id": 1, "page": PAGE})),
                asked(json!({"page_id": 2, "page": PAGE_2})),
            ],
            speak: false,
            interrupt: false,
        },
        Case {
            name: "wake-word-only",
            script: stream().hearing("小派。"),
            asks: vec![asked(json!({"page_id": 1}))],
            speak: true,
            interrupt: false,
        },
        Case {
            name: "echo",
            script: stream().hearing(ECHO),
            asks: vec![asked(json!({"page_id": 1}))],
            speak: true,
            interrupt: false,
        },
        Case {
            name: "interrupted",
            script: stream()
                .hearing(question)
                .slow_audio(4, Duration::from_millis(60)),
            asks: vec![asked(json!({"page_id": 1}))],
            speak: true,
            interrupt: true,
        },
        Case {
            name: "recognition-failed",
            script: stream(),
            asks: vec![asked(json!({"page_id": 1}))],
            speak: true,
            interrupt: false,
        },
    ]
}

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Result {
    /// Each question's events and how it ended.
    turns: Vec<Recording>,
    /// The chat requests the service received.
    requests: Vec<Value>,
}

fn sink(events: &Arc<Events>, stop: Option<CancellationToken>) -> Notify {
    let events = events.clone();
    Arc::new(move |kind: &str, data: Value| {
        events.push(kind, data);
        if kind == "audio" {
            if let Some(stop) = &stop {
                stop.cancel();
            }
        }
    })
}

const WAV: &[u8] = b"RIFF fake recording";

/// 0.2.0's session: `Cloud::turn` for spoken questions, `reply` for typed ones, its
/// `LiveHistory`, and `complete` when the answer came back.
async fn old_path(case: &Case) -> Result {
    let server = start(case.script.clone());
    let cloud = Cloud::new(options(&server.url)).unwrap();
    let speech = crate::cloud::speech_token(case.speak);
    let mut history = crate::cloud::LiveHistory::new(pairs());
    let names = cloud.options().wake_words.clone();
    let mut turns = Vec::new();
    for (i, ask) in case.asks.iter().enumerate() {
        let events = Arc::new(Events::default());
        let cancel = CancellationToken::new();
        let last = i + 1 == case.asks.len();
        let notify = sink(&events, (case.interrupt && last).then(|| cancel.clone()));
        let event = |kind: &str, data: Value| notify(kind, data);
        let result = match ask {
            Ask::Spoken {
                scene: value,
                endpoint_ms,
            } => {
                let scene = scene(value.clone());
                history.turn_page(scene.page_id);
                let prior = history.pairs().to_vec();
                let input = crate::cloud::Turn {
                    speech: &speech,
                    wav: WAV.to_vec(),
                    scene: &scene,
                    endpoint_ms: *endpoint_ms,
                    history: &prior,
                    names: &names,
                };
                tokio::select! {
                    _ = cancel.cancelled() => Ok(None),
                    result = cloud.turn(input, event) => result.map(|pair| Some(pair.ok_or("empty"))),
                }
            }
            Ask::Typed {
                question,
                scene: value,
            } => {
                let scene = scene(value.clone());
                history.turn_page(scene.page_id);
                let prior = history.pairs().to_vec();
                tokio::select! {
                    _ = cancel.cancelled() => Ok(None),
                    result = cloud.reply(question, &scene, &prior, &speech, 0, event) => result
                        .map(|answer| Some(Ok(Previous::with_scene(question.to_string(), answer, &scene)))),
                }
            }
        };
        let end = match result {
            Ok(Some(Ok(pair))) => {
                history.push(pair);
                notify("complete", json!({}));
                "complete".to_owned()
            }
            Ok(Some(Err(empty))) => empty.to_owned(),
            Ok(None) => "cancelled".to_owned(),
            Err(e) => format!("{e:#}"),
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        turns.push(events.recording(end));
    }
    Result {
        turns,
        requests: server.chats(),
    }
}

/// The new session: `live_turn::spoken` and `typed`, the new `LiveHistory`, and
/// `complete` once the turn completed.
async fn new_path(case: &Case) -> Result {
    let server = start(case.script.clone());
    let cloud = Cloud::new(options(&server.url)).unwrap();
    let mute = crate::session::speech_token(case.speak);
    let mut history = LiveHistory::new(pairs());
    let mut turns = Vec::new();
    for (i, ask) in case.asks.iter().enumerate() {
        let events = Arc::new(Events::default());
        let cancel = CancellationToken::new();
        let last = i + 1 == case.asks.len();
        let notify = sink(&events, (case.interrupt && last).then(|| cancel.clone()));
        let (Ask::Spoken { scene: value, .. } | Ask::Typed { scene: value, .. }) = ask;
        let scene = scene(value.clone());
        history.turn_page(scene.page_id);
        let prior = history.snapshot();
        let live = Live {
            cloud: &cloud,
            conversation: "live-1",
            scene: &scene,
            history: &prior,
            voice: Some(Voice {
                queue: cloud.speech_queue(),
                mute: mute.clone(),
            }),
            notify: notify.clone(),
            recorder: None,
            cancel: &cancel,
        };
        let outcome = match ask {
            Ask::Spoken { endpoint_ms, .. } => {
                super::spoken(live, WAV.to_vec(), *endpoint_ms).await
            }
            Ask::Typed { question, .. } => super::typed(live, question).await,
        };
        let end = match outcome {
            Ok(Some(answered)) => {
                history.push(answered);
                notify("complete", json!({}));
                "complete".to_owned()
            }
            Ok(None) if cancel.is_cancelled() => "cancelled".to_owned(),
            Ok(None) => "empty".to_owned(),
            Err(message) => message,
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        turns.push(events.recording(end));
    }
    Result {
        turns,
        requests: server.chats(),
    }
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/live-events-0.2.0.json")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_live_page_sees_the_same_events_and_requests() {
    let cases = cases();
    if !fixture().exists() {
        let mut old = serde_json::Map::new();
        for case in &cases {
            old.insert(
                case.name.into(),
                serde_json::to_value(old_path(case).await).unwrap(),
            );
        }
        let text = serde_json::to_string_pretty(&old).unwrap() + "\n";
        std::fs::write(fixture(), text).unwrap();
    }
    let recorded: serde_json::Map<String, Value> =
        serde_json::from_slice(&std::fs::read(fixture()).unwrap()).unwrap();
    for case in &cases {
        let expected: Result = serde_json::from_value(recorded[case.name].clone()).unwrap();
        let actual = new_path(case).await;
        assert_eq!(actual.turns, expected.turns, "{}: events", case.name);
        assert_eq!(
            actual.requests, expected.requests,
            "{}: requests",
            case.name
        );
    }
    // The recording covers what it should.
    let get = |name: &str| -> Result { serde_json::from_value(recorded[name].clone()).unwrap() };
    fn kinds(r: &Recording) -> Vec<&str> {
        r.events.iter().map(|(k, _)| k.as_str()).collect()
    }
    let spoken = get("spoken");
    assert_eq!(spoken.turns[0].end, "complete");
    assert_eq!(
        &kinds(&spoken.turns[0])[..3],
        ["stage", "transcript", "stage"]
    );
    assert!(kinds(&spoken.turns[0]).contains(&"audio"));
    assert!(!kinds(&get("typed").turns[0]).contains(&"audio"));
    let pages = get("page-turn");
    let history = |body: &Value| body["messages"].as_array().unwrap().len();
    assert_eq!(
        pages.requests.iter().map(history).collect::<Vec<_>>(),
        [4, 6, 2],
        "a new page starts afresh"
    );
    assert_eq!(get("wake-word-only").turns[0].end, "empty");
    assert_eq!(get("echo").turns[0].end, "empty");
    assert!(get("echo").requests.is_empty() && get("wake-word-only").requests.is_empty());
    assert_eq!(get("interrupted").turns[0].end, "cancelled");
    assert_eq!(
        *kinds(&get("interrupted").turns[0]).last().unwrap(),
        "audio"
    );
    assert_eq!(
        get("recognition-failed").turns[0].end,
        "语音识别返回 HTTP 401"
    );
}

/// What the page received from one live turn, tagged with the turn's number as the
/// session sends it, and when the turn's job returned.
#[derive(Default)]
struct Tagged(Mutex<Vec<(u32, String)>>);

/// A live turn on DeepSeek whose model reads a passage aloud, then answers.
async fn reading_turn(
    audio: Script,
    tag: u32,
    page: &Arc<Tagged>,
    cancel: &CancellationToken,
    on_audio: impl Fn() + Send + Sync + 'static,
) -> (
    std::result::Result<tutor_turn::Answered, String>,
    Arc<SpeechQueue>,
) {
    use studypal_harness::testing::{FakeProvider, Script as Model};
    let url = serve(audio);
    let cloud = Cloud::new(options(&url)).unwrap();
    let queue = cloud.speech_queue();
    let call = r#"{"text":"Listen carefully to this sentence.","pace":"slow"}"#;
    let fake = FakeProvider::with([
        Model::call("call-1", "read_aloud", call),
        Model::answer(&answer()),
    ]);
    let mut settings = options(&url);
    settings.apis.chat.url = "https://api.deepseek.com".into();
    let selection = tutor_turn::selection(&settings).unwrap();
    let page = page.clone();
    let notify: Notify = Arc::new(move |kind: &str, _: Value| {
        page.0.lock().unwrap().push((tag, kind.to_owned()));
        if kind == "audio" {
            on_audio();
        }
    });
    let result = tutor_turn::run(
        &fake,
        &selection,
        TutorTurn {
            options: &settings,
            kind: Kind::Live,
            conversation: "live-1",
            question: "请慢速读一下这句英语。",
            scene: &Scene::default(),
            history: &[],
            voice: Some(Voice {
                queue: queue.clone(),
                mute: CancellationToken::new(),
            }),
            started: Instant::now(),
            offset_ms: 0,
        },
        notify,
        None,
        cancel,
    )
    .await;
    (result, queue)
}

use crate::tutor_turn::{TutorTurn, Voice};
use studypal_harness::channels::speech::SpeechQueue;

#[tokio::test(flavor = "multi_thread")]
async fn a_passage_read_aloud_belongs_to_its_turn() {
    // The passage is still being read when the answer is done: its audio goes out with
    // the turn's own number, and the turn returns (so the session sends complete) only
    // after it.
    let page = Arc::new(Tagged::default());
    let audio = Script::default().slow_audio(5, Duration::from_millis(40));
    let (result, _) = reading_turn(audio, 7, &page, &CancellationToken::new(), || {}).await;
    assert_eq!(result.map(|a| a.status), Ok(TurnStatus::Completed));
    page.0.lock().unwrap().push((7, "complete".into()));
    let events = page.0.lock().unwrap().clone();
    assert!(events.iter().all(|(tag, _)| *tag == 7));
    let audio: Vec<_> = events.iter().filter(|(_, k)| k == "audio").collect();
    assert_eq!(audio.len(), 5, "the whole passage, and only it");
    assert_eq!(events.last().unwrap().1, "complete");
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupting_stops_the_passage_and_frees_the_voice() {
    // A long passage is being read when the student interrupts: cancelling the turn's
    // token stops it at once, the turn ends without completing, and the voice is free
    // for the next question straight away.
    let page = Arc::new(Tagged::default());
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let audio = Script::default().slow_audio(40, Duration::from_millis(50));
    let started = Instant::now();
    let (result, queue) = reading_turn(audio, 3, &page, &cancel, move || stop.cancel()).await;
    assert_eq!(result.map(|a| a.status), Ok(TurnStatus::Cancelled));
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    let free = Instant::now();
    queue.wait_idle(&CancellationToken::new()).await;
    assert!(
        free.elapsed() < Duration::from_millis(300),
        "the next question waits"
    );
    let heard = page.0.lock().unwrap().len();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let events = page.0.lock().unwrap().clone();
    assert_eq!(events.len(), heard, "nothing after the interruption");
    let audio = events.iter().filter(|(_, k)| k == "audio").count();
    assert_eq!(audio, 1, "only the piece that triggered the interruption");
}
