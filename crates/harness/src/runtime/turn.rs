use crate::agent::{
    context::{AnsweredTurn, Context, ExtraBlocks, Ledger},
    events::{EventBus, Turn, TurnEvent, TurnStatus},
    r#loop::{append_messages, finish_turn, AgentLoop, History, SpeakLine, TurnProgress},
};
use crate::channels::{
    output::{Line, ReplyEnd, ReplyProcessor, Sentences},
    scene::{asks_in_chinese, Scene},
    speech::{spoken_text, Delivery, SpeechQueue, Ticket},
};
use crate::llm::{
    catalog::Selection, tokens::TokenEstimator, ErrorCode, LlmError, Message, Provider, Usage,
};
use crate::registry::{
    capability::{CapabilityManifest, Kind, OutputMode, Prompt, RunMode},
    executor::ScopedExecutor,
    tool::ResultStore,
};
use anyhow::ensure;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct TurnInput<'a> {
    pub conversation_id: &'a str,
    pub kind: Kind,
    pub system: &'a str,
    pub history: &'a [AnsweredTurn],
    pub scene: &'a Scene,
    pub question: &'a str,
}

pub struct SpeechOutput<'a> {
    pub queue: &'a SpeechQueue,
    /// Muting speech interrupts audio at once (the sentence being read is cut off) while
    /// the turn continues to produce captions. Session mutes and barge-in use this.
    pub cancel: &'a CancellationToken,
    pub wake_words: &'a [String],
    pub audio: &'a (dyn Fn(&[u8]) + Send + Sync),
}

pub struct TurnRunner<'a> {
    pub provider: &'a dyn Provider,
    pub selection: &'a Selection,
    pub executor: &'a ScopedExecutor<'a>,
    pub results: Arc<dyn ResultStore>,
    pub bus: &'a EventBus,
    pub estimator: &'a TokenEstimator,
    /// None when the student's audio output is off.
    pub speech: Option<SpeechOutput<'a>>,
}

#[derive(Default)]
struct Messages(Vec<Message>);
impl History for Messages {
    fn record(&mut self, message: &Message) {
        self.0.push(message.clone());
    }
}

pub struct TurnReport {
    pub turn_id: String,
    pub status: TurnStatus,
    pub ledgers: Vec<Ledger>,
    pub usage: Usage,
    /// Newly generated assistant and tool messages, including partial replies.
    pub messages: Vec<Message>,
}

struct PlainText;
impl ReplyProcessor for PlainText {
    type Item = Line;
    fn push(&mut self, _: &str, _: &mut Vec<Line>) -> anyhow::Result<()> {
        Ok(())
    }
    fn finish(&mut self, _: ReplyEnd, _: &mut Vec<Line>) -> anyhow::Result<()> {
        Ok(())
    }
}

struct JsonReply {
    text: String,
    schema: Arc<jsonschema::Validator>,
}
impl ReplyProcessor for JsonReply {
    type Item = Line;
    fn push(&mut self, delta: &str, _: &mut Vec<Line>) -> anyhow::Result<()> {
        self.text.push_str(delta);
        Ok(())
    }
    fn finish(&mut self, end: ReplyEnd, _: &mut Vec<Line>) -> anyhow::Result<()> {
        ensure!(end.complete, "回答连接提前结束，请重试");
        let value: Value = serde_json::from_str(&self.text)
            .map_err(|_| anyhow::anyhow!("模型未返回完整的 JSON"))?;
        ensure!(
            self.schema.is_valid(&value),
            "模型返回的 JSON 不符合此能力的格式"
        );
        Ok(())
    }
}

pub struct TurnSteps<'a> {
    runner: &'a TurnRunner<'a>,
    input: &'a TurnInput<'a>,
    extras: &'a ExtraBlocks,
    capability: &'a CapabilityManifest,
    turn: Arc<Mutex<Turn>>,
    cancel: &'a CancellationToken,
    /// Queues each sentence for the voice, taking its place in the speech queue at once.
    speech: Option<Box<SpeakLine<'a>>>,
    messages: Messages,
    ledgers: Vec<Ledger>,
    progress: TurnProgress,
}

impl TurnSteps<'_> {
    pub fn cancellation(&self) -> &CancellationToken {
        self.cancel
    }
    pub fn messages(&self) -> &[Message] {
        &self.messages.0
    }

    /// Run the standard agent loop for this step; a pipeline can inspect its answer
    /// before supplying the next step's question.
    pub async fn run_loop(&mut self, question: &str) -> Result<(), LlmError> {
        let cap = self.capability;
        let runner = self.runner;
        let ctx = Context {
            system: match cap.prompt {
                Prompt::Caller => self.input.system,
                Prompt::Fixed(text) => text,
            },
            extras: self.extras,
            history: self.input.history,
            scene: self.input.scene,
            question,
            purpose: cap.purpose_for(self.input.kind),
            max_context: cap.recipe.max_context,
        };
        let allowed = if runner.selection.tools_with_json {
            cap.tools
                .iter()
                .filter_map(|name| runner.executor.spec(name))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut built = ctx
            .assemble_for(
                runner.selection,
                runner.estimator,
                cap.budget.output_tokens,
                !allowed.is_empty(),
            )
            .map_err(|e| LlmError::new(ErrorCode::Internal, e.to_string()))?;

        built.request.tools = allowed
            .iter()
            .map(|spec| crate::registry::schema::tool_schema(spec))
            .collect();
        if matches!(cap.output, OutputMode::Text) {
            built.request.response_format = None;
        }
        let chinese = asks_in_chinese(question);
        let mut reply = || -> Box<dyn ReplyProcessor<Item = Line>> {
            match &cap.output {
                OutputMode::Sentences => Box::new(Sentences::new(chinese)),
                OutputMode::Text => Box::new(PlainText),
                OutputMode::Json(schema) => Box::new(JsonReply {
                    text: String::new(),
                    schema: schema.clone(),
                }),
            }
        };
        AgentLoop {
            accounting: Some(crate::agent::context::Accounting {
                previous_len: built.request.messages.len(),
                ledger: built.ledger,
                estimator: runner.estimator,
                reports: &mut self.ledgers,
            }),
            provider: runner.provider,
            executor: runner.executor,
            results: runner.results.clone(),
            allowed: &allowed,
            tool_choices: runner.selection.tool_choices,
            reply: &mut reply,
            history: &mut self.messages,
            next_request: append_messages,
            budget: cap.budget.tools,
        }
        .generate(
            built.request,
            self.turn.clone(),
            self.cancel,
            self.speech.as_deref(),
            &mut self.progress,
        )
        .await
    }
}

