//! Tests of the model interface against recorded (fake) responses in tests/fixtures/llm
//! and the 0.2.0 request baseline in the repository's tests/fixtures/baseline-0.2.0.

use futures_util::stream::{self, StreamExt};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use studypal_harness::llm;
use studypal_harness::llm::*;
use tokio_util::sync::CancellationToken;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/llm")
        .join(name);
    // A Windows checkout may turn the line ends into CRLF; the decoder accepts both,
    // and the CRLF test below checks that explicitly.
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The body split into pieces of `size` bytes, as a network might deliver it.
fn pieces(body: &[u8], size: usize) -> Vec<Result<Vec<u8>, Infallible>> {
    body.chunks(size).map(|c| Ok(c.to_vec())).collect()
}

async fn collect(body: &[u8], size: usize) -> Vec<Result<StreamEvent, LlmError>> {
    events(stream::iter(pieces(body, size))).collect().await
}

/// Parses the body whole and in pieces of every small size (which splits lines and
/// multi-byte characters), and checks all give the same events.
async fn parse(name: &str) -> Vec<Result<StreamEvent, LlmError>> {
    let body = fixture(name);
    let whole = collect(&body, body.len().max(1)).await;
    for size in 1..=9 {
        assert_eq!(
            collect(&body, size).await,
            whole,
            "{name} split every {size} bytes"
        );
    }
    whole
}

fn text(s: &str) -> Result<StreamEvent, LlmError> {
    Ok(StreamEvent::Text(s.into()))
}

fn done(finish: FinishReason) -> Result<StreamEvent, LlmError> {
    Ok(StreamEvent::Done { finish })
}

fn usage(input: u32, cached: u32, output: u32) -> Result<StreamEvent, LlmError> {
    Ok(StreamEvent::Usage(Usage {
        input_tokens: input,
        cached_tokens: cached,
        output_tokens: output,
    }))
}

#[tokio::test]
async fn plain_text_with_usage() {
    let events = parse("text.sse").await;
    assert_eq!(
        events,
        vec![
            text("{\"sentences\":[{\"display\":\"先看"),
            text("左边。\",\"speech\":\"先看左边。\"}]}"),
            usage(5210, 4096, 38),
            done(FinishReason::Stop),
        ]
    );
}

#[tokio::test]
async fn crlf_line_ends() {
    let body = String::from_utf8(fixture("text.sse"))
        .unwrap()
        .replace("\r\n", "\n");
    let crlf = body.replace('\n', "\r\n");
    let lf_events = collect(body.as_bytes(), 5).await;
    assert_eq!(collect(crlf.as_bytes(), 5).await, lf_events);
    assert_eq!(lf_events.len(), 4);
}

#[tokio::test]
async fn parallel_tool_calls_in_fragments() {
    let events = parse("parallel_tools.sse").await;
    let mut calls = ToolCallAssembler::default();
    let mut rest = Vec::new();
    for event in &events {
        let event = event.as_ref().unwrap();
        if !calls.push(event) {
            rest.push(event.clone());
        }
    }
    assert_eq!(
        calls.finish().unwrap(),
        vec![
            ToolCall {
                id: "call_a".into(),
                name: "read_aloud".into(),
                arguments: r#"{"text":"床前明月光","rate":0.8,"language":"zh"}"#.into(),
            },
            ToolCall {
                id: "call_b".into(),
                name: "read_turns".into(),
                arguments: r#"{"turns":[3,4]}"#.into(),
            },
        ]
    );
    assert_eq!(
        rest,
        vec![
            StreamEvent::Usage(Usage {
                input_tokens: 812,
                cached_tokens: 0,
                output_tokens: 44
            }),
            StreamEvent::Done {
                finish: FinishReason::ToolCalls
            },
        ]
    );
}

#[test]
fn assembler_fills_gaps() {
    let mut calls = ToolCallAssembler::default();
    assert!(calls.is_empty());
    let piece =
        |index, id: Option<&str>, name: Option<&str>, args: &str| StreamEvent::ToolCallDelta {
            index,
            id: id.map(Into::into),
            name: name.map(Into::into),
            args_fragment: args.into(),
        };
    calls.push(&piece(2, None, Some("read_aloud"), ""));
    calls.push(&piece(2, None, Some("read_aloud"), ""));
    assert!(!calls.push(&StreamEvent::Text("x".into())));
    let done = calls.finish().unwrap();
    assert_eq!(done[0].id, "call_2", "a missing id gets one");
    assert_eq!(done[0].name, "read_aloud", "a repeated name is not doubled");
    assert_eq!(
        done[0].arguments, "{}",
        "no arguments become an empty object"
    );

    let mut nameless = ToolCallAssembler::default();
    nameless.push(&piece(0, Some("c"), None, "{}"));
    assert_eq!(nameless.finish().unwrap_err().code, ErrorCode::Internal);
}

