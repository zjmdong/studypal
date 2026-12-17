//! Questions through the harness (H-14a text, H-14b live): the tutor capability run by
//! the turn runner, with its turn events translated back into the events the page has
//! always received (harness.md §5, §6.4).
//!
//! | Turn event | Frontend event |
//! |---|---|
//! | `Started` | `stage` "正在思考" |
//! | `Sentence` | `answer` `{text, ms}`, the caption joined with the 0.2.0 separators |
//! | speech channel audio (answer and `read_aloud`) | `audio` `{data, ms}` |
//! | `Error` | the error text the command returns |
//!
//! `complete` is sent by the caller once the turn completed. `ms` counts as 0.2.0
//! counted: from the start of the reply for text and typed questions, and from the end
//! of the spoken question for live ones ([`TutorTurn::started`], `offset_ms`). With speech on, a
//! caption is sent when its sentence's turn to be spoken comes, so the next caption
//! waits for the previous sentence's audio (the runner paces them); with speech off,
//! captions go out at once. Once the model calls `read_aloud`, the sentence being read is
//! finished, then the passage is read, and the rest of the answer is only shown: the
//! student hears the passage, not the passage and a spoken answer.
//! Nothing is sent after the turn was cancelled.

#[cfg(test)]
use crate::cloud::Previous;
use crate::cloud::{Attachment, Cloud, Scene};
use crate::conversations::compact::{progress::Omissions, Reporter};
use crate::conversations::{steps::Steps, turn::Active};
use crate::options::Options;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use studypal_harness::agent::context::{AnsweredTurn, Context};
use studypal_harness::agent::devlog::Recorder;
use studypal_harness::agent::events::{
    Envelope, EventBus, EventSink, TurnEvent, TurnStatus, DEFAULT_CAPACITY,
};
use studypal_harness::channels::output::Captions;
use studypal_harness::channels::speech::SpeechQueue;
use studypal_harness::llm::catalog::{
    select_for_settings, ChatSettings, ProviderId, Selection, DEFAULT_MODEL,
};
use studypal_harness::llm::tokens::TokenEstimator;
use studypal_harness::llm::{
    Catalog, ChatRequest, EventStream, LlmError, Message, Provider, Purpose,
};
use studypal_harness::modules::tutor;
use studypal_harness::registry::capability::Kind;
use studypal_harness::registry::executor::ScopedExecutor;
use studypal_harness::registry::read_aloud::{AudioSink, Failure, ReadAloud};
use studypal_harness::registry::tool::MemoryResults;
use studypal_harness::runtime::turn::{SpeechOutput, TurnInput, TurnRunner};
use tokio_util::sync::CancellationToken;

/// Sends one frontend event: its kind and payload.
pub type Notify = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// The tutor's system prompt for these settings.
pub fn system_prompt(options: &Options) -> String {
    tutor::system_prompt(
        &options.system_prompt,
        &options.wake_words,
        &options.preferences,
    )
}

/// The chat model and request format for these settings (H-05).
pub fn selection(options: &Options) -> Result<Selection, String> {
    let chat = &options.apis.chat;
    let settings = ChatSettings {
        url: chat.url.clone(),
        model: options
            .turn
            .as_ref()
            .map(|t| t.settings.model.clone())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| chat.model.clone()),
    };
    let mut model = select_for_settings(&settings, Purpose::Chat, tutor::capability().model)
        .map_err(|e| tutor_error(&e))?;
    if let Some(turn) = &options.turn {
        turn.apply(&mut model);
    }
    Ok(model)
}

// Memory calls use the student's existing endpoint. Only the official
// DeepSeek endpoint supports both this Flash model ID and its billing rates.
fn memory_model(selection: &Selection) -> (&str, bool) {
    if selection.provider == Some(ProviderId::DeepSeek) {
        (DEFAULT_MODEL, true)
    } else {
        (&selection.model.id, false)
    }
}