impl TurnRunner<'_> {
    pub async fn run(
        &self,
        cap: &CapabilityManifest,
        input: TurnInput<'_>,
        cancel: CancellationToken,
    ) -> TurnReport {
        self.run_with(cap, input, cancel, &ExtraBlocks::default())
            .await
    }

    pub async fn run_with(
        &self,
        cap: &CapabilityManifest,
        input: TurnInput<'_>,
        cancel: CancellationToken,
        extras: &ExtraBlocks,
    ) -> TurnReport {
        let turn = self
            .bus
            .start_turn(input.conversation_id, cap.id, &self.selection.model.id);
        let turn_id = turn.id().to_owned();
        let turn = Arc::new(Mutex::new(turn));
        let speech = self
            .speech
            .as_ref()
            .filter(|s| cap.speak && !s.cancel.is_cancelled());
        // Each sentence carries the place in the speech queue it took when it was written.
        // A place not spoken (muted, interrupted, failed, or still in the channel when
        // the turn ends) is given up when its ticket is dropped, so later speech never
        // waits for it.
        let (sender, receiver) = speech
            .map(|_| mpsc::unbounded_channel::<(Line, Ticket, bool)>())
            .unzip();
        let speak_line = speech.zip(sender).map(|(output, sender)| {
            let queue = output.queue;
            let turn = turn.clone();
            let first = AtomicBool::new(true);
            Box::new(move |line: Line| {
                // A format error can end generation in this same poll, before
                // the voice task ever runs. Commit the first caption now.
                // Later captions still wait for the previous sentence's audio.
                let captioned = first.swap(false, Ordering::Relaxed);
                if captioned {
                    turn.lock().unwrap().emit(TurnEvent::Sentence {
                        display: line.display.clone(),
                        speech: line.speech.clone(),
                    });
                }
                // A send after the voice has stopped drops the line and frees its place.
                let _ = sender.send((line, queue.ticket(), captioned));
            }) as Box<SpeakLine<'_>>
        });
        let mut steps = TurnSteps {
            runner: self,
            extras,
            input: &input,
            capability: cap,
            turn: turn.clone(),
            cancel: &cancel,
            speech: speak_line,
            messages: Messages::default(),
            ledgers: Vec::new(),
            progress: TurnProgress {
                usage: Usage::default(),
                can_retry_answer: matches!(cap.output, OutputMode::Sentences),
            },
        };
        let generate = async {
            let result = match &cap.run {
                RunMode::Loop => steps.run_loop(input.question).await,
                RunMode::Pipeline(flow) => tokio::select! {
                    biased;
                    result = flow.run(&mut steps, input.question) => result,
                    _ = cancel.cancelled() => Ok(()),
                },
            };
            steps.speech.take(); // The voice drains the remaining sentences before Finished.
            result
        };
        let speak = async {
            if let (Some(speech), Some(mut lines)) = (speech, receiver) {
                while let Some((
                    Line {
                        display,
                        speech: script,
                    },
                    ticket,
                    captioned,
                )) = lines.recv().await
                {
                    if cancel.is_cancelled() {
                        break;
                    }
                    let text = (!speech.cancel.is_cancelled())
                        .then(|| spoken_text(&display, &script, speech.wake_words));
                    if !captioned {
                        turn.lock().unwrap().emit(TurnEvent::Sentence {
                            display,
                            speech: script,
                        });
                    }
                    let Some(text) = text else {
                        drop(ticket); // Muted: give the place up now.
                        continue;
                    };
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => break,
                        result = speech.queue.say_at(ticket, &text, Delivery::default(), speech.cancel, speech.audio) => {
                            result.map_err(|e| LlmError::new(ErrorCode::Internal, e.to_string()))?;
                        }
                    }
                }
            }
            Ok(())
        };
        let result = tokio::try_join!(generate, speak).map(|_| ());
        let status = finish_turn(
            &mut turn.lock().unwrap(),
            &cancel,
            steps.progress.usage,
            result,
        );
        TurnReport {
            turn_id,
            status,
            messages: steps.messages.0,
            ledgers: steps.ledgers,
            usage: steps.progress.usage,
        }
    }
}