#[tokio::test]
async fn unknown_fields_and_sse_extras_are_ignored() {
    let events = parse("unknown_fields.sse").await;
    assert_eq!(
        events,
        vec![
            text("好"),
            text("的。"),
            usage(10, 0, 3),
            done(FinishReason::Stop)
        ]
    );
}

#[tokio::test]
async fn a_stream_cut_off_midway_is_a_network_error() {
    let events = parse("cut_off.sse").await;
    assert_eq!(events.len(), 3);
    assert_eq!(events[0], text("{\"sentences\":[{\"display\":\"第一步"));
    assert_eq!(events[1], text("，两边"));
    assert_eq!(events[2].as_ref().unwrap_err().code, ErrorCode::Network);
}

#[tokio::test]
async fn a_finish_reason_without_done_still_completes() {
    let events = parse("length.sse").await;
    assert_eq!(events, vec![text("很长的回答"), done(FinishReason::Length)]);
}

#[tokio::test]
async fn an_error_inside_the_stream_ends_it() {
    let events = parse("stream_error.sse").await;
    assert_eq!(events.len(), 2, "nothing after the error is read");
    assert_eq!(events[0], text("先"));
    let error = events[1].as_ref().unwrap_err();
    assert_eq!(error.code, ErrorCode::UpstreamUnavailable);
    assert_eq!(error.retry_after, Some(Duration::from_secs(2)));
}

#[tokio::test]
async fn a_broken_connection_is_a_network_error() {
    let body = fixture("text.sse");
    let mut items: Vec<Result<Vec<u8>, String>> = vec![Ok(body[..200].to_vec())];
    items.push(Err("connection reset".into()));
    items.push(Ok(body[200..].to_vec()));
    let events: Vec<_> = events(stream::iter(items)).collect().await;
    let last = events.last().unwrap().as_ref().unwrap_err();
    assert_eq!(last.code, ErrorCode::Network);
    assert!(last.message.contains("connection reset"));
    assert!(events[..events.len() - 1].iter().all(Result::is_ok));
}

#[test]
fn unreadable_data_is_an_error() {
    let mut parser = ChunkParser::default();
    let error = parser.data("{not json").unwrap_err();
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(parser.data("").unwrap().is_empty());
}

#[test]
fn the_decoder_joins_data_lines_and_skips_the_rest() {
    let mut decoder = SseDecoder::default();
    assert!(decoder.push(b": hi\nevent: x\ndata: a\n").is_empty());
    assert_eq!(decoder.push(b"data:b\n\n"), vec!["a\nb".to_owned()]);
    assert_eq!(decoder.push(b"data\n\n"), vec![String::new()]);
    assert!(decoder.push(b"data: tail").is_empty());
    assert_eq!(decoder.finish(), Some("tail".to_owned()));
    assert_eq!(decoder.finish(), None);
}

// ---- errors ----

#[derive(serde::Deserialize)]
struct HttpCase {
    name: String,
    status: u16,
    #[serde(default)]
    retry_after_header: Option<String>,
    body: String,
    expect: ErrorCode,
    #[serde(default)]
    retry_after_secs: Option<u64>,
}

fn http_cases() -> Vec<HttpCase> {
    serde_json::from_slice(&fixture("http_errors.json")).unwrap()
}

#[test]
fn http_errors_map_to_protocol_codes() {
    for case in http_cases() {
        let error = LlmError::from_http(
            case.status,
            case.retry_after_header.as_deref(),
            case.body.as_bytes(),
        );
        assert_eq!(error.code, case.expect, "{}", case.name);
        assert_eq!(
            error.retry_after,
            case.retry_after_secs.map(Duration::from_secs),
            "{}",
            case.name
        );
        assert!(error.message.starts_with(&format!("HTTP {}", case.status)));
    }
}

