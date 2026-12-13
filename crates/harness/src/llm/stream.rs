//! Turning a streamed `chat/completions` response into [`StreamEvent`]s.
//!
//! Three layers, each usable on its own:
//! - [`SseDecoder`] splits raw bytes into server-sent-event payloads;
//! - [`ChunkParser`] turns each payload into events and checks the stream ended properly;
//! - [`events`] runs both over an async byte stream.
//!
//! [`ToolCallAssembler`] joins tool-call pieces into complete calls.

use super::error::{ErrorCode, LlmError};
use super::types::{FinishReason, StreamEvent, ToolCall, Usage};
use futures_util::stream::{self, BoxStream, Stream, StreamExt};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Display;

/// Splits a byte stream into the `data` payloads of server-sent events. Bytes may
/// arrive split anywhere, even inside a character. Comments, `event:`, `id:` and
/// `retry:` lines are ignored; several `data:` lines of one event are joined with
/// newlines, as the SSE format specifies.
#[derive(Debug, Default)]
pub struct SseDecoder {
    line: Vec<u8>,
    data: Option<String>,
}

impl SseDecoder {
    /// Feed more bytes; returns the payloads of the events they completed.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        for &byte in bytes {
            if byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                let line = line.strip_suffix(b"\r").unwrap_or(&line);
                self.line_done(line, &mut out);
            } else {
                self.line.push(byte);
            }
        }
        out
    }

    /// The stream ended: an event still being written counts if it has data.
    pub fn finish(&mut self) -> Option<String> {
        let mut out = Vec::new();
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            let line = line.strip_suffix(b"\r").unwrap_or(&line);
            self.line_done(line, &mut out);
        }
        out.extend(self.data.take());
        out.pop()
    }

    fn line_done(&mut self, line: &[u8], out: &mut Vec<String>) {
        if line.is_empty() {
            out.extend(self.data.take());
            return;
        }
        let line = String::from_utf8_lossy(line);
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        if field == "data" {
            match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            }
        }
    }
}

/// Turns event payloads into [`StreamEvent`]s.
#[derive(Debug, Default)]
pub struct ChunkParser {
    finish: Option<FinishReason>,
    done: bool,
}

