//! Text questions through the harness (H-14a): the tutor capability run by the turn
//! runner, with its turn events translated back into the events the chat page has
//! always received (harness.md §5, §6.4).
//!
//! | Turn event | Frontend event |
//! |---|---|
//! | `Started` | `stage` "正在思考" |
//! | `Sentence` | `answer` `{text, ms}`, the caption joined with the 0.2.0 separators |
//! | speech channel audio (answer and `read_aloud`) | `audio` `{data, ms}` |
//! | `Error` | the error text the command returns |
//!
//! `complete` is sent by the command once the turn completed. `ms` counts from the
//! start of the turn, as 0.2.0 counted from the start of its reply. With speech on, a
//! caption is sent when its sentence's turn to be spoken comes, so the next caption
//! waits for the previous sentence's audio (the runner paces them); with speech off,
//! captions go out at once. Once the model calls `read_aloud`, the sentence being read is
//! finished, then the passage is read, and the rest of the answer is only shown: the
//! student hears the passage, not the passage and a spoken answer.
//! Nothing is sent after the turn was cancelled.

use crate::cloud::{Cloud, Previous, Scene};
use crate::options::Options;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use studypal_harness::agent::context::AnsweredTurn;
use studypal_harness::agent::devlog::Recorder;
use studypal_harness::agent::events::{
    Envelope, EventBus, EventSink, TurnEvent, TurnStatus, DEFAULT_CAPACITY,
};
use studypal_harness::channels::output::Captions;
use studypal_harness::channels::speech::SpeechQueue;
use studypal_harness::llm::catalog::{select_for_settings, ChatSettings, Selection};
use studypal_harness::llm::tokens::TokenEstimator;
use studypal_harness::llm::{
    Catalog, ChatRequest, EventStream, LlmError, Message, Provider, Purpose,
};
use studypal_harness::modules::tutor;
use studypal_harness::registry::capability::Kind;
use studypal_harness::registry::executor::Executor;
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
        model: chat.model.clone(),
    };
    select_for_settings(&settings, Purpose::Chat, tutor::capability().model)
        .map_err(|e| tutor_error(&e))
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
    notify: Notify,
    clock: Instant,
    cancel: CancellationToken,
    captions: Mutex<Captions>,
    first: OnceLock<u64>,
    error: Mutex<Option<String>>,
    turn: Arc<Mutex<String>>,
}

