//! Speech synthesis against a local mock server (H-72): each service's address, sign-in,
//! request body and audio parsing, the errors, the queue and interruption.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studypal_harness::channels::endpoint::{Endpoint, Provider};
use studypal_harness::channels::speech::{SpeechQueue, Spoken, Synthesizer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

const KEY: &str = "fake-speech-key-for-tests";

#[derive(Clone)]
struct Reply {
    status: u16,
    content_type: &'static str,
    chunks: Vec<Vec<u8>>,
    pause: Duration,
    /// Keep sending the last chunk forever.
    endless: bool,
}

impl Reply {
    fn ok(content_type: &'static str, chunks: Vec<Vec<u8>>) -> Self {
        Self {
            status: 200,
            content_type,
            chunks,
            pause: Duration::ZERO,
            endless: false,
        }
    }
}

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    headers: Vec<(String, String)>,
    body: Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    async fn start(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let (reply, log) = (reply.clone(), log.clone());
                tokio::spawn(async move { answer(socket, reply, log).await });
            }
        });
        Self { url, seen }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

async fn answer(mut socket: TcpStream, reply: Reply, log: Arc<Mutex<Vec<Seen>>>) {
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        let n = socket.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let path = lines
        .next()
        .unwrap_or_default()
        .split(' ')
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .map(|(_, v)| v.parse().unwrap())
        .unwrap_or(0);
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < length {
        let n = socket.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    log.lock().unwrap().push(Seen {
        path,
        headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    });
    let head = format!(
        "HTTP/1.1 {} X\r\ncontent-type: {}\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n",
        reply.status, reply.content_type
    );
    if socket.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    let mut chunks = reply.chunks.clone().into_iter().peekable();
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        loop {
            let frame = [
                format!("{:x}\r\n", chunk.len()).into_bytes(),
                chunk.clone(),
                b"\r\n".to_vec(),
            ]
            .concat();
            if socket.write_all(&frame).await.is_err() {
                return;
            }
            tokio::time::sleep(reply.pause).await;
            if !(last && reply.endless) {
                break;
            }
        }
    }
    let _ = socket.write_all(b"0\r\n\r\n").await;
}

fn endpoint(server: &Server, provider: Option<Provider>, path: &str, model: &str) -> Endpoint {
    Endpoint {
        provider,
        url: format!("{}{path}", server.url),
        model: model.into(),
        key: KEY.into(),
    }
}

async fn speak(ep: Endpoint, voice: &str) -> anyhow::Result<Vec<u8>> {
    let mut audio = Vec::new();
    Synthesizer::new(reqwest::Client::new(), ep, voice)
        .speak("你好", |chunk| audio.extend_from_slice(chunk))
        .await?;
    Ok(audio)
}

fn pcm(n: usize) -> Vec<u8> {
    (0..n).map(|i| i as u8).collect()
}

#[tokio::test]
async fn deepseek_and_openai_compatible_services() {
    let cases = [
        (
            Some(Provider::Deepseek),
            "/v1",
            "",
            "/v1/tools/tts",
            json!({"format": "pcm", "text": "你好", "voice_id": "stella"}),
        ),
        (
            None,
            "/v1",
            "tts-1",
            "/v1/audio/speech",
            json!({"input": "你好", "model": "tts-1", "response_format": "pcm", "voice": "alloy"}),
        ),
        (
            Some(Provider::Zhipu),
            "/api/paas/v4",
            "glm-tts",
            "/api/paas/v4/audio/speech",
            json!({"input": "你好", "model": "glm-tts", "response_format": "pcm", "voice": "tongtong"}),
        ),
        (
            Some(Provider::Siliconflow),
            "/v1",
            "fish",
            "/v1/audio/speech",
            json!({"input": "你好", "model": "fish", "response_format": "pcm", "sample_rate": 24000, "voice": "fish:alex"}),
        ),
    ];
    for (provider, base, model, path, body) in cases {
        let server = Server::start(Reply::ok("audio/pcm", vec![pcm(6), pcm(4)])).await;
        let audio = speak(endpoint(&server, provider, base, model), "")
            .await
            .unwrap();
        assert_eq!(audio, [pcm(6), pcm(4)].concat(), "{provider:?}");
        let seen = &server.seen()[0];
        assert_eq!(seen.path, path, "{provider:?}");
        assert_eq!(seen.body, body, "{provider:?}");
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {KEY}").as_str())
        );
    }
}

