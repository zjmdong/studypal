//! Test-only metadata for synthetic requests. No raw request, response or error body.
use super::*;
use studypal_harness::llm::{Content, ErrorCode, Message, ToolCallAssembler};

pub(super) fn failure(row: &mut Value, stage: &str, clock: Instant, error: &LlmError) {
    // Keep the status from the client's fixed prefix, never the service's message.
    let message = &error.message;
    let status = message
        .strip_prefix("HTTP ")
        .and_then(|s| s.split_once(':'))
        .and_then(|(code, _)| code.parse::<u16>().ok())
        .filter(|code| (100..600).contains(code));
    let kind = if status.is_some() {
        "http"
    } else if message.starts_with("stream error: ") {
        "sse_error"
    } else if message.starts_with("unreadable stream data (") {
        "sse_json"
    } else if matches!(error.code, ErrorCode::Network | ErrorCode::Timeout) {
        "transport"
    } else {
        "other"
    };
    row["error"] = json!(error.code);
    row["error_stage"] = json!(stage);
    row["error_kind"] = json!(kind);
    row["http_status"] = json!(status);
    row["elapsed_ms"] = json!(clock.elapsed().as_millis());
}

pub(super) struct Probe {
    tools: ToolCallAssembler,
    delta_seen: bool,
    words: Vec<String>,
}

impl Probe {
    pub(super) fn new(messages: &[Message]) -> Self {
        let words = messages
            .iter()
            .filter_map(|message| match message {
                Message::User(Content::Text(text)) => Some(text),
                _ => None,
            })
            .flat_map(|text| text.split(|c: char| !c.is_ascii_alphabetic()))
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        Self {
            tools: ToolCallAssembler::default(),
            delta_seen: false,
            words,
        }
    }

    // Preserve the exact argument string, including incorrect wording and numbers.
    // Exclude links, paths, long identifiers and foreign strings absent from the fixture.
    fn safe(&self, raw: &str) -> bool {
        raw.len() <= 4096
            && !raw.contains(['@', '/', '\\'])
            && raw.matches('.').count() <= 1
            && raw.split(|c: char| !c.is_ascii_alphanumeric()).all(|part| {
                part == "text"
                    || (part.len() <= 5 && part.bytes().all(|b| b.is_ascii_digit()))
                    || self.words.iter().any(|word| word == part)
            })
    }

    pub(super) fn observe(
        &mut self,
        event: &Result<StreamEvent, LlmError>,
        clock: Instant,
        rows: &Mutex<Vec<Value>>,
        index: usize,
    ) {
        match event {
            Ok(StreamEvent::Usage(_)) => return,
            Ok(StreamEvent::Done { .. }) | Err(_) => {}
            Ok(delta) => {
                self.delta_seen = true;
                self.tools.push(delta);
                return;
            }
        }
        let row = &mut rows.lock().unwrap()[index];
        row["delta_seen"] = json!(self.delta_seen);
        if let Err(error) = event {
            failure(row, "stream", clock, error);
            return;
        }
        row["elapsed_ms"] = json!(clock.elapsed().as_millis());
        if let Ok(calls) = std::mem::take(&mut self.tools).finish() {
            for call in calls.into_iter().filter(|call| call.name == "remember") {
                let id = &call.id;
                let valid = id.starts_with("call_")
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
                row["remember_calls"].as_array_mut().unwrap().push(json!({
                    "call_id":valid.then_some(id),
                    "arguments":self.safe(&call.arguments).then_some(call.arguments)
                }));
            }
        }
    }
}

#[test]
fn error_metadata_does_not_copy_provider_details() {
    let mut row = json!({});
    let problem = LlmError::from_http(500, None, b"discarded");
    failure(&mut row, "open", Instant::now(), &problem);
    assert_eq!(row["http_status"], 500);
    assert_eq!(row["error_kind"], "http");
    assert!(!row.to_string().contains("discarded"));
    let mut parser = studypal_harness::llm::ChunkParser::default();
    for (payload, kind) in [
        ("discarded", "sse_json"),
        (r#"{"error":"discarded"}"#, "sse_error"),
    ] {
        failure(
            &mut row,
            "stream",
            Instant::now(),
            &parser.data(payload).unwrap_err(),
        );
        assert_eq!(row["error_kind"], kind);
        assert_eq!(row["error_stage"], "stream");
        assert!(row["http_status"].is_null());
        assert!(!row.to_string().contains("discarded"));
    }
}

#[test]
fn synthetic_probe_joins_unmatched_quotes_without_logging_other_tools() {
    use studypal_harness::llm::FinishReason;
    let mut probe = Probe::new(&[Message::User(Content::Text("目标九十六分".into()))]);
    let rows = Mutex::new(vec![json!({"remember_calls":[]})]);
    let clock = Instant::now();
    for (index, name, part) in [
        (0, Some("remember"), "{\"text\":\"目标"),
        (0, None, "96分\"}"),
        (1, Some("other"), "discarded"),
    ] {
        let event = StreamEvent::ToolCallDelta {
            index,
            id: name.map(|_| format!("call_{index}")),
            name: name.map(str::to_owned),
            args_fragment: part.into(),
        };
        probe.observe(&Ok(event), clock, &rows, 0);
    }
    probe.observe(
        &Ok(StreamEvent::Done {
            finish: FinishReason::ToolCalls,
        }),
        clock,
        &rows,
        0,
    );
    let row = &rows.lock().unwrap()[0];
    assert_eq!(
        row["remember_calls"],
        json!([{"call_id":"call_0","arguments":r#"{"text":"目标96分"}"#}])
    );
    assert_eq!(row["delta_seen"], true);
    assert!(!probe.safe(r#"{"text":"discarded/secret"}"#));
}
