//! A scripted model source for deterministic tests (harness.md §12).
//!
//! Each `chat()` call plays the next [`Script`] in the queue: text pieces, tool calls
//! (arguments in fragments), usage, the finish reason, errors, and delays between them.
//! Every request is recorded, with the time `chat()` was called, so tests can check what
//! was sent and how long it took to send it.

use crate::llm::error::{ErrorCode, LlmError};
use crate::llm::provider::{EventStream, Provider};
use crate::llm::types::{Catalog, ChatRequest, FinishReason, StreamEvent, Usage};
use async_trait::async_trait;
use futures_util::stream;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// One step of a scripted reply.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Sends this stream event.
    Event(StreamEvent),
    /// Ends the stream with this error.
    Error(LlmError),
    /// Waits before the next step. Cancelling ends the wait.
    Delay(Duration),
}

/// What one `chat()` call does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    /// If set, `chat()` itself fails with it (the request was refused before streaming).
    pub refuse: Option<LlmError>,
    pub steps: Vec<Step>,
}

impl Script {
    pub fn new() -> Script {
        Script::default()
    }

    /// `chat()` fails at once with `code`.
    pub fn refuse(code: ErrorCode, message: &str) -> Script {
        Script {
            refuse: Some(LlmError::new(code, message)),
            steps: Vec::new(),
        }
    }

    /// A plain answer: the text in one piece, then `Stop`.
    pub fn answer(text: &str) -> Script {
        Script::new().text(text).done(FinishReason::Stop)
    }

    /// One tool call whose arguments arrive in one piece, then `ToolCalls`.
    pub fn call(id: &str, name: &str, arguments: &str) -> Script {
        Script::new()
            .tool_call(0, id, name, &[arguments])
            .done(FinishReason::ToolCalls)
    }

    pub fn reasoning(mut self, text: &str) -> Self {
        self.steps
            .push(Step::Event(StreamEvent::Reasoning(text.into())));
        self
    }

    pub fn text(mut self, piece: &str) -> Script {
        self.steps
            .push(Step::Event(StreamEvent::Text(piece.to_owned())));
        self
    }

    /// Several text pieces, each after `gap`.
    pub fn text_pieces(mut self, pieces: &[&str], gap: Duration) -> Script {
        for piece in pieces {
            if !gap.is_zero() {
                self.steps.push(Step::Delay(gap));
            }
            self = self.text(piece);
        }
        self
    }

    /// A tool call at `index`: the id and name come with the first fragment, as services
    /// send them; the arguments arrive in the given fragments.
    pub fn tool_call(mut self, index: u32, id: &str, name: &str, fragments: &[&str]) -> Script {
        let fragments: &[&str] = if fragments.is_empty() {
            &[""]
        } else {
            fragments
        };
        for (i, fragment) in fragments.iter().enumerate() {
            self.steps.push(Step::Event(StreamEvent::ToolCallDelta {
                index,
                id: (i == 0).then(|| id.to_owned()),
                name: (i == 0).then(|| name.to_owned()),
                args_fragment: (*fragment).to_owned(),
            }));
        }
        self
    }

    pub fn usage(mut self, input: u32, cached: u32, output: u32) -> Script {
        self.steps.push(Step::Event(StreamEvent::Usage(Usage {
            input_tokens: input,
            reasoning: 0,
            cache_miss: None,
            cached_tokens: cached,
            output_tokens: output,
        })));
        self
    }

    pub fn delay(mut self, wait: Duration) -> Script {
        self.steps.push(Step::Delay(wait));
        self
    }

    pub fn done(mut self, finish: FinishReason) -> Script {
        self.steps.push(Step::Event(StreamEvent::Done { finish }));
        self
    }

    /// Ends the stream with an error (after whatever came before).
    pub fn error(mut self, code: ErrorCode, message: &str) -> Script {
        self.steps.push(Step::Error(LlmError::new(code, message)));
        self
    }
}

/// A request as the fake received it.
#[derive(Clone, Debug)]
pub struct Received {
    pub request: ChatRequest,
    /// When `chat()` was called.
    pub at: Instant,
}

#[derive(Default)]
struct State {
    scripts: VecDeque<Script>,
    received: Vec<Received>,
}

/// The fake model source. Cheap to clone; clones share the queue and the record.
#[derive(Clone, Default)]
pub struct FakeProvider {
    state: Arc<Mutex<State>>,
    catalog: Catalog,
}

impl FakeProvider {
    pub fn new() -> FakeProvider {
        FakeProvider::default()
    }

    /// A fake that plays these scripts, one per `chat()` call, in order.
    pub fn with(scripts: impl IntoIterator<Item = Script>) -> FakeProvider {
        let fake = FakeProvider::new();
        for script in scripts {
            fake.push(script);
        }
        fake
    }

    /// The catalog `catalog()` returns.
    pub fn with_catalog(mut self, catalog: Catalog) -> FakeProvider {
        self.catalog = catalog;
        self
    }

    /// Queues the reply to a later `chat()` call.
    pub fn push(&self, script: Script) {
        self.lock().scripts.push_back(script);
    }

    /// Every request so far, oldest first.
    pub fn requests(&self) -> Vec<ChatRequest> {
        self.lock()
            .received
            .iter()
            .map(|r| r.request.clone())
            .collect()
    }

    /// Every request so far with the time it arrived.
    pub fn received(&self) -> Vec<Received> {
        self.lock().received.clone()
    }

    pub fn calls(&self) -> usize {
        self.lock().received.len()
    }

    /// Scripts not played yet.
    pub fn remaining(&self) -> usize {
        self.lock().scripts.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[async_trait]
impl Provider for FakeProvider {
    fn id(&self) -> &str {
        "fake"
    }

    async fn catalog(&self) -> Result<Catalog, LlmError> {
        Ok(self.catalog.clone())
    }

    async fn chat(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, LlmError> {
        let at = Instant::now();
        let script = {
            let mut state = self.lock();
            state.received.push(Received { request, at });
            state.scripts.pop_front()
        };
        let Some(script) = script else {
            return Err(LlmError::new(
                ErrorCode::Internal,
                "FakeProvider: no script left for this call",
            ));
        };
        if let Some(error) = script.refuse {
            return Err(error);
        }
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        let steps: VecDeque<Step> = script.steps.into();
        let stream = stream::unfold(Some((steps, cancel)), |state| async move {
            let (mut steps, cancel) = state?;
            loop {
                if cancel.is_cancelled() {
                    return Some((Err(LlmError::cancelled()), None));
                }
                match steps.pop_front()? {
                    Step::Delay(wait) => {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => {
                                return Some((Err(LlmError::cancelled()), None));
                            }
                            _ = tokio::time::sleep(wait) => {}
                        }
                    }
                    Step::Error(error) => return Some((Err(error), None)),
                    Step::Event(event) => {
                        let last = matches!(event, StreamEvent::Done { .. });
                        let next = (!last).then_some((steps, cancel));
                        return Some((Ok(event), next));
                    }
                }
            }
        });
        Ok(Box::pin(stream))
    }
}