#[tokio::test]
async fn a_chosen_voice_replaces_the_default() {
    let server = Server::start(Reply::ok("audio/pcm", vec![pcm(2)])).await;
    speak(endpoint(&server, Some(Provider::Deepseek), "", ""), "tide")
        .await
        .unwrap();
    assert_eq!(server.seen()[0].body["voice_id"], "tide");
}

#[tokio::test]
async fn bailian_streams_audio_events() {
    let event = |v: Value| format!("data: {v}\n\n").into_bytes();
    let server = Server::start(Reply::ok(
        "text/event-stream",
        vec![
            event(json!({"output": {"audio": {"data": STANDARD.encode(pcm(4))}}})),
            event(json!({"output": {"audio": {"data": STANDARD.encode(pcm(2))}, "finish_reason": "stop"}})),
        ],
    ))
    .await;
    let ep = endpoint(&server, Some(Provider::Bailian), "/api/v1", "qwen-tts");
    let audio = speak(ep, "").await.unwrap();
    assert_eq!(audio, [pcm(4), pcm(2)].concat());
    let seen = &server.seen()[0];
    assert_eq!(
        seen.path,
        "/api/v1/services/aigc/multimodal-generation/generation"
    );
    assert_eq!(seen.header("x-dashscope-sse"), Some("enable"));
    assert_eq!(
        seen.body,
        json!({"model": "qwen-tts", "input": {"text": "你好", "voice": "Cherry", "language_type": "Auto"}})
    );

    let failed = Server::start(Reply::ok(
        "text/event-stream",
        vec![event(json!({"code": "InvalidApiKey", "message": KEY}))],
    ))
    .await;
    let ep = endpoint(&failed, Some(Provider::Bailian), "/api/v1", "qwen-tts");
    assert_eq!(
        speak(ep, "").await.unwrap_err().to_string(),
        "百炼语音合成失败"
    );
    let early = Server::start(Reply::ok(
        "text/event-stream",
        vec![event(
            json!({"output": {"audio": {"data": STANDARD.encode(pcm(2))}}}),
        )],
    ))
    .await;
    let ep = endpoint(&early, Some(Provider::Bailian), "", "m");
    assert_eq!(
        speak(ep, "").await.unwrap_err().to_string(),
        "百炼语音合成连接提前结束"
    );
}

#[tokio::test]
async fn doubao_signs_in_with_its_own_header() {
    let line = |v: Value| format!("{v}\n").into_bytes();
    let server = Server::start(Reply::ok(
        "application/json",
        vec![
            line(json!({"event": "audio", "audio": STANDARD.encode(pcm(4))})),
            line(json!({"event": "audio", "audio": STANDARD.encode(pcm(2))})),
            line(json!({"event": "final", "is_final": true})),
        ],
    ))
    .await;
    let ep = endpoint(&server, Some(Provider::Doubao), "/v1", "seed-tts-2.0");
    let audio = speak(ep, "").await.unwrap();
    assert_eq!(audio, [pcm(4), pcm(2)].concat());
    let seen = &server.seen()[0];
    assert_eq!(
        seen.path,
        "/v1/api/v3/text-to-speech/multi_female_tuanzi_v3_uranus_bigtts/streaming"
    );
    assert_eq!(seen.header("x-api-key"), Some(KEY));
    assert_eq!(seen.header("authorization"), None);
    assert_eq!(
        seen.body,
        json!({"text": "你好", "model_id": "seed-tts-2.0", "output_format": {"format": "pcm", "sample_rate": 24000}})
    );

    let failed = Server::start(Reply::ok(
        "application/json",
        vec![line(json!({"event": "error", "error": {"code": 401}}))],
    ))
    .await;
    let ep = endpoint(&failed, Some(Provider::Doubao), "", "m");
    assert_eq!(
        speak(ep, "").await.unwrap_err().to_string(),
        "豆包语音合成失败（401）"
    );
}