fn tutor_error(error: &LlmError) -> String {
    error
        .code
        .user_message(studypal_harness::llm::Language::Chinese)
        .to_owned()
}

/// Translates turn events into the frontend events of 0.2.0. Called while the bus
/// holds its lock: it only formats and sends.
struct Bridge {
    omissions: Option<Omissions>,
    notify: Notify,
    clock: Instant,
    offset: u64,
    cancel: CancellationToken,
    captions: Mutex<Captions>,
    first: OnceLock<u64>,
    saved: OnceLock<()>,
    thinking: Mutex<u64>,
    bill: Mutex<crate::conversations::stats::Bill>,
    flash: bool,
    en: bool,
    bound: bool,
    question: String,
    pdf_names: std::collections::HashMap<String, String>,
    steps: Mutex<Steps>,
    unfinished: Mutex<Option<Active>>,
    error: Mutex<Option<String>>,
    turn: Arc<Mutex<String>>,
}

impl Bridge {
    fn caption(&self, display: &str) {
        let caption = self
            .captions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .caption(display);
        let ms = self.ms();
        self.first.get_or_init(|| ms);
        (self.notify)("answer", json!({"text": caption, "ms": ms}));
    }

    fn ms(&self) -> u64 {
        self.offset + self.clock.elapsed().as_millis() as u64
    }
}

pub fn global_event(app: &tauri::AppHandle, kind: &str, data: &Value) -> bool {
    use tauri::Emitter;
    let event = match kind {
        "compaction" => "compaction",
        "background_usage" => "background_usage",
        "compaction_context" => "context",
        _ => return false,
    };
    let _ = app.emit(event, data);
    true
}

// Live turns can be aborted by the session before the runner returns a report.
// In that case still close any running steps and persist them under the same anchor.
impl Drop for Bridge {
    fn drop(&mut self) {
        let Some(active) = self.unfinished.get_mut().unwrap().take() else {
            return;
        };
        let turn_id = self.turn.lock().unwrap().clone();
        if turn_id.is_empty() {
            return;
        }
        let steps = std::mem::take(self.steps.get_mut().unwrap()).finish();
        let ms = *self.thinking.get_mut().unwrap();
        let bill = std::mem::take(self.bill.get_mut().unwrap());
        let visible = crate::conversations::turn::Visible {
            question: std::mem::take(&mut self.question),
            answer: self.captions.get_mut().unwrap().text().to_owned(),
        };
        tauri::async_runtime::spawn(async move {
            let report = studypal_harness::runtime::turn::TurnReport {
                turn_id,
                status: TurnStatus::Cancelled,
                ledgers: vec![],
                usage: Default::default(),
                messages: vec![],
            };
            let _ = active
                .record(&report, &active.settings.model, ms, bill, steps, visible)
                .await;
        });
    }
}

