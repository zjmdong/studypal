//! Tests of the BYOK client against a small HTTP server on this computer. Nothing here
//! goes to the internet.

mod common;
#[path = "common/turn.rs"]
mod turn;

use futures_util::StreamExt;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studypal_harness::llm::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

const KEY: &str = "fake-key-for-tests";

/// What the server sends for one request.
#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    /// Written one after another, with `pause` between them.
    chunks: Vec<Vec<u8>>,
    pause: Duration,
    /// Send nothing at all and hold the connection.
    stall: bool,
}

impl Reply {
    fn stream(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: vec![("content-type", "text/event-stream".into())],
            chunks: vec![body],
            pause: Duration::ZERO,
            stall: false,
        }
    }

    fn error(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("content-type", "application/json".into())],
            chunks: vec![body.as_bytes().to_vec()],
            pause: Duration::ZERO,
            stall: false,
        }
    }

    fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn stall() -> Self {
        Self {
            stall: true,
            ..Self::error(200, "")
        }
    }
}

/// A request the server received.
#[derive(Clone, Debug)]
struct Seen {
    request_line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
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
    /// Answers the n-th connection with the n-th reply (the last one repeats).
    async fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://127.0.0.1:{}/v1",
            listener.local_addr().unwrap().port()
        );
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            let mut n = 0;
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                let reply = replies[n.min(replies.len() - 1)].clone();
                n += 1;
                let log = log.clone();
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
    let request_line = lines.next().unwrap_or_default().to_owned();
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
        request_line,
        headers,
        body,
    });
    if reply.stall {
        tokio::time::sleep(Duration::from_secs(3600)).await;
        return;
    }
    let mut response = format!("HTTP/1.1 {} Reply\r\n", reply.status);
    for (name, value) in &reply.headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str("connection: close\r\n\r\n");
    if socket.write_all(response.as_bytes()).await.is_err() {
        return;
    }
    for (i, chunk) in reply.chunks.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(reply.pause).await;
        }
        if socket.write_all(chunk).await.is_err() {
            return;
        }
        let _ = socket.flush().await;
    }
    let _ = socket.shutdown().await;
}

/// A fixture split into its events (with LF line ends, whatever the checkout did).
fn events_of(name: &str) -> Vec<Vec<u8>> {
    String::from_utf8(common::fixture(name))
        .unwrap()
        .replace("\r\n", "\n")
        .split_inclusive("\n\n")
        .map(|event| event.as_bytes().to_vec())
        .collect()
}

fn fast_retries() -> RetryPolicy {
    RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(10),
        max_delay: Duration::from_millis(50),
        max_retry_after: Duration::from_secs(5),
    }
}

fn provider(server: &Server, wire: Wire) -> ByokProvider {
    let mut config = ByokConfig::new(server.url.clone(), KEY, wire);
    config.retry = fast_retries();
    ByokProvider::new(config).unwrap()
}

fn simple_request() -> ChatRequest {
    ChatRequest {
        model: "example-model".into(),
        messages: vec![Message::User(Content::Text("hi".into()))],
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        response_format: Some(ResponseFormat::JsonObject),
        max_output: Some(8192),
        reasoning: Reasoning::Default,
        purpose: Purpose::Chat,
        request_id: new_request_id(),
    }
}

async fn drain(stream: ChatStream) -> (Vec<Result<StreamEvent, LlmError>>, Timing) {
    let events = stream.events.collect().await;
    (events, stream.timing.get())
}