#[tokio::test]
async fn every_error_code_has_a_mapping() {
    let mut seen: HashSet<ErrorCode> = http_cases().into_iter().map(|c| c.expect).collect();
    let cut = parse("cut_off.sse").await;
    seen.insert(cut.last().unwrap().as_ref().unwrap_err().code);
    seen.insert(LlmError::timeout().code);
    seen.insert(LlmError::cancelled().code);
    for code in ErrorCode::ALL {
        assert!(
            seen.contains(&code),
            "{code:?} is never produced by any mapping"
        );
    }
}

#[test]
fn every_error_code_has_messages_and_a_protocol_name() {
    for code in ErrorCode::ALL {
        assert_eq!(ErrorCode::from_protocol(code.as_str()), Some(code));
        assert_eq!(serde_json::to_value(code).unwrap(), json!(code.as_str()));
        for language in [Language::Chinese, Language::English] {
            assert!(!code.user_message(language).is_empty(), "{code:?}");
        }
    }
    let messages: HashSet<_> = ErrorCode::ALL
        .iter()
        .map(|c| c.user_message(Language::Chinese))
        .collect();
    assert_eq!(
        messages.len(),
        ErrorCode::ALL.len(),
        "each code says something different"
    );
    let retried: Vec<_> = ErrorCode::ALL
        .into_iter()
        .filter(|c| c.retryable())
        .collect();
    assert_eq!(
        retried,
        [
            ErrorCode::RateLimited,
            ErrorCode::UpstreamUnavailable,
            ErrorCode::Network
        ]
    );
}

#[test]
fn long_messages_are_clipped() {
    let body = format!("{{\"error\":{{\"message\":\"{}\"}}}}", "很".repeat(2000));
    let error = LlmError::from_http(500, None, body.as_bytes());
    assert!(error.message.chars().count() <= 501);
}

#[test]
fn output_limit_rejection_matches_0_2_0() {
    assert!(llm::error::rejects_output_limit(
        400,
        "max_tokens is too large"
    ));
    assert!(!llm::error::rejects_output_limit(500, "max_tokens"));
    assert!(!llm::error::rejects_output_limit(400, "bad image"));
}

// ---- requests ----

fn baseline_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/baseline-0.2.0")
}

/// Reads a recorded 0.2.0 request body back into a [`ChatRequest`].
fn request_from_body(body: &Value) -> (ChatRequest, Wire) {
    let messages = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| match m["role"].as_str().unwrap() {
            "system" => Message::System(m["content"].as_str().unwrap().into()),
            "assistant" => Message::Assistant {
                content: Some(m["content"].as_str().unwrap().into()),
                tool_calls: Vec::new(),
            },
            "user" => Message::User(match &m["content"] {
                Value::String(s) => Content::Text(s.clone()),
                Value::Array(parts) => Content::Parts(
                    parts
                        .iter()
                        .map(|p| match p["type"].as_str().unwrap() {
                            "text" => Part::Text(p["text"].as_str().unwrap().into()),
                            "image_url" => {
                                Part::Image(p["image_url"]["url"].as_str().unwrap().into())
                            }
                            other => panic!("unexpected part {other}"),
                        })
                        .collect(),
                ),
                other => panic!("unexpected content {other}"),
            }),
            other => panic!("unexpected role {other}"),
        })
        .collect();
    assert_eq!(body["stream"], json!(true));
    let thinking = body.get("thinking").is_some();
    if thinking {
        assert_eq!(body["thinking"], json!({"type": "disabled"}));
    }
    let request = ChatRequest {
        model: body["model"].as_str().unwrap().into(),
        messages,
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        response_format: (body["response_format"] == json!({"type": "json_object"}))
            .then_some(ResponseFormat::JsonObject),
        max_output: body["max_tokens"].as_u64().map(|n| n as u32),
        reasoning: if thinking {
            Reasoning::Off
        } else {
            Reasoning::Default
        },
        purpose: Purpose::Chat,
        request_id: new_request_id(),
    };
    let wire = Wire {
        reasoning: if thinking {
            ReasoningField::Thinking
        } else {
            ReasoningField::None
        },
        include_usage: false,
    };
    (request, wire)
}

#[test]
fn the_types_express_every_0_2_0_request_byte_for_byte() {
    let mut count = 0;
    for entry in std::fs::read_dir(baseline_folder()).unwrap() {
        let path = entry.unwrap().path();
        if !path.to_string_lossy().ends_with(".request.json") {
            continue;
        }
        let recorded = std::fs::read(&path).unwrap();
        let (request, wire) = request_from_body(&serde_json::from_slice(&recorded).unwrap());
        let sent = serde_json::to_vec(&request.body(&wire)).unwrap();
        assert!(sent == recorded, "{} differs", path.display());
        count += 1;
    }
    assert_eq!(count, 23, "every recorded 0.2.0 request is covered");
}