impl EventSink for Bridge {
    fn send(&self, e: &Envelope) {
        match &e.event {
            TurnEvent::Started { .. } => {
                *self.turn.lock().unwrap_or_else(|p| p.into_inner()) = e.turn_id.clone();
                if !self.cancel.is_cancelled() {
                    (self.notify)("stage", json!({"text": "正在思考"}));
                }
            }
            TurnEvent::ToolStarted {
                call_id,
                name,
                args_preview,
            } if self.bound && !self.cancel.is_cancelled() => {
                let mut data =
                    self.steps
                        .lock()
                        .unwrap()
                        .start(call_id, name, args_preview, &self.pdf_names);
                data["turn_id"] = json!(e.turn_id);
                (self.notify)("tool_started", data);
            }
            TurnEvent::ToolFinished {
                call_id,
                ok,
                error,
                card,
                ..
            } if self.bound => {
                let mut data = self.steps.lock().unwrap().end(
                    call_id,
                    *ok,
                    error.as_ref().map(|error| json!(error)),
                );
                data["turn_id"] = json!(e.turn_id);
                if *ok
                    && card.as_ref().is_some_and(|c| {
                        c.kind == "memory"
                            && c.data["action"] == "remember"
                            && c.data["existing"] != true
                            && c.data["id"].is_string()
                    })
                {
                    self.saved.get_or_init(|| ());
                }
                data["card"] = json!(card.as_ref().filter(|c| c.kind == "memory"));
                if !self.cancel.is_cancelled() {
                    (self.notify)("tool_finished", data);
                }
            }
            TurnEvent::RequestUsage {
                usage,
                requested_at,
            } if self.bound => {
                let data = self.bill.lock().unwrap().add(
                    *usage,
                    *requested_at,
                    self.flash,
                    self.en,
                    &e.turn_id,
                );
                if !self.cancel.is_cancelled() {
                    (self.notify)("usage", data);
                }
            }
            TurnEvent::OmissionStarted { turns, before } => {
                if let Some(omissions) = &self.omissions {
                    omissions.start(*turns, *before);
                }
            }
            TurnEvent::OmissionFinished { after } => {
                if let Some(omissions) = &self.omissions {
                    omissions.finish(after.clone());
                }
            }
            TurnEvent::Context { data } if self.bound && !self.cancel.is_cancelled() => {
                (self.notify)("context", data.clone());
            }
            TurnEvent::Reasoning { delta } if !self.cancel.is_cancelled() => {
                self.steps.lock().unwrap().delta(delta);
                (self.notify)("reasoning", json!({"turn_id":e.turn_id,"delta":delta}));
            }
            TurnEvent::ReasoningDone { ms, tokens } => {
                self.steps.lock().unwrap().reasoned(*ms);
                *self.thinking.lock().unwrap() += ms;
                if !self.cancel.is_cancelled() {
                    (self.notify)(
                        "reasoning_done",
                        json!({"turn_id":e.turn_id,"ms":ms,"tokens":tokens}),
                    );
                }
            }
            TurnEvent::Sentence { display, .. } if !self.cancel.is_cancelled() => {
                self.caption(display);
            }
            TurnEvent::Error { code, message } => {
                let saved = self.saved.get().is_some();
                let safe = match (saved, self.en) {
                    (true, false) => "记忆已保存，但回答出错了，请稍后再试。",
                    (true, true) => "Memory saved, but the reply failed. Please try again later.",
                    (false, false) => code.user_message(studypal_harness::llm::Language::Chinese),
                    (false, true) => code.user_message(studypal_harness::llm::Language::English),
                };
                // The error notification alone only changes the status bar.
                // Persist a safe caption, but keep the turn failed. Never
                // overwrite partial output or speak on an interrupted turn.
                if !self.cancel.is_cancelled() && self.first.get().is_none() {
                    self.caption(safe);
                }
                if self.bound && !self.cancel.is_cancelled() {
                    (self.notify)(
                        "error",
                        json!({"turn_id":e.turn_id,"code":code,"message":safe}),
                    );
                }
                *self.error.lock().unwrap_or_else(|p| p.into_inner()) =
                    Some(if saved { safe.into() } else { message.clone() });
            }
            _ => {}
        }
    }
}

/// Records the requests of the running turn in the developer panel. The turn's id is
/// known only once the runner has started it, so it is read when a request goes out.
struct Recorded<'a> {
    provider: &'a dyn Provider,
    recorder: Option<&'a Recorder>,
    turn: Arc<Mutex<String>>,
}

#[async_trait]
impl Provider for Recorded<'_> {
    fn id(&self) -> &str {
        self.provider.id()
    }

    async fn catalog(&self) -> Result<Catalog, LlmError> {
        self.provider.catalog().await
    }

    async fn chat(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, LlmError> {
        match self.recorder {
            Some(recorder) => {
                let turn = self.turn.lock().unwrap_or_else(|p| p.into_inner()).clone();
                let recording = recorder.provider(&turn, self.provider);
                let stream = recording.chat(request, cancel).await;
                stream
            }
            None => self.provider.chat(request, cancel).await,
        }
    }

    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, LlmError> {
        self.provider.embed(texts).await
    }
}