#[tokio::test]
async fn sends_every_0_2_0_request_byte_for_byte() {
    let server = Server::start(vec![Reply::stream(common::fixture("text.sse"))]).await;
    let cases = common::baselines();
    for case in &cases {
        let client = provider(&server, case.wire);
        let stream = client
            .start(case.request.clone(), CancellationToken::new())
            .await
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let (events, _) = drain(stream).await;
        assert!(events.iter().all(Result::is_ok), "{}", case.name);
    }
    let seen = server.seen();
    assert_eq!(seen.len(), cases.len());
    for (case, seen) in cases.iter().zip(&seen) {
        assert!(seen.body == case.bytes, "{}: body differs", case.name);
        assert_eq!(seen.request_line, "POST /v1/chat/completions HTTP/1.1");
        assert_eq!(seen.header("content-type"), Some("application/json"));
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {KEY}").as_str())
        );
        let studypal = seen
            .headers
            .iter()
            .filter(|(n, _)| n.starts_with("x-studypal"))
            .count();
        assert_eq!(studypal, 0, "BYOK sends no StudyPal headers");
    }
}

#[tokio::test]
async fn incomplete_sentence_document_retries_once_and_bills_both_responses() {
    use studypal_harness::{
        agent::events::{Envelope, EventBus, EventSink, TurnEvent, TurnStatus},
        channels::scene::Scene,
        llm::{
            catalog::{select_for_settings, ChatSettings},
            tokens::TokenEstimator,
        },
        registry::executor::Executor,
    };
    #[derive(Default)]
    struct Events(Mutex<Vec<TurnEvent>>);
    impl EventSink for Events {
        fn send(&self, e: &Envelope) {
            self.0.lock().unwrap().push(e.event.clone());
        }
    }
    // The SSE stream itself is complete. Only the document in the assistant
    // message is broken. Include usage in a separate, later chunk.
    let reply = |content: &str| {
        let text =
            serde_json::json!({"choices":[{"delta":{"content":content},"finish_reason":"stop"}]});
        let usage = serde_json::json!({"usage":{"prompt_tokens":15,"prompt_cache_hit_tokens":9,"completion_tokens":4}});
        Reply::stream(format!("data: {text}\n\ndata: {usage}\n\ndata: [DONE]\n\n").into_bytes())
    };
    let server = Server::start(vec![
        reply(r#"{"sentences":[{"display":"broken"#),
        reply(turn::ANSWER),
    ])
    .await;
    let cap = turn::capability();
    let selection =
        select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    let log = Arc::new(Events::default());
    let report = turn::runner(
        &provider(&server, selection.wire),
        &selection,
        &Executor::new(),
        &EventBus::new(64, vec![log.clone()]),
        &TokenEstimator::default(),
    )
    .run(&cap, turn::input(&Scene::default()), Default::default())
    .await;
    let sent = server.seen();
    let events = log.0.lock().unwrap();
    let captions = events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Sentence { display, speech } => Some((display.as_str(), speech.as_str())),
            _ => None,
        })
        .collect::<Vec<_>>();
    let receipts = events
        .iter()
        .filter(|e| matches!(e, TurnEvent::RequestUsage { .. }))
        .count();
    println!(
        "requests={} receipts={receipts} usage={:?} captions={captions:?}",
        sent.len(),
        report.usage
    );
    assert_eq!(report.status, TurnStatus::Completed);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].body, sent[1].body);
    assert_eq!(captions, [("First.", "First."), ("Second.", "Second.")]);
    assert!(!events.iter().any(|e| matches!(e, TurnEvent::Error { .. })));
    assert_eq!(receipts, 2);
    assert_eq!(
        (
            report.usage.input_tokens,
            report.usage.cached_tokens,
            report.usage.output_tokens
        ),
        (30, 18, 8)
    );
    assert_eq!(report.ledgers.len(), 2);
    assert_eq!(report.ledgers[0].total(), report.ledgers[1].total());
    assert_eq!(report.messages.len(), 1);
    assert!(
        matches!(&report.messages[0], Message::Assistant{content:Some(s),..} if s==turn::ANSWER)
    );
}