#[test]
fn tools_tool_results_and_wire_options() {
    let request = ChatRequest {
        model: "example-model".into(),
        messages: vec![
            Message::System("规则".into()),
            Message::User(Content::Text("读一下".into())),
            Message::Assistant {
                content: None,
                tool_calls: vec![ToolCall {
                    id: "call_a".into(),
                    name: "read_aloud".into(),
                    arguments: r#"{"text":"你好"}"#.into(),
                }],
            },
            Message::Tool {
                call_id: "call_a".into(),
                content: "已朗读".into(),
            },
        ],
        tools: vec![ToolSchema {
            name: "read_aloud".into(),
            description: "Read a passage aloud.".into(),
            parameters: json!({"type": "object", "properties": {"text": {"type": "string"}}}),
        }],
        tool_choice: ToolChoice::None,
        response_format: None,
        max_output: None,
        reasoning: Reasoning::Off,
        purpose: Purpose::Live,
        request_id: new_request_id(),
    };
    let body = request.body(&Wire {
        reasoning: ReasoningField::StudyPal,
        include_usage: true,
    });
    assert_eq!(
        body,
        json!({
            "model": "example-model",
            "stream": true,
            "stream_options": {"include_usage": true},
            "x_studypal": {"reasoning": "off"},
            "tool_choice": "none",
            "tools": [{"type": "function", "function": {
                "name": "read_aloud", "description": "Read a passage aloud.",
                "parameters": {"type": "object", "properties": {"text": {"type": "string"}}}}}],
            "messages": [
                {"role": "system", "content": "规则"},
                {"role": "user", "content": "读一下"},
                {"role": "assistant", "content": null, "tool_calls": [
                    {"id": "call_a", "type": "function",
                     "function": {"name": "read_aloud", "arguments": "{\"text\":\"你好\"}"}}]},
                {"role": "tool", "tool_call_id": "call_a", "content": "已朗读"}
            ]
        })
    );
    let thinking = request.body(&Wire {
        reasoning: ReasoningField::Thinking,
        include_usage: false,
    });
    assert_eq!(thinking["thinking"], json!({"type": "disabled"}));
    assert!(thinking.get("stream_options").is_none());
    let plain = ChatRequest {
        reasoning: Reasoning::Default,
        ..request
    }
    .body(&Wire {
        reasoning: ReasoningField::Thinking,
        include_usage: false,
    });
    assert!(plain.get("thinking").is_none(), "default sends no switch");
}

#[test]
fn request_ids_are_time_ordered_v7() {
    let first = new_request_id();
    let second = new_request_id();
    assert_eq!(first.get_version_num(), 7);
    assert!(second > first);
    assert_eq!(Purpose::Compact.as_str(), "compact");
}

// ---- provider ----

struct Recorded(&'static str);

#[async_trait::async_trait]
impl Provider for Recorded {
    fn id(&self) -> &str {
        "byok"
    }
    async fn catalog(&self) -> Result<Catalog, LlmError> {
        Ok(Catalog::default())
    }
    async fn chat(
        &self,
        _request: ChatRequest,
        _cancel: CancellationToken,
    ) -> Result<EventStream, LlmError> {
        Ok(events(stream::iter(pieces(&fixture(self.0), 64))))
    }
}

#[tokio::test]
async fn a_provider_works_behind_dyn() {
    let provider: Arc<dyn Provider> = Arc::new(Recorded("text.sse"));
    let request = ChatRequest {
        model: "m".into(),
        messages: vec![Message::User(Content::Text("hi".into()))],
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        response_format: Some(ResponseFormat::JsonObject),
        max_output: Some(8192),
        reasoning: Reasoning::Default,
        purpose: Purpose::Chat,
        request_id: new_request_id(),
    };
    let stream = provider
        .chat(request, CancellationToken::new())
        .await
        .unwrap();
    let events: Vec<_> = stream.collect().await;
    assert_eq!(events.last(), Some(&done(FinishReason::Stop)));
    assert_eq!(provider.id(), "byok");
    assert!(provider.catalog().await.unwrap().models.is_empty());
    let embed = provider.embed(&["x".into()]).await.unwrap_err();
    assert_eq!(embed.code, ErrorCode::ModelUnsupported);
}