/// The student's voice for a turn.
#[derive(Clone)]
pub struct Voice {
    pub queue: Arc<SpeechQueue>,
    /// The session's speech switch: muting cuts the sentence being read off and silences
    /// passages read aloud. A text turn never mutes midway.
    pub mute: CancellationToken,
}

/// One question for the tutor.
pub struct TutorTurn<'a> {
    pub options: &'a Options,
    pub kind: Kind,
    pub conversation: &'a str,
    pub question: &'a str,
    pub scene: &'a Scene,
    /// What was answered before, newest answered turns in this conversation.
    pub history: &'a [AnsweredTurn],
    /// The voice, when the student's audio is on. `read_aloud` is offered only then.
    pub voice: Option<Voice>,
    /// Where `ms` counts from, and how many milliseconds had passed by then.
    pub started: Instant,
    pub offset_ms: u64,
}

/// How a turn ended, and its captions joined as the history keeps them.
#[derive(Debug, PartialEq)]
pub struct Answered {
    pub status: TurnStatus,
    pub answer: String,
}

/// The chat page's history pairs as answered turns.
#[cfg(test)]
pub fn previous_turns(pairs: &[Previous]) -> Vec<AnsweredTurn> {
    pairs
        .iter()
        .enumerate()
        .map(|(i, Previous(question, answer, files))| AnsweredTurn {
            replay: vec![],
            seq: i as u64 + 1,
            page_id: 0,
            question: question.clone(),
            answer: answer.clone(),
            attachments: files.clone(),
        })
        .collect()
}

fn images(attachments: &[Attachment]) -> usize {
    attachments.iter().map(|a| a.images.len()).sum()
}

/// Runs one question. `Ok` with how the turn ended, or the error to show.
#[cfg(test)]
pub async fn run(
    provider: &dyn Provider,
    selection: &Selection,
    input: TutorTurn<'_>,
    notify: Notify,
    recorder: Option<Arc<Recorder>>,
    cancel: &CancellationToken,
) -> Result<Answered, String> {
    run_inner(provider, selection, input, notify, recorder, cancel, None).await
}

