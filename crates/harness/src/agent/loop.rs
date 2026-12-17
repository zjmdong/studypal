//! Drive one tutor turn. The caller supplies the first request and the registered
//! specs allowed by the capability. Tool execution also requires a schema in the
//! actual request, so a model cannot invoke a tool hidden by provider selection.

use super::events::{Turn, TurnEvent, TurnStatus};
use crate::channels::output::{Line, ReplyEnd, ReplyProcessor};
use crate::llm::{
    new_request_id, ChatRequest, Content, ErrorCode, FinishReason, Language, LlmError, Message,
    Provider, ResponseFormat, StreamEvent, ToolCall, ToolCallAssembler, ToolChoice, Usage,
};
use crate::registry::executor::ScopedExecutor;
use crate::registry::tool::{Permission, ResultStore, ToolContext, ToolError, ToolSpec};
use futures_util::{future::join_all, StreamExt};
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

fn emit_lines(state: &mut RunningTurn<'_>, lines: &mut Vec<Line>) {
    for line in lines.drain(..) {
        // The first line commits the answer even with speech enabled.
        state.progress.can_retry_answer = false;
        if let Some(speak) = state.speech {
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
    pub executor: &'a ScopedExecutor<'a>,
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

/// Shared across all tool rounds and pipeline steps of one student turn.
pub(crate) struct TurnProgress {
    pub usage: Usage,
    pub can_retry_answer: bool,
}

struct RunningTurn<'a> {
    speech: Option<&'a SpeakLine<'a>>,
    turn: Arc<Mutex<Turn>>,
    cancel: CancellationToken,
    progress: &'a mut TurnProgress,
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
    // A provider failure before it supplied an answer. Keep this distinct
    // from local contract errors (missing required tool, truncated call).
    Transient(ErrorCode),
    // It answered instead of making the required call. Nothing was shown.
    Uncalled,
    Reply(LlmError),
}

// Only an argument correction for the sole required tool can preserve
// eligibility to finish with its local receipt. Denials, other tools and
// any actual write all consume that opportunity.
enum ToolAnswer {
    CorrectArguments,
    Complete,
    Continue,
}

impl From<LlmError> for TurnFailure {
    fn from(error: LlmError) -> Self {
        match error.code {
            // BYOK already handles network, rate-limit and upstream retries.
            // Do not repeat a client-side rejection mapped to Internal.
            ErrorCode::Internal if !error.message.starts_with("HTTP 4") => {
                Self::Transient(error.code)
            }
            ErrorCode::Timeout => Self::Transient(error.code),
            _ => Self::Model(error.code),
        }
    }
}

impl TurnFailure {
    fn reply(code: ErrorCode, error: anyhow::Error) -> Self {
        Self::Reply(LlmError::new(code, error.to_string()))
    }

    fn into_user_error(self) -> LlmError {
        match self {
            Self::Uncalled => {
                let code = ErrorCode::Internal;
                LlmError::new(code, code.user_message(Language::Chinese))
            }
            Self::Transient(code) | Self::Model(code) => {
                LlmError::new(code, code.user_message(Language::Chinese))
            }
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
        let mut progress = TurnProgress {
            usage: Usage::default(),
            can_retry_answer: true,
        };
        let result = self
            .generate(request, turn.clone(), &cancel, None, &mut progress)
            .await;
        let mut turn = turn.lock().unwrap();
        finish_turn(&mut turn, &cancel, progress.usage, result)
    }

    pub(crate) async fn generate(
        &mut self,
        mut request: ChatRequest,
        turn: Arc<Mutex<Turn>>,
        cancel: &CancellationToken,
        speech: Option<&SpeakLine<'_>>,
        progress: &mut TurnProgress,
    ) -> Result<(), LlmError> {
        request
            .tools
            .retain(|schema| self.allowed.iter().any(|spec| spec.name == schema.name));
        let mut state = RunningTurn {
            turn,
            speech,
            cancel: cancel.clone(),
            progress,
            deadline: Instant::now() + self.budget.tool_time.min(Duration::from_secs(120)),
        };
        self.rounds(&mut state, request)
            .await
            .map_err(TurnFailure::into_user_error)
    }

    async fn rounds(
        &mut self,
        state: &mut RunningTurn<'_>,
        mut request: ChatRequest,
    ) -> Result<(), TurnFailure> {
        let mut rounds_left = self.budget.tool_rounds.min(20);
        let mut forced = false;
        let mut retried_context = false;
        let mut ran_tools = false;
        let mut first_pending = true;
        let mut protect_effects = false;
        let mut retry_after_tools = None;
        // Constrain the first request only. Use the actual reduced tool list
        // for context accounting, retries and permission checks.
        let mut restore = None;
        if let Some(name) = self.executor.first {
            if request.tool_choice == ToolChoice::Auto
                && self.tool_choices.contains(&ToolChoice::Required)
                && (self.executor.first_while_thinking || !request.reasoning.enabled())
                && request.tools.iter().any(|s| s.name == name)
            {
                restore = Some(request.tools.clone());
                request.tools.retain(|s| s.name == name);
                request.tool_choice = ToolChoice::Required;
            }
        }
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
            let previous = (can_call
                || state.progress.can_retry_answer
                || (!retried_context && self.accounting.is_some()))
            .then(|| request.clone());
            let mut response = Response::default();
            let result = self.stream(state, request, &mut response, can_call).await;
            let transient = matches!(&result, Err(TurnFailure::Transient(_)))
                && response.text.is_empty()
                && response.reasoning.is_empty();
            let uncalled = matches!(&result, Err(TurnFailure::Uncalled));
            let malformed =
                matches!(&result, Err(TurnFailure::Reply(e)) if e.code == ErrorCode::Internal);
            if state.progress.can_retry_answer
                && (malformed || transient || uncalled)
                && response.calls.is_empty()
                && !state.cancel.is_cancelled()
            {
                // Repeat this request only. Preserve its context (including
                // completed tool calls), both usage receipts and the deadline.
                // The malformed attempt must never become a history message.
                state.progress.can_retry_answer = false;
                if protect_effects || (ran_tools && malformed) {
                    retry_after_tools = result.err();
                }
                request = previous.ok_or(TurnFailure::Model(ErrorCode::Internal))?;
                // Reconnect with the same logical ID. A malformed answer
                // instead needs a fresh generation, as before.
                if malformed {
                    request.request_id = new_request_id();
                    request.response_format =
                        request.response_format.map(|_| ResponseFormat::JsonStrict);
                }
                if uncalled {
                    request.request_id = new_request_id();
                }
                continue;
            }
            if !retried_context
                && matches!(result, Err(TurnFailure::Model(ErrorCode::ContextTooLong)))
                && response.text.is_empty()
                && response.reasoning.is_empty()
            {
                if let (Some(meter), Some(mut retry)) =
                    (self.accounting.as_mut(), previous.as_ref().cloned())
                {
                    // Keep this step's tool groups intact. Do not re-execute any calls.
                    let before = meter.ledger.total();
                    let turns = meter.ledger.halve_for_retry();
                    if turns == 0 || state.cancel.is_cancelled() {
                        return Err(TurnFailure::Model(ErrorCode::ContextTooLong));
                    }
                    let mut turn = state.turn.lock().unwrap();
                    turn.emit(TurnEvent::OmissionStarted { turns, before });
                    let prepared = meter.prepare(&mut retry);
                    let after = prepared
                        .as_ref()
                        .ok()
                        .map(|_| meter.ledger.snapshot(turn.conversation_id()));
                    turn.emit(TurnEvent::OmissionFinished { after });
                    drop(turn);
                    prepared?;
                    meter.reports.pop();
                    retried_context = true;
                    retry.request_id = new_request_id();
                    request = retry;
                    continue;
                }
            }
            if result.is_ok() && !response.calls.is_empty() {
                // After a tool round we are regenerating the answer only.
                // A second tool call could repeat a write with a new call ID.
                if let Some(error) = retry_after_tools {
                    return Err(error);
                }
                if !can_call {
                    return Err(TurnFailure::Model(ErrorCode::Internal));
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
                let (results, answer, effects) = self.tools(&ctx, &calls, &next, state).await;
                protect_effects |= effects;
                for message in results {
                    self.history.record(&message);
                    messages.push(message);
                }
                if first_pending
                    && matches!(answer, ToolAnswer::Complete)
                    && !state.cancel.is_cancelled()
                {
                    return Ok(());
                }
                first_pending &= matches!(answer, ToolAnswer::CorrectArguments);
                ran_tools = true;
            } else if let Message::Assistant {
                content: Some(_), ..
            } = &assistant
            {
                messages.push(assistant);
            }
            if state.cancel.is_cancelled() {
                return Err(TurnFailure::Model(ErrorCode::Cancelled));
            }
            if let Some(tools) = restore.take() {
                next.tool_choice = ToolChoice::Auto;
                next.tools = tools;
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
        let require_call =
            request.tool_choice == ToolChoice::Required && self.executor.first.is_some();
        let cancel = state.cancel.child_token();
        let mut stream = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TurnFailure::Model(ErrorCode::Cancelled)),
            result = self.provider.chat(request, cancel.clone()) => result?,
        };
        let mut reply = (self.reply)();
        let mut lines = Vec::new();
        let mut invalid_line = None;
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
                // A provider may send prose before a required call. It
                // cannot be a receipt until the tool has actually run.
                StreamEvent::Text(_) if require_call || invalid_line.is_some() => continue,
                StreamEvent::Text(delta) => {
                    response.text.push_str(&delta);
                    state.turn.lock().unwrap().emit(TurnEvent::Text {
                        delta: delta.clone(),
                    });
                    let parsed = reply.push(&delta, &mut lines);
                    emit_lines(state, &mut lines);
                    // A malformed line can arrive before the usage trailer.
                    // Stop parsing, but drain the stream for billing and errors.
                    invalid_line = parsed.err();
                }
                StreamEvent::Usage(usage) => {
                    if self.accounting.is_some(){
                        state.turn.lock().unwrap().emit(TurnEvent::RequestUsage{usage,requested_at});
                    }
                    response.tokens=Some(usage.reasoning);
                    let total = &mut state.progress.usage;
                    total.reasoning = total.reasoning.saturating_add(usage.reasoning);
                    total.input_tokens = total.input_tokens.saturating_add(usage.input_tokens);
                    total.cached_tokens = total.cached_tokens.saturating_add(usage.cached_tokens);
                    total.output_tokens = total.output_tokens.saturating_add(usage.output_tokens);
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
        let end = outcome?;
        if end.cut {
            // The output limit is not a transient formatting problem.
            state.progress.can_retry_answer = false;
        }
        let disconnected = !end.complete && !response.expired;
        let code = if disconnected {
            ErrorCode::Network
        } else {
            ErrorCode::Internal
        };
        if let Some(error) = invalid_line {
            return Err(TurnFailure::reply(code, error));
        }
        // A tool-only stream contains no sentence document to validate.
        let finished = reply.finish(
            ReplyEnd {
                complete: end.complete && final_answer,
                cut: end.cut,
            },
            &mut lines,
        );
        emit_lines(state, &mut lines);
        if require_call && final_answer && end.complete {
            return Err(TurnFailure::Uncalled);
        }
        if final_answer {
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
        state: &mut RunningTurn<'_>,
    ) -> (Vec<Message>, ToolAnswer, bool) {
        let mut answer = ToolAnswer::Continue;
        let mut effects = false;
        let deadline = state.deadline;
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
                let offered = request.tools.iter().any(|s| s.name == call.name);
                let result = executor
                    .run_for_turn(ctx, call, offered, Some(deadline))
                    .await;
                (call, result)
            });
            for (call, result) in join_all(group).await {
                // A rejected excerpt can still be corrected. Never replay
                // a committed or possibly committed write on a reconnect.
                let required = calls.len() == 1 && executor.first == Some(call.name.as_str());
                let invalid = matches!(result.error, Some(ToolError::InvalidArgs(_)));
                effects |= !read(call) && !invalid;
                if required && invalid {
                    answer = ToolAnswer::CorrectArguments;
                }
                if result.is_ok() && call.name == crate::registry::read_aloud::NAME {
                    state.progress.can_retry_answer = false;
                }
                // The executor has emitted ToolFinished. A receipt follows it
                // via the same caption and speech path as the rest of the answer.
                if result.is_ok() && !state.cancel.is_cancelled() {
                    if let Some(receipt) = result.receipt {
                        if required && receipt.complete {
                            answer = ToolAnswer::Complete;
                        }
                        emit_lines(
                            state,
                            &mut vec![Line {
                                speech: receipt.text.clone(),
                                display: receipt.text,
                            }],
                        );
                    }
                }
                if !result.images.is_empty() {
                    pictures.push(crate::llm::Part::Text(result.content.clone()));
                    pictures.extend(result.images.into_iter().map(crate::llm::Part::Image));
                }
                messages.push(Message::Tool {
                    call_id: call.id.clone(),
                    content: result.content,
                });
            }
            rest = remaining;
        }
        if !pictures.is_empty() {
            messages.push(Message::User(Content::Parts(pictures)));
        }
        (messages, answer, effects)
    }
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
