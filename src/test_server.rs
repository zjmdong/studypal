//! A local chat, speech and recognition service for the app's behaviour tests, and the
//! way they record what the page was sent. No network beyond 127.0.0.1.

use crate::options::{Endpoint, Options, Services};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const KEY: &str = "fake-test-key";

/// One piece of a streamed response, then a pause.
#[derive(Clone)]
pub struct Piece(pub String, pub Duration);

/// What the service answers.
#[derive(Clone, Default)]
pub struct Script {
    /// The chat stream.
    pub pieces: Vec<Piece>,
    /// How the chat stream ends: with `finish_reason` (and `[DONE]`), or just closes.
    pub finish: Option<&'static str>,
    /// What recognition hears; `None` answers HTTP 401.
    pub heard: Option<&'static str>,
    /// Speech comes as this many 4-byte pieces, each after `audio_pause`.
    pub audio_pieces: usize,
    pub audio_pause: Duration,
}

impl Script {
    pub fn stream(pieces: Vec<Piece>, finish: Option<&'static str>) -> Script {
        Script {
            pieces,
            finish,
            audio_pieces: 1,
            ..Script::default()
        }
    }

    pub fn hearing(mut self, heard: &'static str) -> Script {
        self.heard = Some(heard);
        self
    }

    pub fn slow_audio(mut self, pieces: usize, pause: Duration) -> Script {
        self.audio_pieces = pieces;
        self.audio_pause = pause;
        self
    }
}

pub fn content(text: &str) -> String {
    let chunk =
        json!({"choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}]});
    format!("data: {chunk}\n\n")
}

pub fn chunks(text: &str, size: usize) -> Vec<Piece> {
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

/// The path and body of one request.
fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return (String::new(), Vec::new());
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
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    (path, body)
}

fn send(stream: &mut TcpStream, status: &str, content_type: &str, pieces: &[Piece]) {
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n"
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

/// The running service: its address and the chat requests it received.
pub struct Server {
    pub url: String,
    chats: Arc<Mutex<Vec<Value>>>,
}

impl Server {
    /// The chat request bodies so far, in order.
    pub fn chats(&self) -> Vec<Value> {
        self.chats.lock().unwrap().clone()
    }
}

/// Serves `/audio/transcriptions`, `/audio/speech` and everything else as chat.
pub fn start(script: Script) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let chats: Arc<Mutex<Vec<Value>>> = Arc::default();
    let received = chats.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (script, received) = (script.clone(), received.clone());
            std::thread::spawn(move || {
                let (path, body) = read_request(&mut stream);
                if path.ends_with("/audio/transcriptions") {
                    match script.heard {
                        Some(text) => {
                            let body = json!({"text": text}).to_string();
                            send(
                                &mut stream,
                                "200 OK",
                                "application/json",
                                &[Piece(body, Duration::ZERO)],
                            );
                        }
                        None => send(&mut stream, "401 Unauthorized", "text/plain", &[]),
                    }
                } else if path.ends_with("/audio/speech") {
                    // 16-bit PCM, a little at a time.
                    let audio = "\u{1}\u{2}\u{3}\u{4}".to_owned();
                    let pieces = vec![Piece(audio, script.audio_pause); script.audio_pieces];
                    send(&mut stream, "200 OK", "audio/pcm", &pieces);
                } else {
                    if let Ok(body) = serde_json::from_slice(&body) {
                        received.lock().unwrap().push(body);
                    }
                    let mut pieces = script.pieces.clone();
                    if let Some(finish) = script.finish {
                        let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish}]});
                        pieces.push(Piece(format!("data: {end}\n\n"), Duration::ZERO));
                        pieces.push(Piece("data: [DONE]\n\n".into(), Duration::ZERO));
                    }
                    send(&mut stream, "200 OK", "text/event-stream", &pieces);
                }
            });
        }
    });
    Server { url, chats }
}

/// A local chat, speech and recognition service: the address only.
pub fn serve(script: Script) -> String {
    start(script).url
}

/// Settings pointing every service at `url`, with the wake word 小派.
pub fn options(url: &str) -> Options {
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
pub struct Recording {
    /// `[kind, payload without ms]`, consecutive audio joined.
    pub events: Vec<(String, Value)>,
    /// `complete`, `cancelled`, `empty`, or the error text.
    pub end: String,
}

/// The events sent to the page.
#[derive(Default)]
pub struct Events(pub Mutex<Vec<(String, Value)>>);

impl Events {
    pub fn push(&self, kind: &str, data: Value) {
        self.0.lock().unwrap().push((kind.to_owned(), data));
    }

    /// Checks `ms` never goes back, then drops it and joins consecutive audio.
    pub fn recording(&self, end: String) -> Recording {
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

    /// The `ms` of every event that has one, in order.
    pub fn times(&self) -> Vec<(String, u64)> {
        let events = self.0.lock().unwrap();
        events
            .iter()
            .filter_map(|(k, d)| Some((k.clone(), d.get("ms")?.as_u64()?)))
            .collect()
    }
}