impl ChunkParser {
    /// One payload. `[DONE]` produces [`StreamEvent::Done`].
    pub fn data(&mut self, payload: &str) -> Result<Vec<StreamEvent>, LlmError> {
        if self.done {
            return Ok(Vec::new());
        }
        let payload = payload.trim();
        if payload.is_empty() {
            return Ok(Vec::new());
        }
        if payload == "[DONE]" {
            self.done = true;
            let finish = self.finish.take().unwrap_or(FinishReason::Stop);
            return Ok(vec![StreamEvent::Done { finish }]);
        }
        let chunk: Value = serde_json::from_str(payload).map_err(|e| {
            LlmError::new(
                ErrorCode::Internal,
                format!("unreadable stream data ({e}): {}", clip(payload)),
            )
        })?;
        if let Some(error) = chunk.get("error").filter(|e| !e.is_null()) {
            return Err(LlmError::from_stream_error(error));
        }
        let mut events = Vec::new();
        let choice = &chunk["choices"][0];
        let delta = &choice["delta"];
        if let Some(text) = non_empty(&delta["reasoning_content"]) {
            events.push(StreamEvent::Reasoning(text));
        }
        if let Some(text) = delta["content"].as_str().filter(|t| !t.is_empty()) {
            events.push(StreamEvent::Text(text.to_owned()));
        }
        if let Some(calls) = delta["tool_calls"].as_array() {
            for (position, call) in calls.iter().enumerate() {
                let index = call["index"]
                    .as_u64()
                    .and_then(|i| u32::try_from(i).ok())
                    .unwrap_or(position as u32);
                let function = &call["function"];
                let id = non_empty(&call["id"]);
                let name = non_empty(&function["name"]);
                let args = function["arguments"].as_str().unwrap_or("");
                // An index alone must not start a tool call or its time budget.
                if id.is_none() && name.is_none() && args.is_empty() {
                    continue;
                }
                events.push(StreamEvent::ToolCallDelta {
                    index,
                    id,
                    name,
                    args_fragment: args.to_owned(),
                });
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish = Some(FinishReason::parse(reason));
        }
        if let Some(usage) = parse_usage(&chunk["usage"]) {
            events.push(StreamEvent::Usage(usage));
        }
        Ok(events)
    }

    /// The connection closed. Without `[DONE]`, a stream that reported why it finished
    /// still counts as complete; one that did not was cut off.
    pub fn end(&mut self) -> Result<Option<StreamEvent>, LlmError> {
        if self.done {
            return Ok(None);
        }
        self.done = true;
        match self.finish.take() {
            Some(finish) => Ok(Some(StreamEvent::Done { finish })),
            None => Err(LlmError::network(
                "the stream ended before the answer finished",
            )),
        }
    }
}

fn non_empty(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn clip(text: &str) -> String {
    text.chars().take(200).collect()
}

/// Usage in the OpenAI shape, with cached tokens from either
/// `prompt_tokens_details.cached_tokens` or DeepSeek's `prompt_cache_hit_tokens`.
fn parse_usage(usage: &Value) -> Option<Usage> {
    if !usage.is_object() {
        return None;
    }
    let count = |v: &Value| v.as_u64().map(|n| n.min(u32::MAX as u64) as u32);
    Some(Usage {
        input_tokens: count(&usage["prompt_tokens"]).unwrap_or(0),
        cached_tokens: count(&usage["prompt_tokens_details"]["cached_tokens"])
            .or_else(|| count(&usage["prompt_cache_hit_tokens"]))
            .unwrap_or(0),
        reasoning: count(&usage["completion_tokens_details"]["reasoning_tokens"])
            .unwrap_or_default(),
        cache_miss: count(&usage["prompt_cache_miss_tokens"]),
        output_tokens: count(&usage["completion_tokens"]).unwrap_or(0),
    })
}

/// The events of a streamed response body. Ends after [`StreamEvent::Done`] or the
/// first error; a broken connection becomes a `Network` error.
pub fn events<S, B, E>(body: S) -> BoxStream<'static, Result<StreamEvent, LlmError>>
where
    S: Stream<Item = Result<B, E>> + Send + 'static,
    B: AsRef<[u8]>,
    E: Display,
{
    struct State<S> {
        body: S,
        decoder: SseDecoder,
        parser: ChunkParser,
        ready: VecDeque<Result<StreamEvent, LlmError>>,
        over: bool,
    }
    let state = State {
        body: Box::pin(body),
        decoder: SseDecoder::default(),
        parser: ChunkParser::default(),
        ready: VecDeque::new(),
        over: false,
    };
    stream::unfold(state, |mut state| async move {
        loop {
            if let Some(item) = state.ready.pop_front() {
                if item.is_err() || matches!(item, Ok(StreamEvent::Done { .. })) {
                    state.ready.clear();
                    state.over = true;
                }
                return Some((item, state));
            }
            if state.over {
                return None;
            }
            let payloads = match state.body.next().await {
                Some(Ok(bytes)) => state.decoder.push(bytes.as_ref()),
                Some(Err(e)) => {
                    state
                        .ready
                        .push_back(Err(LlmError::network(format!("connection broke: {e}"))));
                    continue;
                }
                None => {
                    if let Some(payload) = state.decoder.finish() {
                        queue(&mut state.parser, &payload, &mut state.ready);
                    }
                    match state.parser.end() {
                        Ok(Some(done)) => state.ready.push_back(Ok(done)),
                        Ok(None) => {}
                        Err(e) => state.ready.push_back(Err(e)),
                    }
                    state.over = state.ready.is_empty();
                    continue;
                }
            };
            for payload in payloads {
                queue(&mut state.parser, &payload, &mut state.ready);
            }
        }
    })
    .boxed()
}

fn queue(
    parser: &mut ChunkParser,
    payload: &str,
    ready: &mut VecDeque<Result<StreamEvent, LlmError>>,
) {
    match parser.data(payload) {
        Ok(events) => ready.extend(events.into_iter().map(Ok)),
        Err(e) => ready.push_back(Err(e)),
    }
}

/// Joins [`StreamEvent::ToolCallDelta`]s into complete calls, in index order.
#[derive(Debug, Default)]
pub struct ToolCallAssembler {
    calls: BTreeMap<u32, PartialCall>,
}

#[derive(Debug, Default)]
struct PartialCall {
    id: Option<String>,
    name: Option<String>,
    arguments: String,
}

impl ToolCallAssembler {
    /// Take one event; returns whether it was a tool-call piece.
    pub fn push(&mut self, event: &StreamEvent) -> bool {
        let StreamEvent::ToolCallDelta {
            index,
            id,
            name,
            args_fragment,
        } = event
        else {
            return false;
        };
        let call = self.calls.entry(*index).or_default();
        if call.id.is_none() {
            call.id.clone_from(id);
        }
        if let Some(name) = name {
            // Some services repeat the name in every piece; others send it in parts.
            match &mut call.name {
                Some(existing) if existing != name => existing.push_str(name),
                Some(_) => {}
                None => call.name = Some(name.clone()),
            }
        }
        call.arguments.push_str(args_fragment);
        true
    }

    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    /// The complete calls. A call without an id gets `call_<index>`; one without a name
    /// is an error. Arguments are passed on as written (empty becomes `{}`).
    pub fn finish(self) -> Result<Vec<ToolCall>, LlmError> {
        self.calls
            .into_iter()
            .map(|(index, call)| {
                let name = call.name.ok_or_else(|| {
                    LlmError::new(
                        ErrorCode::Internal,
                        format!("tool call {index} has no name"),
                    )
                })?;
                let arguments = if call.arguments.trim().is_empty() {
                    "{}".to_owned()
                } else {
                    call.arguments
                };
                Ok(ToolCall {
                    id: call.id.unwrap_or_else(|| format!("call_{index}")),
                    name,
                    arguments,
                })
            })
            .collect()
    }
}
