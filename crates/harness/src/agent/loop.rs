//! Drive one tutor turn. The caller supplies the first request and the registered
//! specs allowed by the capability. Tool execution also requires a schema in the
//! actual request, so a model cannot invoke a tool hidden by provider selection.

use super::events::{Turn, TurnEvent, TurnStatus};
use crate::channels::output::{Line, ReplyEnd, ReplyProcessor};
use crate::llm::{
    new_request_id, ChatRequest, Content, ErrorCode, FinishReason, Language, LlmError, Message,
    Provider, StreamEvent, ToolCall, ToolCallAssembler, ToolChoice, Usage,
};
use crate::registry::executor::Executor;
use crate::registry::tool::{
    Permission, ResultStore, ToolContext, ToolError, ToolResult, ToolSpec,
};
use futures_util::{future::join_all, FutureExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::{sleep_until, Instant};
use tokio_util::sync::CancellationToken;

const WRAP_UP: &str = "请根据已有信息作答，不要再调用工具";

/// Each model response has its own parser.
pub type ReplyFactory<'a> = dyn FnMut() -> Box<dyn ReplyProcessor<Item = Line>> + Send + 'a;

/// Hands a finished sentence to the voice. It takes the sentence's place in the speech
/// queue at once, so a reading queued later (`read_aloud`) follows every sentence
/// already written, even one still waiting to be spoken.
pub type SpeakLine<'a> = dyn Fn(Line) + Send + Sync + 'a;

fn emit_lines(state: &RunningTurn<'_>, lines: &mut Vec<Line>) {
    for line in lines.drain(..) {
        if let Some(speak) = state.speech {
            // The speech consumer displays each caption when it reaches that line.
            speak(line);
        } else {
            let Line { display, speech } = line;
            state
                .turn
                .lock()
                .unwrap()
                .emit(TurnEvent::Sentence { display, speech });
        }
    }
}

/// Newly produced model messages, including partial text on interruption. The caller
/// owns the input/history already. Implementations can queue messages for persistence.
pub trait History: Send {
    fn record(&mut self, message: &Message);
}

/// Assemble a follow-up from the previous request and this round's messages.
pub type NextRequest = fn(&mut ChatRequest, Vec<Message>);

pub fn append_messages(request: &mut ChatRequest, messages: Vec<Message>) {
    request.messages.extend(messages);
}

#[derive(Clone, Copy)]
pub struct Budget {
    pub tool_rounds: usize,
    pub tool_time: Duration,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            tool_rounds: 2,
            tool_time: Duration::from_secs(20),
        }
    }
}

pub struct AgentLoop<'a> {
    pub accounting: Option<super::context::Accounting<'a>>,
    pub provider: &'a dyn Provider,
    pub executor: &'a Executor,
    /// From the tools registered in the executor.
    pub allowed: &'a [&'a ToolSpec],
    /// From the selected provider preset.
    pub tool_choices: &'a [ToolChoice],
    pub results: Arc<dyn ResultStore>,
    pub reply: &'a mut ReplyFactory<'a>,
    pub history: &'a mut dyn History,
    pub next_request: NextRequest,
    pub budget: Budget,
}

struct RunningTurn<'a> {
    speech: Option<&'a SpeakLine<'a>>,
    turn: Arc<Mutex<Turn>>,
    cancel: CancellationToken,
    usage: Usage,
    deadline: Instant,
}

impl RunningTurn<'_> {
    fn tool_context(&self, results: Arc<dyn ResultStore>) -> ToolContext {
        let turn = self.turn.lock().unwrap();
        let events = self.turn.clone();
        ToolContext::new(
            turn.conversation_id(),
            turn.id(),
            Arc::new(move |event| {
                events.lock().unwrap().emit(event);
            }),
            self.cancel.child_token(),
            results,
        )
    }
}

#[derive(Default)]
struct Response {
    reasoning: String,
    thinking: Option<Instant>,
    tokens: Option<u32>,
    text: String,
    calls: ToolCallAssembler,
    expired: bool,
}

// Only the local reply processor supplies messages suitable for the student.
enum TurnFailure {
    Model(ErrorCode),
    Reply(LlmError),
}

impl From<LlmError> for TurnFailure {
    fn from(error: LlmError) -> Self {
        Self::Model(error.code)
    }
}

impl TurnFailure {
    fn reply(code: ErrorCode, error: anyhow::Error) -> Self {
        Self::Reply(LlmError::new(code, error.to_string()))
    }

