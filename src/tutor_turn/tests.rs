//! The chat page must not notice the move to the harness: for the same streamed answer,
//! the events of the old path (0.2.0's `reply`) and the new one are the same: kinds,
//! captions with their separators, audio, order and the end, with `ms` only checked to
//! never go back. Both paths talk to the same local mock chat and speech service.
//!
//! The old path's events are kept in `tests/fixtures/text-events-0.2.0.json`, so the
//! comparison still holds once the old path is removed (H-14b). The file is written
//! from the old path when it is missing.

use super::*;
use crate::options::{Endpoint, Services};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

const KEY: &str = "fake-test-key";

/// One piece of the chat stream, then a pause.
#[derive(Clone)]
struct Piece(String, Duration);

#[derive(Clone)]
struct Script {
    pieces: Vec<Piece>,
    /// How the stream ends: with `finish_reason` (and `[DONE]`), or just closes.
    finish: Option<&'static str>,
}

fn content(text: &str) -> String {
    let chunk =
        json!({"choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}]});
    format!("data: {chunk}\n\n")
}

fn chunks(text: &str, size: usize) -> Vec<Piece> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(size)
        .map(|c| {
            Piece(
                content(&c.iter().collect::<String>()),
                Duration::from_millis(5),
            )
        })
        .collect()
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return String::new();
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let length: usize = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(n, _)| n.trim().eq_ignore_ascii_case("content-length"))
        .map(|(_, v)| v.trim().parse().unwrap())
        .unwrap_or(0);
    let mut body = data.len() - head_end - 4;
    while body < length {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        body += n;
    }
    head.split(' ').nth(1).unwrap_or_default().to_owned()
}

fn send(stream: &mut TcpStream, content_type: &str, pieces: &[Piece]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n"
    );
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    for Piece(data, pause) in pieces {
        let frame = format!("{:x}\r\n{data}\r\n", data.len());
        if stream.write_all(frame.as_bytes()).is_err() {
            return;
        }
        let _ = stream.flush();
        std::thread::sleep(*pause);
    }
    let _ = stream.write_all(b"0\r\n\r\n");
}

/// A local chat (`/chat/completions`) and speech (`/audio/speech`) service.
fn serve(script: Script) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let script = script.clone();
            std::thread::spawn(move || {
                let path = read_request(&mut stream);
                if path.ends_with("/audio/speech") {
                    // 16-bit PCM, a little at a time.
                    let audio = "\u{1}\u{2}\u{3}\u{4}".to_owned();
                    send(&mut stream, "audio/pcm", &[Piece(audio, Duration::ZERO)]);
                } else {
                    let mut pieces = script.pieces.clone();
                    if let Some(finish) = script.finish {
                        let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish}]});
                        pieces.push(Piece(format!("data: {end}\n\n"), Duration::ZERO));
                        pieces.push(Piece("data: [DONE]\n\n".into(), Duration::ZERO));
                    }
                    send(&mut stream, "text/event-stream", &pieces);
                }
            });
        }
    });
    url
}

fn options(url: &str) -> Options {
    let endpoint = |model: &str| Endpoint {
        provider: None,
        url: format!("{url}/v1"),
        model: model.into(),
        key: KEY.into(),
    };
    Options {
        apis: Services {
            chat: endpoint("example-chat"),
            asr: endpoint("example-asr"),
            tts: endpoint("example-tts"),
        },
        wake_words: vec!["小派".into()],
        ..Default::default()
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Recording {
    /// `[kind, payload without ms]`, consecutive audio joined.
    events: Vec<(String, Value)>,
    /// `complete`, `cancelled`, or the error text.
    end: String,
}

#[derive(Default)]
struct Events(Mutex<Vec<(String, Value)>>);

impl Events {
    fn push(&self, kind: &str, data: Value) {
        self.0.lock().unwrap().push((kind.to_owned(), data));
    }

    /// Checks `ms` never goes back, then drops it and joins consecutive audio.
    fn recording(&self, end: String) -> Recording {
        let mut last = 0;
        let mut events: Vec<(String, Value)> = Vec::new();
        for (kind, mut data) in self.0.lock().unwrap().clone() {
            if let Some(ms) = data.get("ms").and_then(Value::as_u64) {
                assert!(ms >= last, "ms went back: {ms} after {last}");
                last = ms;
                data.as_object_mut().unwrap().remove("ms");
            }
            if kind == "audio" {
                let bytes = STANDARD.decode(data["data"].as_str().unwrap()).unwrap();
                if let Some((prev, joined)) = events.last_mut() {
                    if prev == "audio" {
                        let mut all = STANDARD.decode(joined["data"].as_str().unwrap()).unwrap();
                        all.extend(bytes);
                        joined["data"] = json!(STANDARD.encode(all));
                        continue;
                    }
                }
            }
            events.push((kind, data));
        }
        Recording { events, end }
    }
}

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
            script: Script {
                pieces: chunks(&answer, 9),
                finish: Some("stop"),
            },
            speak: true,
            stop_at_first: false,
        },
        Case {
            name: "speech-off",
            script: Script {
                pieces: chunks(&answer, 9),
                finish: Some("stop"),
            },
            speak: false,
            stop_at_first: false,
        },
        Case {
            name: "stopped",
            script: Script {
                pieces: stalled,
                finish: Some("stop"),
            },
            speak: false,
            stop_at_first: true,
        },
        Case {
            name: "cut-off",
            script: Script {
                pieces: chunks(&first_half, 9),
                finish: Some("length"),
            },
            speak: false,
            stop_at_first: false,
        },
        Case {
            name: "connection-ended",
            script: Script {
                pieces: chunks(&first_half, 9),
                finish: None,
            },
            speak: false,
            stop_at_first: false,
        },
        Case {
            name: "empty-sentence",
            script: Script {
                pieces: chunks(
                    r#"{"sentences":[{"display":"好。","speech":"好。"},{"display":"","speech":""}]}"#,
                    9,
                ),
                finish: Some("stop"),
            },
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
    let url = serve(Script {
        pieces: Vec::new(),
        finish: None,
    });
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
        TextTurn {
            options: &settings,
            question: QUESTION,
            scene: &Scene::default(),
            history: &[],
            speech: Some(speech),
        },
        notify,
        None,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(status, Ok(TurnStatus::Completed));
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