#[tokio::test]
async fn streams_text_and_records_timing() {
    let mut reply = Reply::stream(Vec::new());
    reply.chunks = events_of("text.sse");
    reply.pause = Duration::from_millis(30);
    let server = Server::start(vec![reply]).await;
    let stream = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, timing) = drain(stream).await;
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            Ok(StreamEvent::Text(t)) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        text,
        r#"{"sentences":[{"display":"先看左边。","speech":"先看左边。"}]}"#
    );
    assert_eq!(
        events.last(),
        Some(&Ok(StreamEvent::Done {
            finish: FinishReason::Stop
        }))
    );
    let first = timing.first_token.unwrap();
    let total = timing.total.unwrap();
    assert!(first >= Duration::from_millis(30), "{first:?}");
    assert!(
        total >= first + Duration::from_millis(60),
        "{first:?} {total:?}"
    );
    assert_eq!(timing.attempts, 1);
}

#[tokio::test]
async fn http_errors_become_protocol_codes_without_retrying_the_rest() {
    let cases = [
        (
            401,
            r#"{"error":{"code":"invalid_api_key","message":"bad"}}"#,
            ErrorCode::Unauthorized,
        ),
        (
            402,
            r#"{"error":{"message":"Insufficient Balance"}}"#,
            ErrorCode::InsufficientCredits,
        ),
        (403, "", ErrorCode::Forbidden),
        (
            404,
            r#"{"error":{"code":"model_not_found","message":"no"}}"#,
            ErrorCode::ModelUnsupported,
        ),
        (
            400,
            r#"{"error":{"message":"This model's maximum context length is 65536"}}"#,
            ErrorCode::ContextTooLong,
        ),
        (
            400,
            r#"{"error":{"code":"content_filter","message":"no"}}"#,
            ErrorCode::ContentBlocked,
        ),
        (500, "oops", ErrorCode::Internal),
    ];
    for (status, body, code) in cases {
        let server = Server::start(vec![Reply::error(status, body)]).await;
        let error = provider(&server, Wire::default())
            .start(simple_request(), CancellationToken::new())
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, code, "HTTP {status} {body}");
        assert_eq!(server.seen().len(), 1, "HTTP {status} is not retried");
    }
}

#[tokio::test]
async fn retries_unavailable_then_succeeds_with_the_same_body() {
    let server = Server::start(vec![
        Reply::error(503, r#"{"error":{"message":"Server is busy"}}"#),
        Reply::error(502, "<html>Bad Gateway</html>"),
        Reply::stream(common::fixture("text.sse")),
    ])
    .await;
    let stream = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, timing) = drain(stream).await;
    assert!(events.iter().all(Result::is_ok));
    assert_eq!(timing.attempts, 3);
    let seen = server.seen();
    assert_eq!(seen.len(), 3);
    assert!(
        seen.iter().all(|s| s.body == seen[0].body),
        "a retry sends the same request"
    );
}

#[tokio::test]
async fn gives_up_after_two_retries() {
    let server = Server::start(vec![Reply::error(503, "")]).await;
    let error = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::UpstreamUnavailable);
    assert_eq!(server.seen().len(), 3);
}

#[tokio::test]
async fn honours_retry_after() {
    let server = Server::start(vec![
        Reply::error(
            429,
            r#"{"error":{"code":"rate_limit_exceeded","message":"slow"}}"#,
        )
        .header("retry-after", "1"),
        Reply::stream(common::fixture("text.sse")),
    ])
    .await;
    let began = Instant::now();
    let stream = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    assert!(began.elapsed() >= Duration::from_secs(1), "waited as asked");
    let (events, _) = drain(stream).await;
    assert!(events.iter().all(Result::is_ok));
    assert_eq!(server.seen().len(), 2);
}

#[tokio::test]
async fn a_long_retry_after_goes_to_the_caller() {
    let server = Server::start(vec![Reply::error(
        429,
        r#"{"error":{"code":"rate_limited","message":"later"}}"#,
    )
    .header("retry-after", "60")])
    .await;
    let error = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::RateLimited);
    assert_eq!(error.retry_after, Some(Duration::from_secs(60)));
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn a_connection_refused_is_retried_as_network() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut config = ByokConfig::new(format!("http://127.0.0.1:{port}"), KEY, Wire::default());
    config.retry = fast_retries();
    let stream = ByokProvider::new(config)
        .unwrap()
        .start(simple_request(), CancellationToken::new())
        .await;
    let error = stream.err().unwrap();
    assert_eq!(error.code, ErrorCode::Network);
}