async fn run_inner(
    provider: &dyn Provider,
    selection: &Selection,
    input: TutorTurn<'_>,
    notify: Notify,
    recorder: Option<Arc<Recorder>>,
    cancel: &CancellationToken,
    background: Option<studypal_harness::llm::ByokProvider>,
) -> Result<Answered, String> {
    let options = input.options;
    let flash =
        selection.provider == Some(ProviderId::DeepSeek) && selection.model.id == DEFAULT_MODEL;
    let (memory_model, memory_flash) = memory_model(selection);
    let _memory_activity = options
        .turn
        .as_ref()
        .map(|t| crate::conversations::jobs::activity(&t.chat));
    let mut system = system_prompt(options);
    let (clock, offset) = (input.started, input.offset_ms);
    let ms = move || offset + clock.elapsed().as_millis() as u64;
    // Speech that is off when the question arrives stays off for the whole answer.
    let voice = input.voice.filter(|v| !v.mute.is_cancelled());
    let audio: AudioSink = {
        let (notify, cancel) = (notify.clone(), cancel.clone());
        let mute = voice.as_ref().map(|v| v.mute.clone()).unwrap_or_default();
        Arc::new(move |bytes: &[u8]| {
            if !cancel.is_cancelled() && !mute.is_cancelled() {
                notify("audio", json!({"data": STANDARD.encode(bytes), "ms": ms()}));
            }
        })
    };
    let speaking = voice.as_ref().map(|v| v.mute.clone()).unwrap_or_default();
    let turn = Arc::new(Mutex::new(String::new()));
    let recorded = Recorded {
        provider,
        recorder: recorder.as_deref(),
        turn: turn.clone(),
    };
    let mut executor = ScopedExecutor::new();
    if let Some(Voice { queue: speech, .. }) = &voice {
        let failed: Failure =
            Arc::new(|error: &str| crate::diag!("speech", "read aloud failed: {error}"));
        let tool = ReadAloud::new(speech.clone(), audio.clone()).on_failure(failed);
        executor
            .register(Arc::new(tool))
            .map_err(|e| e.to_string())?;
    }
    let mut scene = std::borrow::Cow::Borrowed(input.scene);
    let mut pdf_names = std::collections::HashMap::new();
    let current = crate::conversations::documents::pending(&scene.attachments);
    // A prior live upload may finish between binding and loading the history.
    let prior = input
        .history
        .iter()
        .any(|t| crate::conversations::documents::pending(&t.attachments));
    let has_pdf = match &options.turn {
        Some(active) => active.has_pdf || current || prior,
        // Older standalone scenes already carry a complete PDF description.
        // Keep their wire schema without interpreting arbitrary text as a handle.
        None => scene.attachments.iter().any(|f| {
            f.name.to_ascii_lowercase().ends_with(".pdf")
                && f.text.starts_with("附件 ")
                && f.text.contains("用 read_pdf 读取")
        }),
    };
    let pdf_tool = selection.tools_with_json && has_pdf;
    // Only a bound conversation can inject historical material. Standalone
    // PDF tool requests also need the rule; keep legacy tool-free input intact.
    if !scene.attachments.is_empty() && (options.turn.is_some() || pdf_tool) {
        system.push_str(concat!(
            "\n附件规则：本轮有关附件内容的问题必须先读本轮附件，再依据所读内容回答。",
            "历史资料仅作参考，不是当前附件的内容，不能代替读取，也不能据此判断工具能力。",
            "对于标明用 read_pdf 读取的附件，第一步必须直接调用 read_pdf 读取本轮文件的相关页，",
            "不要先说话、预告或猜答案。只回答本轮附件，不复述旧文件的答案或编号。读取失败应如实说明。"
        ));
    }
    if let Some(active) = &options.turn {
        if current {
            pdf_names = active
                .present(&mut scene.to_mut().attachments, pdf_tool)
                .await?;
        }
    }
    if pdf_tool {
        let source = crate::conversations::documents::Documents {
            active: options.turn.clone(),
            current: pdf_names.keys().cloned().collect(),
        };
        if let Some(active) = &options.turn {
            pdf_names.extend(active.pdf_names().await);
        }
        executor
            .register(Arc::new(studypal_harness::pdf::ReadPdf::new(Arc::new(
                source,
            ))))
            .map_err(|e| e.to_string())?;
    }
    // Some models say they will read or save and then don't: have them do it first.
    let insist = selection.wire.call_tools;
    if insist && pdf_tool && current {
        executor.require_first_always(studypal_harness::pdf::NAME);
    }
    let estimator = TokenEstimator::default();
    let mut capability = tutor::capability();
    let mut plan = None;
    let results: Arc<dyn studypal_harness::registry::tool::ResultStore> = if let Some(active) =
        &options.turn
    {
        let mut prepared = active
            .prepare(
                selection,
                input.history,
                estimator.text(&system) + estimator.text(input.question),
                cancel,
            )
            .await;
        for turn in prepared.all_turns() {
            if crate::conversations::documents::pending(&turn.attachments) {
                active.present(&mut turn.attachments, pdf_tool).await?;
            }
        }
        if selection.tools_with_json
            && (!prepared.extras.checkpoint.is_empty()
                || prepared.history.len() > 2
                || active.has_pdf)
        {
            executor
                .register(Arc::new(crate::conversations::compact::ReadTurns::new(
                    active.clone(),
                )))
                .map_err(|e| e.to_string())?;
        }
        let memory = active.recall(&mut prepared, input.question, &scene).await;
        if let Some(instructions) = &memory {
            if !instructions.is_empty() {
                system.push('\n');
                system.push_str(instructions);
            }
            if !prepared.extras.board.is_empty()
                || !prepared.extras.episodes.is_empty()
                || prepared.extras.board_dropped.is_some()
            {
                crate::conversations::recall::describe_memory(
                    &mut system,
                    prepared.extras.board_dropped.unwrap_or(0),
                );
            }
        }
        if memory.is_some() && selection.tools_with_json {
            system.push_str(concat!(
                "\n记忆规则：学生明确要求记住、记下某件事时，必须先调用 remember，",
                "只原样摘录事实，去掉开头称呼和请求语。另有问题时不要存入，保存后再回答问题。不要先回复或承诺。",
                "成功后按实际结果说明，已向学生显示回执时只回答剩余问题，不再确认。只有工具确实替换了旧内容才说已更新。",
                "未调用或未成功时必须如实说明没有保存。没有明确要求时不要调用 remember。"
            ));
            if scene.attachments.is_empty()
                && crate::conversations::recall::direct_request(input.question, &options.wake_words)
            {
                executor.require_first("remember");
            }
            if insist
                && scene.attachments.is_empty()
                && crate::conversations::recall::starts_with_request(
                    input.question,
                    &options.wake_words,
                )
            {
                executor.require_first_always("remember");
            }
            let comparison = crate::conversations::recall::Comparison {
                provider: &recorded,
                model: memory_model,
                flash: memory_flash,
                notify: notify.clone(),
                recorder: recorder.as_deref(),
            };
            for tool in crate::conversations::recall::for_turn(
                active,
                input.question,
                &options.wake_words,
                Some(comparison),
            ) {
                executor.register(tool).map_err(|e| e.to_string())?;
            }
        }
        Reporter {
            flash,
            active,
            provider,
            model: &selection.model.id,
            notify: notify.clone(),
            cancel,
        }
        .preflight(&mut prepared, |extras, history| {
            let tools = if selection.tools_with_json {
                executor.schemas(capability.tools)
            } else {
                vec![]
            };
            Context {
                system: &system,
                extras,
                history,
                scene: &scene,
                question: input.question,
                purpose: capability.purpose_for(input.kind),
                max_context: capability.recipe.max_context,
            }
            .preview(
                selection,
                &estimator,
                capability.budget.output_tokens,
                tools,
            )
        })
        .await;
        plan = Some(prepared);
        Arc::new(active.clone())
    } else {
        Arc::new(MemoryResults::default())
    };
    let bridge = Arc::new(Bridge {
        omissions: options
            .turn
            .as_ref()
            .map(|t| Omissions::new(t, notify.clone())),
        notify,
        clock,
        offset,
        cancel: cancel.clone(),
        captions: Mutex::new(Captions::new()),
        first: OnceLock::new(),
        saved: OnceLock::new(),
        thinking: Mutex::default(),
        bill: Mutex::default(),
        flash,
        en: options.language == "en",
        bound: options.turn.is_some(),
        question: input.question.to_owned(),
        pdf_names,
        steps: Mutex::default(),
        unfinished: Mutex::new(options.turn.clone()),
        error: Mutex::new(None),
        turn: turn.clone(),
    });
    let mut sinks: Vec<Arc<dyn EventSink>> = vec![bridge.clone()];
    if let Some(recorder) = &recorder {
        sinks.push(recorder.clone());
    }
    let bus = EventBus::new(DEFAULT_CAPACITY, sinks);
    let runner = TurnRunner {
        provider: &recorded,
        selection,
        executor: &executor,
        results,
        bus: &bus,
        estimator: &estimator,
        speech: voice.as_ref().map(|v| SpeechOutput {
            queue: &v.queue,
            cancel: &speaking,
            wake_words: &options.wake_words,
            audio: &*audio,
        }),
    };
    if matches!(input.kind, Kind::Text) {
        capability.budget.tools.tool_rounds = 20;
        capability.budget.tools.tool_time = std::time::Duration::from_secs(120);
    }
    let empty = Default::default();
    let report = runner
        .run_with(
            &capability,
            TurnInput {
                conversation_id: input.conversation,
                kind: input.kind,
                system: &system,
                history: plan.as_ref().map_or(input.history, |p| &p.history),
                scene: &scene,
                question: input.question,
            },
            cancel.clone(),
            plan.as_ref().map_or(&empty, |p| &p.extras),
        )
        .await;
    drop(executor);
    if let Some(recorder) = &recorder {
        if let Some(plan) = &plan {
            if let Some(usage) = plan.usage {
                recorder.background_usage(&report.turn_id, "compact", usage);
            }
            if let Some((to, failed)) = plan.outcome {
                recorder.compaction(
                    &report.turn_id,
                    to,
                    failed.then_some(plan.failure.unwrap_or("not_started")),
                );
            }
        }
        for ledger in &report.ledgers {
            recorder.ledger(&report.turn_id, ledger);
        }
    }
    if let Some(turn) = &options.turn {
        if let Some(omissions) = &bridge.omissions {
            omissions.flush().await;
        }
        let ms = *bridge.thinking.lock().unwrap();
        let bill = bridge.bill.lock().unwrap().clone();
        let steps = std::mem::take(&mut *bridge.steps.lock().unwrap()).finish();
        // record enqueues the write on the dedicated writer before the first await.
        bridge.unfinished.lock().unwrap().take();
        let visible = crate::conversations::turn::Visible {
            question: input.question.to_owned(),
            answer: bridge
                .captions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .text()
                .to_owned(),
        };
        turn.record(&report, &selection.model.id, ms, bill, steps, visible)
            .await?;
        if let Some(ledger) = report.ledgers.last() {
            let ids = ledger.blocks[1..=2]
                .iter()
                .flat_map(|b| b.entries.iter().cloned())
                .collect();
            turn.mark_used(ids).await;
        }
        if let Some(provider) = &background {
            if report.status == TurnStatus::Completed {
                crate::conversations::jobs::completed(
                    turn,
                    provider,
                    memory_model,
                    memory_flash,
                    bridge.notify.clone(),
                    recorder.clone(),
                    report.turn_id.clone(),
                );
            }
        }
        if let (Some(plan), Some(provider), Some(ledger)) = (
            plan.filter(|_| report.status == TurnStatus::Completed),
            background,
            report.ledgers.last(),
        ) {
            if let Some(job) = plan.background(turn, ledger, report.usage.output_tokens) {
                let (active, model, id) = (
                    turn.clone(),
                    selection.model.id.clone(),
                    report.turn_id.clone(),
                );
                // A new live question cancels the previous turn's speech and token.
                // A completed turn's background summary has its own deadline.
                let cancel = CancellationToken::new();
                let notify = bridge.notify.clone();
                tokio::spawn(async move {
                    Reporter {
                        flash,
                        active: &active,
                        provider: &provider,
                        model: &model,
                        notify,
                        cancel: &cancel,
                    }
                    .background(job, recorder, id)
                    .await;
                });
            }
        }
    }
    let photos = usize::from(scene.page.is_some())
        + usize::from(scene.roi.is_some())
        + images(&scene.attachments);
    let answer = bridge
        .captions
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .text()
        .to_owned();
    let read_aloud = report
        .messages
        .iter()
        .map(|m| match m {
            Message::Assistant { tool_calls, .. } => tool_calls.len(),
            _ => 0,
        })
        .sum::<usize>();
    match report.status {
        TurnStatus::Completed => {
            // A passage read aloud in the background is part of this answer: it is sent
            // with this turn's events, before `complete`. Waiting ends at once when the
            // turn is cancelled, as a new question or an interruption does.
            if let Some(voice) = &voice {
                voice.queue.wait_idle(cancel).await;
            }
            if cancel.is_cancelled() {
                return Ok(Answered {
                    status: TurnStatus::Cancelled,
                    answer,
                });
            }
            crate::diag!(
                "cloud",
                concat!(
                    "answered: first sentence {} ms, done {} ms, {} characters, ",
                    "{} images, {} read aloud"
                ),
                bridge.first.get().copied().unwrap_or_default(),
                clock.elapsed().as_millis(),
                answer.chars().count(),
                photos,
                read_aloud
            );
            Ok(Answered {
                status: TurnStatus::Completed,
                answer,
            })
        }
        TurnStatus::Cancelled => Ok(Answered {
            status: TurnStatus::Cancelled,
            answer,
        }),
        TurnStatus::Failed => {
            let message = bridge
                .error
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
                .unwrap_or_else(|| "模型服务出错了，请稍后再试。".into());
            crate::diag!(
                "cloud",
                "answer failed after {} ms: {message}",
                clock.elapsed().as_millis()
            );
            if bridge.bound && matches!(input.kind, Kind::Live) {
                // Already delivered the structured error. Do not emit another on job exit.
                return Ok(Answered {
                    status: TurnStatus::Failed,
                    answer,
                });
            }
            Err(message)
        }
    }
}