impl Bridge {
    fn ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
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
            TurnEvent::Sentence { display, .. } if !self.cancel.is_cancelled() => {
                let caption = self
                    .captions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .caption(display);
                let ms = self.ms();
                self.first.get_or_init(|| ms);
                (self.notify)("answer", json!({"text": caption, "ms": ms}));
            }
            TurnEvent::Error { message, .. } => {
                *self.error.lock().unwrap_or_else(|p| p.into_inner()) = Some(message.clone());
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

/// One question from the chat page.
pub struct TextTurn<'a> {
    pub options: &'a Options,
    pub question: &'a str,
    pub scene: &'a Scene,
    /// The answered pairs the page sends (already cut to its last 8).
    pub history: &'a [Previous],
    /// The voice, when the student's audio is on. `read_aloud` is offered only then.
    pub speech: Option<Arc<SpeechQueue>>,
}

/// Runs one text question. `Ok` with how the turn ended, or the error to show.
pub async fn run(
    provider: &dyn Provider,
    selection: &Selection,
    input: TextTurn<'_>,
    notify: Notify,
    recorder: Option<Arc<Recorder>>,
    cancel: &CancellationToken,
) -> Result<TurnStatus, String> {
    let options = input.options;
    let system = system_prompt(options);
    let history: Vec<AnsweredTurn> = input
        .history
        .iter()
        .enumerate()
        .map(|(i, Previous(question, answer, files))| AnsweredTurn {
            seq: i as u64 + 1,
            page_id: 0,
            question: question.clone(),
            answer: answer.clone(),
            attachments: files.clone(),
        })
        .collect();
    let clock = Instant::now();
    let audio: AudioSink = {
        let (notify, cancel) = (notify.clone(), cancel.clone());
        Arc::new(move |bytes: &[u8]| {
            if !cancel.is_cancelled() {
                let ms = clock.elapsed().as_millis() as u64;
                notify("audio", json!({"data": STANDARD.encode(bytes), "ms": ms}));
            }
        })
    };
    // Stops the answer's speech at once; nothing in a text turn mutes it midway.
    let speaking = CancellationToken::new();
    // This turn's quiet: once read_aloud is called, the sentence being read is finished
    // and the rest of the answer is only shown.
    let quiet = CancellationToken::new();
    let mut executor = Executor::new();
    if let Some(speech) = &input.speech {
        let failed: Failure =
            Arc::new(|error: &str| crate::diag!("speech", "read aloud failed: {error}"));
        let tool = ReadAloud::new(speech.clone(), audio.clone())
            .quieting(quiet.clone())
            .on_failure(failed);
        executor
            .register(Arc::new(tool))
            .map_err(|e| e.to_string())?;
    }
    let turn = Arc::new(Mutex::new(String::new()));
    let bridge = Arc::new(Bridge {
        notify,
        clock,
        cancel: cancel.clone(),
        captions: Mutex::new(Captions::new()),
        first: OnceLock::new(),
        error: Mutex::new(None),
        turn: turn.clone(),
    });
    let mut sinks: Vec<Arc<dyn EventSink>> = vec![bridge.clone()];
    if let Some(recorder) = &recorder {
        sinks.push(recorder.clone());
    }
    let bus = EventBus::new(DEFAULT_CAPACITY, sinks);
    let recorded = Recorded {
        provider,
        recorder: recorder.as_deref(),
        turn,
    };
    let estimator = TokenEstimator::default();
    let runner = TurnRunner {
        provider: &recorded,
        selection,
        executor: &executor,
        results: Arc::new(MemoryResults::default()),
        bus: &bus,
        estimator: &estimator,
        speech: input.speech.as_deref().map(|queue| SpeechOutput {
            queue,
            cancel: &speaking,
            quiet: &quiet,
            wake_words: &options.wake_words,
            audio: &*audio,
        }),
    };
    let capability = tutor::capability();
    let report = runner
        .run(
            &capability,
            TurnInput {
                conversation_id: "text",
                kind: Kind::Text,
                system: &system,
                history: &history,
                scene: input.scene,
                question: input.question,
            },
            cancel.clone(),
        )
        .await;
    if let Some(recorder) = &recorder {
        for ledger in &report.ledgers {
            recorder.ledger(&report.turn_id, ledger);
        }
    }
    let photos = input
        .scene
        .attachments
        .iter()
        .map(|a| a.images.len())
        .sum::<usize>();
    let answer = bridge
        .captions
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .text()
        .chars()
        .count();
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
            // A passage read aloud in the background is part of this answer.
            if let Some(speech) = &input.speech {
                speech.wait_idle(cancel).await;
            }
            crate::diag!(
                "cloud",
                "answered: first sentence {} ms, done {} ms, {answer} characters, {photos} images, {read_aloud} read aloud",
                bridge.first.get().copied().unwrap_or_default(),
                clock.elapsed().as_millis()
            );
            Ok(TurnStatus::Completed)
        }
        TurnStatus::Cancelled => Ok(TurnStatus::Cancelled),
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
            Err(message)
        }
    }
}

/// What the chat page asks.
pub struct TextQuestion<'a> {
    pub question: &'a str,
    pub scene: &'a Scene,
    pub history: &'a [Previous],
    /// The student's audio switch.
    pub speak: bool,
}

/// A text question with the student's settings: the chat service they chose (with the
/// project's DeepSeek key on DeepSeek's own address when theirs is empty) and their
/// voice when `speak` is on.
pub async fn answer_text(
    cloud: &Cloud,
    ask: TextQuestion<'_>,
    notify: Notify,
    recorder: Option<Arc<Recorder>>,
    cancel: &CancellationToken,
) -> Result<TurnStatus, String> {
    let selection = selection(cloud.options())?;
    let provider = match cloud.chat_provider(selection.wire) {
        Ok(provider) => provider,
        Err(e) => {
            // 0.2.0 checked the address when it sent the question, after "thinking".
            notify("stage", json!({"text": "正在思考"}));
            return Err(e.to_string());
        }
    };
    let input = TextTurn {
        options: cloud.options(),
        question: ask.question,
        scene: ask.scene,
        history: ask.history,
        speech: ask.speak.then(|| cloud.speech_queue()),
    };
    run(&provider, &selection, input, notify, recorder, cancel).await
}
#[cfg(test)]
mod tests;