#[tokio::test]
async fn a_stream_that_breaks_after_output_is_not_retried() {
    let server = Server::start(vec![
        Reply::stream(common::fixture("cut_off.sse")),
        Reply::stream(common::fixture("text.sse")),
    ])
    .await;
    let stream = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, _) = drain(stream).await;
    assert_eq!(events.len(), 3);
    assert_eq!(events[2].as_ref().unwrap_err().code, ErrorCode::Network);
    assert_eq!(server.seen().len(), 1, "output had started");
}

#[tokio::test]
async fn an_unavailable_error_before_any_output_is_retried() {
    let error_first =
        b"data: {\"error\":{\"code\":\"upstream_unavailable\",\"message\":\"busy\"}}\n\n";
    let server = Server::start(vec![
        Reply::stream(error_first.to_vec()),
        Reply::stream(common::fixture("text.sse")),
    ])
    .await;
    let stream = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, timing) = drain(stream).await;
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    assert_eq!(timing.attempts, 2);
}

#[tokio::test]
async fn drops_max_tokens_once_when_the_service_rejects_it() {
    let server = Server::start(vec![
        Reply::error(400, r#"{"error":{"message":"max_tokens must be <= 4096"}}"#),
        Reply::stream(common::fixture("text.sse")),
    ])
    .await;
    let stream = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, _) = drain(stream).await;
    assert!(events.iter().all(Result::is_ok));
    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    let first: Value = serde_json::from_slice(&seen[0].body).unwrap();
    let mut expected = first.clone();
    expected.as_object_mut().unwrap().remove("max_tokens");
    assert_eq!(first["max_tokens"], 8192);
    assert_eq!(
        seen[1].body,
        serde_json::to_vec(&expected).unwrap(),
        "the same request without max_tokens"
    );
}

#[tokio::test]
async fn drops_max_tokens_only_once() {
    let rejection = r#"{"error":{"message":"max_tokens too large"}}"#;
    let server = Server::start(vec![Reply::error(400, rejection)]).await;
    let error = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(server.seen().len(), 2);
}