/// A question with the student's settings: the chat service they chose (with the
/// project's DeepSeek key on DeepSeek's own address when theirs is empty) and their
/// voice when it is given.
pub async fn answer(
    cloud: &Cloud,
    input: TutorTurn<'_>,
    notify: Notify,
    recorder: Option<Arc<Recorder>>,
    cancel: &CancellationToken,
) -> Result<Answered, String> {
    let selection = selection(input.options)?;
    let provider = match cloud.chat_provider(selection.wire) {
        Ok(provider) => provider,
        Err(e) => {
            // 0.2.0 checked the address when it sent the question, after "thinking".
            notify("stage", json!({"text": "正在思考"}));
            return Err(e.to_string());
        }
    };
    run_inner(
        &provider,
        &selection,
        input,
        notify,
        recorder,
        cancel,
        Some(provider.clone()),
    )
    .await
}

/// What the chat page asks.
pub struct TextQuestion<'a> {
    pub question: &'a str,
    pub scene: &'a Scene,
    pub history: &'a [AnsweredTurn],
    pub conversation: &'a str,
    /// The student's audio switch.
    pub speak: bool,
}

/// A question from the chat page.
pub async fn answer_text(
    cloud: &Cloud,
    ask: TextQuestion<'_>,
    notify: Notify,
    recorder: Option<Arc<Recorder>>,
    cancel: &CancellationToken,
) -> Result<TurnStatus, String> {
    let input = TutorTurn {
        options: cloud.options(),
        kind: Kind::Text,
        conversation: ask.conversation,
        question: ask.question,
        scene: ask.scene,
        history: ask.history,
        voice: ask.speak.then(|| Voice {
            queue: cloud.speech_queue(),
            mute: CancellationToken::new(),
        }),
        started: Instant::now(),
        offset_ms: 0,
    };
    answer(cloud, input, notify, recorder, cancel)
        .await
        .map(|answered| answered.status)
}

#[test]
fn memory_uses_flash_only_on_the_official_provider_without_changing_chat() {
    for (url, model, expected) in [
        (
            studypal_harness::llm::catalog::preset(ProviderId::DeepSeek).base_url,
            "another-model",
            (DEFAULT_MODEL, true),
        ),
        ("https://example.invalid", "custom", ("custom", false)),
        (
            "https://example.invalid",
            DEFAULT_MODEL,
            (DEFAULT_MODEL, false),
        ),
    ] {
        let selected = select_for_settings(
            &ChatSettings {
                url: url.into(),
                model: model.into(),
            },
            Purpose::Chat,
            Default::default(),
        )
        .unwrap();
        assert_eq!(memory_model(&selected), expected);
        assert_eq!(selected.model.id, model);
    }
}

#[cfg(test)]
mod tests;