#[tokio::test]
async fn errors_say_what_went_wrong_without_the_key() {
    let mut errors = Vec::new();
    let mut check = |e: anyhow::Error, want: &str| {
        assert_eq!(e.to_string(), want);
        errors.push(format!("{e:#} {e:?}"));
    };
    let status = Server::start(Reply {
        status: 401,
        ..Reply::ok(
            "application/json",
            vec![format!("bad key {KEY}").into_bytes()],
        )
    })
    .await;
    check(
        speak(endpoint(&status, None, "", "m"), "")
            .await
            .unwrap_err(),
        "语音合成返回 HTTP 401",
    );
    let json = Server::start(Reply::ok(
        "application/json",
        vec![format!(r#"{{"error":"{KEY}"}}"#).into_bytes()],
    ))
    .await;
    check(
        speak(endpoint(&json, None, "", "m"), "").await.unwrap_err(),
        "语音合成未返回音频",
    );
    let odd = Server::start(Reply::ok("audio/pcm", vec![pcm(3)])).await;
    check(
        speak(endpoint(&odd, None, "", "m"), "").await.unwrap_err(),
        "播报音频为空或不完整",
    );
    let empty = Server::start(Reply::ok("audio/pcm", Vec::new())).await;
    check(
        speak(endpoint(&empty, None, "", "m"), "")
            .await
            .unwrap_err(),
        "播报音频为空或不完整",
    );
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let gone = Endpoint {
        url: format!("http://127.0.0.1:{port}"),
        key: KEY.into(),
        ..Default::default()
    };
    check(speak(gone, "").await.unwrap_err(), "语音合成连接失败");
    for e in errors {
        assert!(!e.contains(KEY), "{e}");
    }
}

#[tokio::test]
async fn interrupting_stops_the_audio_within_200_ms() {
    let server = Server::start(Reply {
        pause: Duration::from_millis(10),
        endless: true,
        ..Reply::ok("audio/pcm", vec![pcm(64)])
    })
    .await;
    let queue = SpeechQueue::new(Synthesizer::new(
        reqwest::Client::new(),
        endpoint(&server, None, "", "m"),
        "",
    ));
    let cancel = CancellationToken::new();
    let times = Mutex::new(Vec::new());
    let stopped = Mutex::new(None);
    let stop = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        *stopped.lock().unwrap() = Some(Instant::now());
        cancel.cancel();
    };
    let say = queue.say("一句很长的话", &cancel, |_| {
        times.lock().unwrap().push(Instant::now())
    });
    let (spoken, ()) = tokio::join!(say, stop);
    let returned = Instant::now();
    assert_eq!(spoken.unwrap(), Spoken::Cancelled);
    let stopped = stopped.lock().unwrap().unwrap();
    let times = times.lock().unwrap().clone();
    assert!(
        times.len() > 2,
        "audio was streaming before the interruption"
    );
    assert!(
        times.iter().all(|t| *t <= stopped),
        "no audio after interrupting"
    );
    assert!(returned - stopped < Duration::from_millis(200));
    // Once interrupted, nothing more is spoken.
    let again = queue.say("下一句", &cancel, |_| panic!("no audio")).await;
    assert_eq!(again.unwrap(), Spoken::Cancelled);
}

#[tokio::test]
async fn queued_texts_are_spoken_in_order_one_at_a_time() {
    let server = Server::start(Reply {
        pause: Duration::from_millis(15),
        ..Reply::ok("audio/pcm", vec![pcm(2), pcm(2), pcm(2)])
    })
    .await;
    let queue = SpeechQueue::new(Synthesizer::new(
        reqwest::Client::new(),
        endpoint(&server, None, "", "m"),
        "",
    ));
    let cancel = CancellationToken::new();
    let order = Mutex::new(Vec::new());
    let say = |name: &'static str| {
        let (queue, cancel, order) = (&queue, &cancel, &order);
        async move {
            queue
                .say(name, cancel, |_| order.lock().unwrap().push(name))
                .await
                .unwrap()
        }
    };
    let (a, b, c) = tokio::join!(say("first"), say("second"), say("third"));
    assert_eq!((a, b, c), (Spoken::Done, Spoken::Done, Spoken::Done));
    let order = order.lock().unwrap();
    let mut expected = Vec::new();
    for name in ["first", "second", "third"] {
        expected.extend([name; 3]);
    }
    assert_eq!(*order, expected, "no text's audio is mixed with another's");
    let texts: Vec<_> = server
        .seen()
        .iter()
        .map(|s| s.body["input"].clone())
        .collect();
    assert_eq!(texts, ["first", "second", "third"]);
}