#[tokio::test]
async fn times_out_waiting_for_an_answer() {
    let server = Server::start(vec![Reply::stall()]).await;
    let mut config = ByokConfig::new(server.url.clone(), KEY, Wire::default());
    config.timeout = Duration::from_millis(300);
    let began = Instant::now();
    let result = ByokProvider::new(config)
        .unwrap()
        .start(simple_request(), CancellationToken::new())
        .await;
    assert_eq!(result.err().unwrap().code, ErrorCode::Timeout);
    assert!(began.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn times_out_when_a_stream_goes_quiet() {
    let mut reply = Reply::stream(Vec::new());
    reply.chunks = vec![
        common::fixture("text.sse")[..200].to_vec(),
        b"never sent in time".to_vec(),
    ];
    reply.pause = Duration::from_secs(3600);
    let server = Server::start(vec![reply]).await;
    let mut config = ByokConfig::new(server.url.clone(), KEY, Wire::default());
    config.timeout = Duration::from_millis(400);
    let stream = ByokProvider::new(config)
        .unwrap()
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, timing) = drain(stream).await;
    assert_eq!(
        events.last().unwrap().as_ref().unwrap_err().code,
        ErrorCode::Timeout
    );
    assert!(timing.total.unwrap() < Duration::from_secs(3));
}

#[tokio::test]
async fn cancelling_ends_at_once() {
    let server = Server::start(vec![Reply::stall()]).await;
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.cancel();
    });
    let began = Instant::now();
    let result = provider(&server, Wire::default())
        .start(simple_request(), cancel)
        .await;
    assert_eq!(result.err().unwrap().code, ErrorCode::Cancelled);
    assert!(began.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn cancelling_mid_stream_ends_the_stream() {
    let mut reply = Reply::stream(Vec::new());
    // The first event carries no text; the second does. Then the stream goes quiet.
    let events = events_of("text.sse");
    reply.chunks = vec![[events[0].clone(), events[1].clone()].concat(), Vec::new()];
    reply.pause = Duration::from_secs(3600);
    let server = Server::start(vec![reply]).await;
    let cancel = CancellationToken::new();
    let mut stream = provider(&server, Wire::default())
        .start(simple_request(), cancel.clone())
        .await
        .unwrap();
    let first = stream.events.next().await.unwrap();
    assert!(first.is_ok());
    cancel.cancel();
    let next = stream.events.next().await.unwrap();
    assert_eq!(next.unwrap_err().code, ErrorCode::Cancelled);
    assert!(stream.events.next().await.is_none());
}

#[tokio::test]
async fn the_key_never_leaks_into_errors() {
    let echo = format!(r#"{{"error":{{"message":"Incorrect API key provided: {KEY}"}}}}"#);
    let server = Server::start(vec![Reply::error(401, &echo)]).await;
    let error = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::Unauthorized);
    assert!(!error.message.contains(KEY), "{}", error.message);
    assert!(!format!("{error:?}").contains(KEY));
    assert!(!error.to_string().contains(KEY));

    let in_stream = format!("data: {{\"error\":{{\"message\":\"key {KEY} revoked\"}}}}\n\n");
    let server = Server::start(vec![Reply::stream(in_stream.into_bytes())]).await;
    let stream = provider(&server, Wire::default())
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, _) = drain(stream).await;
    let error = events.last().unwrap().as_ref().unwrap_err();
    assert!(!error.message.contains(KEY), "{}", error.message);
}

#[tokio::test]
async fn opencode_go_gets_the_session_and_the_apps_name_and_others_do_not() {
    use studypal_harness::llm::catalog::{select_for_settings, ChatSettings};
    let server = Server::start(vec![Reply::stream(common::fixture("text.sse"))]).await;
    let go = server.url.replace("/v1", "/inference/go");
    let wire = select_for_settings(
        &ChatSettings {
            url: go.clone(),
            model: "kimi-k3".into(),
        },
        Purpose::Chat,
        Default::default(),
    )
    .unwrap()
    .wire;
    for url in [&go, &server.url] {
        let mut config = ByokConfig::new(url.clone(), KEY, wire);
        config.identity = Some(Identity {
            agent: "StudyPal/1.2.3".into(),
            session: "abc123".into(),
        });
        let stream = ByokProvider::new(config)
            .unwrap()
            .start(simple_request(), CancellationToken::new())
            .await
            .unwrap();
        drain(stream).await;
    }
    let seen = server.seen();
    assert_eq!(
        seen[0].request_line,
        "POST /inference/go/openai/v1/chat/completions HTTP/1.1"
    );
    assert_eq!(seen[0].header("x-opencode-session"), Some("abc123"));
    assert_eq!(seen[0].header("user-agent"), Some("StudyPal/1.2.3"));
    assert_eq!(seen[1].header("x-opencode-session"), None);
    assert_eq!(seen[1].header("user-agent"), None);
}