    fn into_user_error(self) -> LlmError {
        match self {
            Self::Model(code) => LlmError::new(code, code.user_message(Language::Chinese)),
            Self::Reply(error) => error,
        }
    }
}

impl AgentLoop<'_> {
    pub async fn run(
        &mut self,
        request: ChatRequest,
        turn: Turn,
        cancel: CancellationToken,
    ) -> TurnStatus {
        let turn = Arc::new(Mutex::new(turn));
        let mut usage = Usage::default();
        let result = self
            .generate(request, turn.clone(), &cancel, None, &mut usage)
            .await;
        let mut turn = turn.lock().unwrap();
        finish_turn(&mut turn, &cancel, usage, result)
    }

    pub(crate) async fn generate(
        &mut self,
        mut request: ChatRequest,
        turn: Arc<Mutex<Turn>>,
        cancel: &CancellationToken,
        speech: Option<&SpeakLine<'_>>,
        usage: &mut Usage,
    ) -> Result<(), LlmError> {
        request
            .tools
            .retain(|schema| self.allowed.iter().any(|spec| spec.name == schema.name));
        let mut state = RunningTurn {
            turn,
            speech,
            cancel: cancel.clone(),
            usage: *usage,
            deadline: Instant::now() + self.budget.tool_time.min(Duration::from_secs(120)),
        };
        let result = self
            .rounds(&mut state, request)
            .await
            .map_err(TurnFailure::into_user_error);
        *usage = state.usage;
        result
    }

    async fn rounds(
        &mut self,
        state: &mut RunningTurn<'_>,
        mut request: ChatRequest,
    ) -> Result<(), TurnFailure> {
        let mut rounds_left = self.budget.tool_rounds.min(20);
        let mut forced = false;
        let mut retried = false;
        loop {
            if !forced
                && !request.tools.is_empty()
                && (rounds_left == 0 || Instant::now() >= state.deadline)
            {
                request
                    .messages
                    .push(Message::User(Content::Text(WRAP_UP.into())));
                if self.tool_choices.contains(&ToolChoice::None) {
                    request.tool_choice = ToolChoice::None;
                } else {
                    request.tools.clear();
                }
                forced = true;
            }
            if let Some(meter) = self.accounting.as_mut() {
                meter.prepare(&mut request)?;
                let mut turn = state.turn.lock().unwrap();
                let data = meter.ledger.snapshot(turn.conversation_id());
                turn.emit(TurnEvent::Context { data });
            }
            let can_call =
                !forced && !request.tools.is_empty() && request.tool_choice != ToolChoice::None;
            let previous =
                (can_call || (!retried && self.accounting.is_some())).then(|| request.clone());
            let mut response = Response::default();
            let result = self.stream(state, request, &mut response, can_call).await;
            if !retried
                && matches!(result, Err(TurnFailure::Model(ErrorCode::ContextTooLong)))
                && response.text.is_empty()
                && response.reasoning.is_empty()
            {
                if let (Some(meter), Some(mut retry)) =
                    (self.accounting.as_mut(), previous.as_ref().cloned())
                {
                    // Keep this step's tool groups intact. Do not re-execute any calls.
                    let from = meter.ledger.turns.first().copied().unwrap_or_default();
                    let before = meter.ledger.turns.clone();
                    meter.ledger.available = (meter.ledger.total() / 2) as u32;
                    meter.prepare(&mut retry)?;
                    meter.reports.pop();
                    if let Some(&to_seq) =
                        before.get(before.len().saturating_sub(meter.ledger.turns.len() + 1))
                    {
                        state.turn.lock().unwrap().emit(TurnEvent::Compacted {
                            from_seq: from,
                            to_seq,
                        });
                    }
                    retried = true;
                    retry.request_id = new_request_id();
                    request = retry;
                    continue;
                }
            }
            let text = (!response.text.is_empty()).then_some(response.text);
            // An interrupted tool argument is not an executable call.
            let calls = if result.is_ok() && !response.expired {
                response.calls.finish()?
            } else {
                Vec::new()
            };
            let assistant = Message::Assistant {
                reasoning_content: response.reasoning,
                content: text,
                tool_calls: calls.clone(),
            };
            if !matches!(&assistant, Message::Assistant { content: None, tool_calls, .. } if tool_calls.is_empty())
            {
                self.history.record(&assistant);
            }
            result?;
            if calls.is_empty() && !response.expired {
                return Ok(());
            }
            let Some(mut next) = previous else {
                return Err(TurnFailure::Model(ErrorCode::Internal));
            };
            let mut messages = Vec::new();
            if !calls.is_empty() {
                messages.push(assistant);
                let ctx = state.tool_context(self.results.clone());
                let results = self.tools(&ctx, &calls, &next, state.deadline).await;
                for message in results {
                    self.history.record(&message);
                    messages.push(message);
                }
            } else if let Message::Assistant {
                content: Some(_), ..
            } = &assistant
            {
                messages.push(assistant);
            }
            if state.cancel.is_cancelled() {
                return Err(TurnFailure::Model(ErrorCode::Cancelled));
            }
            (self.next_request)(&mut next, messages);
            next.request_id = new_request_id();
            request = next;
            rounds_left -= 1;
        }
    }

    async fn stream(
        &mut self,
        state: &mut RunningTurn<'_>,
        request: ChatRequest,
        response: &mut Response,
        can_call: bool,
    ) -> Result<(), TurnFailure> {
        let requested_at = crate::store::now_ms();
        let thinking = request.reasoning.enabled();
        let cancel = state.cancel.child_token();
        let mut stream = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TurnFailure::Model(ErrorCode::Cancelled)),
            result = self.provider.chat(request, cancel.clone()) => result?,
        };
        let mut reply = (self.reply)();
        let mut lines = Vec::new();
        let outcome = async {
        loop {
            // Until a tool delta arrives this may be the final, arbitrarily long answer.
            let event = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TurnFailure::Model(ErrorCode::Cancelled)),
                _ = sleep_until(state.deadline), if can_call && !response.calls.is_empty() => {
                    response.expired = true;
                    cancel.cancel();
                    return Ok(ReplyEnd::default());
                }
                next = stream.next() => match next {
                    Some(Ok(event)) => event,
                    // Providers can report a broken connection or simply end without Done.
                    None | Some(Err(LlmError { code: ErrorCode::Network, .. })) => return Ok(ReplyEnd::default()),
                    Some(Err(error)) => return Err(error.into()),
                },
            };
            if matches!(event,StreamEvent::Text(_)|StreamEvent::ToolCallDelta{..}) {
                response.finish_thinking(state);
            }
            match event {
                StreamEvent::Reasoning(delta)=>{
                    if thinking {
                        response.thinking.get_or_insert_with(Instant::now);
                        response.reasoning.push_str(&delta);
                        state.turn.lock().unwrap().emit(TurnEvent::Reasoning{delta});
                    }
                }
                StreamEvent::Text(delta) => {
                    response.text.push_str(&delta);
                    state.turn.lock().unwrap().emit(TurnEvent::Text {
                        delta: delta.clone(),
                    });
                    let parsed = reply.push(&delta, &mut lines);
                    emit_lines(state, &mut lines);
                    parsed.map_err(|error| TurnFailure::reply(ErrorCode::Internal, error))?;
                }
                StreamEvent::Usage(usage) => {
                    if self.accounting.is_some(){
                        state.turn.lock().unwrap().emit(TurnEvent::RequestUsage{usage,requested_at});
                    }
                    response.tokens=Some(usage.reasoning);
                    state.usage.reasoning=state.usage.reasoning.saturating_add(usage.reasoning);
                    state.usage.input_tokens =
                        state.usage.input_tokens.saturating_add(usage.input_tokens);
                    state.usage.cached_tokens = state
                        .usage
                        .cached_tokens
                        .saturating_add(usage.cached_tokens);
                    state.usage.output_tokens = state
                        .usage
                        .output_tokens
                        .saturating_add(usage.output_tokens);
                }
                StreamEvent::ToolCallDelta { .. } => {
                    response.calls.push(&event);
                }
                StreamEvent::Done {
                    finish: FinishReason::ContentFilter,
                } => {
                    return Err(TurnFailure::Model(ErrorCode::ContentBlocked));
                }
                StreamEvent::Done {
                    finish: FinishReason::Length,
                } if !response.calls.is_empty() => {
                    return Err(TurnFailure::Model(ErrorCode::Internal));
                }
                StreamEvent::Done { finish } => return Ok(ReplyEnd {
                    complete: true, cut: finish == FinishReason::Length,
                }),
            }
        }
        }.await;
        response.finish_thinking(state);
        let final_answer = response.calls.is_empty() && !response.expired;
        let end = outcome.as_ref().copied().unwrap_or_default();
        // A tool-only stream contains no sentence document to validate.
        let finished = reply.finish(
            ReplyEnd {
                complete: end.complete && final_answer,
                cut: end.cut,
            },
            &mut lines,
        );
        emit_lines(state, &mut lines);
        let end = outcome?;
        let disconnected = !end.complete && !response.expired;
        if final_answer {
            let code = if disconnected {
                ErrorCode::Network
            } else {
                ErrorCode::Internal
            };
            finished.map_err(|error| TurnFailure::reply(code, error))?;
        }
        if disconnected {
            return Err(TurnFailure::Model(ErrorCode::Network));
        }
        Ok(())
    }

    async fn tools(
        &mut self,
        ctx: &ToolContext,
        calls: &[ToolCall],
        request: &ChatRequest,
        deadline: Instant,
    ) -> Vec<Message> {
        let executor = self.executor;
        let read = |call: &ToolCall| {
            self.allowed
                .iter()
                .any(|s| s.name == call.name && s.permission == Permission::Read)
        };
        let mut pictures = Vec::new();
        let mut rest = calls;
        let mut messages = Vec::with_capacity(calls.len());
        while !rest.is_empty() {
            // A write/external call is a barrier between groups of concurrent reads.
            let count = rest.iter().take_while(|c| read(c)).count().max(1);
            let (group, remaining) = rest.split_at(count);
            let group = group.iter().map(|call| async move {
                let result = if !request.tools.iter().any(|s| s.name == call.name) {
                    ToolResult::error(ToolError::Denied("本轮未开放此工具".into()))
                } else if ctx.cancel.is_cancelled() {
                    ToolResult::error(ToolError::Cancelled("本轮已取消".into()))
                } else if Instant::now() >= deadline {
                    tool_timeout()
                } else {
                    let mut child = ctx.clone();
                    child.cancel = ctx.cancel.child_token();
                    let running = executor.run(&child, call);
                    tokio::pin!(running);
                    let stopped = tokio::select! {
                        biased;
                        result = &mut running => Ok(result),
                        _ = child.cancel.cancelled() => Err(ToolResult::error(ToolError::Cancelled("本轮已取消".into()))),
                        _ = sleep_until(deadline) => Err(tool_timeout()),
                    };
                    stopped.unwrap_or_else(|reason| {
                        child.cancel.cancel();
                        // Give Executor a poll to close the call. A pending result-store
                        // write must not hold the turn open past its budget.
                        if running.now_or_never().is_none() {
                            child.emit(TurnEvent::ToolFinished {
                                call_id: call.id.clone(), ok: false,
                                summary: reason.content.clone(), card: None,
                            });
                        }
                        reason
                    })
                };
                (call.id.clone(),result)
            });
            for (call_id, result) in join_all(group).await {
                if !result.images.is_empty() {
                    pictures.push(crate::llm::Part::Text(result.content.clone()));
                    pictures.extend(result.images.into_iter().map(crate::llm::Part::Image));
                }
                messages.push(Message::Tool {
                    call_id,
                    content: result.content,
                });
            }
            rest = remaining;
        }
        if !pictures.is_empty() {
            messages.push(Message::User(Content::Parts(pictures)));
        }
        messages
    }
}

fn tool_timeout() -> ToolResult {
    ToolResult::error(ToolError::Timeout("工具轮时间已用完".into()))
}

pub(crate) fn finish_turn(
    turn: &mut Turn,
    cancel: &CancellationToken,
    usage: Usage,
    result: Result<(), LlmError>,
) -> TurnStatus {
    turn.emit(TurnEvent::Usage {
        input: usage.input_tokens,
        cached: usage.cached_tokens,
        output: usage.output_tokens,
    });
    if cancel.is_cancelled() || matches!(&result, Err(error) if error.code == ErrorCode::Cancelled)
    {
        turn.cancel();
        TurnStatus::Cancelled
    } else if let Err(error) = result {
        turn.fail(error.code, error.message);
        TurnStatus::Failed
    } else {
        turn.finish(TurnStatus::Completed);
        TurnStatus::Completed
    }
}

impl Response {
    fn finish_thinking(&mut self, state: &RunningTurn<'_>) {
        if let Some(start) = self.thinking.take() {
            state.turn.lock().unwrap().emit(TurnEvent::ReasoningDone {
                ms: start.elapsed().as_millis() as u64,
                tokens: self.tokens,
            });
        }
    }
}