#[tokio::test]
async fn opencode_go_gets_a_refused_field_another_way() {
    use studypal_harness::llm::catalog::{select_for_settings, ChatSettings};
    let refuse = |field: &str| {
        let text = format!(r#"{{"error":{{"message":"invalid value for '{field}'"}}}}"#);
        Reply::error(400, &text)
    };
    let server = Server::start(vec![
        refuse("tool_choice"),
        refuse("response_format"),
        refuse("reasoning_effort"),
        Reply::stream(common::fixture("text.sse")),
        refuse("tool_choice"),
    ])
    .await;
    let go = server.url.replace("/v1", "/inference/go");
    let settings = ChatSettings {
        url: go.clone(),
        model: "deepseek-v4.1-flash".into(),
    };
    let wire = select_for_settings(&settings, Purpose::Chat, Default::default())
        .unwrap()
        .wire;
    let mut request = simple_request();
    request.tools = vec![ToolSchema {
        name: "remember".into(),
        description: "save".into(),
        parameters: serde_json::json!({"type": "object"}),
    }];
    request.tool_choice = ToolChoice::Required;
    request.response_format = Some(ResponseFormat::JsonObject);
    request.reasoning = Reasoning::Off;
    let mut config = ByokConfig::new(go, KEY, wire);
    config.identity = Some(Identity {
        agent: "StudyPal/1.2.3".into(),
        session: "abc123".into(),
    });
    let stream = ByokProvider::new(config)
        .unwrap()
        .start(request.clone(), CancellationToken::new())
        .await
        .unwrap();
    drain(stream).await;
    let seen = server.seen();
    let body = |i: usize| serde_json::from_slice::<serde_json::Value>(&seen[i].body).unwrap();
    assert_eq!(body(0)["tool_choice"], "required");
    assert_eq!(body(1)["tool_choice"], "auto");
    assert!(body(1).get("response_format").is_some());
    assert!(body(2).get("response_format").is_none());
    assert!(body(2).get("reasoning_effort").is_some());
    assert!(body(3).get("reasoning_effort").is_none());

    // Any other service keeps the plain error.
    let error = ByokProvider::new(ByokConfig::new(server.url.clone(), KEY, wire))
        .unwrap()
        .start(request, CancellationToken::new())
        .await;
    assert!(error.is_err());
    assert_eq!(server.seen().len(), 5);
}

#[tokio::test]
async fn an_empty_key_sends_no_authorization() {
    let server = Server::start(vec![Reply::stream(common::fixture("text.sse"))]).await;
    let client =
        ByokProvider::new(ByokConfig::new(server.url.clone(), "", Wire::default())).unwrap();
    let (events, _) = drain(
        client
            .start(simple_request(), CancellationToken::new())
            .await
            .unwrap(),
    )
    .await;
    assert!(events.iter().all(Result::is_ok));
    assert_eq!(server.seen()[0].header("authorization"), None);
}

#[tokio::test]
async fn works_as_a_provider() {
    let server = Server::start(vec![Reply::stream(common::fixture("parallel_tools.sse"))]).await;
    let mut config = ByokConfig::new(server.url.clone(), KEY, Wire::default());
    config
        .catalog
        .defaults
        .insert(Purpose::Chat, "example-model".into());
    let provider: Arc<dyn Provider> = Arc::new(ByokProvider::new(config).unwrap());
    assert_eq!(provider.id(), "byok");
    assert_eq!(
        provider.catalog().await.unwrap().defaults[&Purpose::Chat],
        "example-model"
    );
    let events: Vec<_> = provider
        .chat(simple_request(), CancellationToken::new())
        .await
        .unwrap()
        .collect()
        .await;
    let mut calls = ToolCallAssembler::default();
    for event in &events {
        calls.push(event.as_ref().unwrap());
    }
    assert_eq!(calls.finish().unwrap().len(), 2);
}

const STALL: Duration = Duration::from_millis(500);

fn short_watchdog(server: &Server) -> ByokProvider {
    let mut config = ByokConfig::new(&server.url, KEY, Wire::default());
    assert_eq!(config.progress_timeout, Duration::from_secs(45));
    config.progress_timeout = STALL;
    ByokProvider::new(config).unwrap()
}

fn heartbeats() -> Reply {
    let mut reply = Reply::stream(Vec::new());
    let chunk = concat!(
        ": keep-alive\n\n",
        "data: {\"choices\":[{\"delta\":{}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\" \",\"reasoning_content\":\"\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0}]}}]}\n\n",
        "data: {\"usage\":{\"prompt_tokens\":17}}\n\n"
    );
    reply.chunks = vec![chunk.as_bytes().to_vec(); 12];
    reply.pause = Duration::from_millis(100);
    reply.chunks.push(b"data: [DONE]\n\n".to_vec());
    reply
}

#[tokio::test]
async fn heartbeats_and_usage_do_not_buy_more_time() {
    let server = Server::start(vec![heartbeats()]).await;
    let stream = short_watchdog(&server)
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (mut events, timing) = drain(stream).await;
    let error = events.pop().unwrap().unwrap_err();
    assert_eq!(error.code.as_str(), "timeout");
    assert!(error.code.user_message(Language::Chinese).contains("重试"));
    assert!(events
        .iter()
        .any(|e| matches!(e, Ok(StreamEvent::Usage(_)))));
    assert!(events
        .iter()
        .all(|e| matches!(e, Ok(StreamEvent::Usage(_) | StreamEvent::Text(_)))));
    assert_eq!(timing.first_token, None);
    assert!(timing.total.unwrap() >= STALL);
    assert_eq!(timing.attempts, 1);
}

#[tokio::test]
async fn a_partial_answer_can_still_stall() {
    let mut reply = heartbeats();
    reply.chunks[2] = b"data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n".to_vec();
    let server = Server::start(vec![reply]).await;
    let stream = short_watchdog(&server)
        .start(simple_request(), CancellationToken::new())
        .await
        .unwrap();
    let (events, timing) = drain(stream).await;
    assert_eq!(
        events.last().unwrap().as_ref().unwrap_err().code,
        ErrorCode::Timeout
    );
    assert!(timing.total.unwrap() >= timing.first_token.unwrap() + STALL);
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn reasoning_text_and_tool_fragments_each_extend_the_wait() {
    let mut reply = Reply::stream(Vec::new());
    reply.pause = Duration::from_millis(100);
    for delta in [
        r#"{"reasoning_content":"thinking"}"#,
        r#"{"content":"text"}"#,
        r#"{"tool_calls":[{"index":0,"function":{"arguments":"x"}}]}"#,
    ] {
        let chunk = format!("data: {{\"choices\":[{{\"delta\":{delta}}}]}}\n\n");
        reply.chunks.extend(vec![chunk.into_bytes(); 7]);
    }
    reply.chunks.push(b"data: [DONE]\n\n".to_vec());
    let server = Server::start(vec![reply]).await;
    let mut request = simple_request();
    request.reasoning = Reasoning::On;
    let stream = short_watchdog(&server)
        .start(request, CancellationToken::new())
        .await
        .unwrap();
    let (events, timing) = drain(stream).await;
    assert!(matches!(
        events.first(),
        Some(Ok(StreamEvent::Reasoning(_)))
    ));
    assert!(matches!(events.last(), Some(Ok(StreamEvent::Done { .. }))));
    assert!(timing.total.unwrap() > 3 * STALL);
    assert_eq!(timing.attempts, 1);
}

#[tokio::test]
async fn compact_and_memory_stop_on_heartbeats_and_keep_usage() {
    use studypal_harness::agent::compact::structured;
    let server = Server::start(vec![heartbeats()]).await;
    let client = short_watchdog(&server);
    for purpose in [Purpose::Compact, Purpose::Memory] {
        let report = structured(
            &client,
            "local",
            purpose,
            "JSON",
            vec![Part::Text("test".into())],
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(report.result.unwrap_err(), "timeout");
        assert_eq!(report.receipt.unwrap().usage.input_tokens, 17);
    }
    assert_eq!(server.seen().len(), 2);
}

#[tokio::test]
async fn retry_wait_is_part_of_the_same_progress_budget() {
    let server = Server::start(vec![
        Reply::error(429, "").header("retry-after", "1"),
        Reply::stream(common::fixture("text.sse")),
    ])
    .await;
    let result = short_watchdog(&server)
        .start(simple_request(), CancellationToken::new())
        .await;
    assert_eq!(result.err().unwrap().code, ErrorCode::Timeout);
    assert_eq!(server.seen().len(), 1);
}
