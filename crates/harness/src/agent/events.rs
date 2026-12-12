//! The turn event bus (harness.md §5).
//!
//! Everything a turn does becomes a [`TurnEvent`], wrapped in an [`Envelope`] with the
//! conversation, the turn and the milliseconds since the turn started. Events reach two
//! kinds of listeners:
//!
//! - [`EventSink`]s, called synchronously and in order for every event. The app's bridge
//!   is one: in 0.3.0 it translates turn events into the frontend events 0.2.0 already
//!   sends (table below), so the frontend does not change. A sink never misses an event.
//! - [`Subscriber`]s on a `tokio::sync::broadcast` channel: the developer panel, modules.
//!   A subscriber that falls behind gets [`Received::Lagged`], which says how many events
//!   it missed and hands back every `Finished` among them, so no one waits forever on a
//!   turn that already ended.
//!
//! A turn is driven through a [`Turn`]. It sends `Started` when created and always ends
//! with exactly one `Finished`: [`Turn::finish`], [`Turn::fail`] (`Error`, then
//! `Finished { Failed }`), [`Turn::cancel`], or `Finished { Cancelled }` when it is
//! dropped unfinished (the task was aborted because the student interrupted).
//!
//! Domain events between modules (for example `AttemptRecorded`) are separate and do
//! not travel on this bus.
//!
//! # From turn events to the frontend events of 0.2.0
//!
//! The app's bridge (H-14) does this translation. `ms` in the frontend payloads is
//! `at_ms` plus the turn's offset (the speech endpoint, `endpoint_ms`, for spoken
//! questions), as 0.2.0 computes it.
//!
//! | Frontend event (`kind`) | Payload | Comes from |
//! |---|---|---|
//! | `stage` "正在思考" | `{text}` | `Started` |
//! | `answer` | `{text, ms}` | `Sentence` (`display`, joined with the 0.2.0 separators) |
//! | `audio` | `{data, ms}` | speech channel speaking each `Sentence.speech`; not a turn event |
//! | `complete` | `{}` | `Finished { Completed }` |
//! | `stopped` | `{}` | `Finished { Cancelled }` when the student stopped the answer |
//! | `error` | `{message}` | `Error` (the `Finished { Failed }` after it adds nothing) |
//! | `stage` "正在转写" | `{text}` | listen channel, before the turn starts; not a turn event |
//! | `transcript` | `{text, ms}` | listen channel, before the turn starts; not a turn event |
//! | `empty` | `{}` | listen channel when nothing was asked; no turn starts |
//! | `scene` | `{page, roi, endpoint_ms}` | scene channel; not a turn event |
//! | `listening`, `mic_off`, `fatal`, `ready`, `camera`, `camera_*`, `meter`, `example`, preview frames | sensor data | the capture process, as in 0.2.0; not turn events |
//!
//! `Text`, `ToolStarted`, `ToolFinished`, `Compacted` and `Usage` have no 0.2.0
//! counterpart; only the new `turn` event for the developer panel carries them. `Asked`
//! is reserved for a later `ask_student` tool and is not sent in 0.3.0.

use crate::llm::error::ErrorCode;
use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tokio::sync::broadcast;
use uuid::Uuid;

/// How a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Completed,
    Cancelled,
    Failed,
}

/// Something a tool shows the student beside the answer (a mistake entry, an exercise).
/// Its kinds belong to the modules that send them (H-09, H-11).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Card {
    pub kind: String,
    pub data: Value,
}

/// Structured UI error. Parameters contain only public numeric metadata.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolFailure {
    pub code: &'static str,
    pub params: Value,
    pub message: String,
}

/// One thing a turn did.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TurnEvent {
    Started {
        capability: String,
        model: String,
    },
    Reasoning {
        delta: String,
    },
    ReasoningDone {
        ms: u64,
        tokens: Option<u32>,
    },
    /// Caption text as it streams in.
    Text {
        delta: String,
    },
    /// A complete sentence ready to show and speak (live answers).
    Sentence {
        display: String,
        speech: String,
    },
    ToolStarted {
        call_id: String,
        name: String,
        args_preview: String,
    },
    ToolFinished {
        call_id: String,
        ok: bool,
        summary: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<Box<ToolFailure>>,
        card: Option<Card>,
    },
    /// For a later `ask_student` tool; not sent in 0.3.0.
    Asked {
        question: String,
    },
    /// Messages `from_seq..=to_seq` were folded into a summary.
    Compacted {
        from_seq: u64,
        to_seq: u64,
    },
    /// A retry omits earlier groups for this request only. It writes no summary.
    OmissionStarted {
        turns: usize,
        before: u64,
    },
    OmissionFinished {
        /// A failed retry preparation has no new context.
        after: Option<Value>,
    },
    Context {
        data: Value,
    },
    RequestUsage {
        usage: crate::llm::Usage,
        requested_at: i64,
    },
    /// Token counts only; quota fields come with H-60.
    Usage {
        input: u32,
        cached: u32,
        output: u32,
    },
    Finished {
        status: TurnStatus,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
}

impl TurnEvent {
    pub fn is_finished(&self) -> bool {
        matches!(self, TurnEvent::Finished { .. })
    }
}

/// A turn event with where and when it happened.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Envelope {
    /// Position on the bus, counting from 1. Increases by one per event.
    pub seq: u64,
    pub conversation_id: String,
    pub turn_id: String,
    /// Milliseconds since the turn started.
    pub at_ms: u64,
    pub event: TurnEvent,
}

/// Receives every turn event, synchronously and in bus order.
///
/// Sinks run while the bus holds its lock, so that every sink sees the same order:
/// they must return quickly and must not send on the bus themselves.
pub trait EventSink: Send + Sync {
    fn send(&self, envelope: &Envelope);
}

/// Events a subscriber may fall behind by before it lags.
pub const DEFAULT_CAPACITY: usize = 1024;

/// `Finished` events kept for subscribers that lag past them.
const FINISHED_KEPT: usize = 256;

struct State {
    seq: u64,
    finished: VecDeque<Envelope>,
    /// The seq of the last Finished dropped from inished.
    evicted: u64,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    // A panicking sink must not take the bus down with it.
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn finished_between(state: &Mutex<State>, after: u64, before: u64) -> (Vec<Envelope>, bool) {
    let state = lock(state);
    let found = state
        .finished
        .iter()
        .filter(|f| f.seq > after && f.seq < before)
        .cloned()
        .collect();
    (found, state.evicted <= after)
}

/// Held by the bus and by running turns. Subscribers hold only state, so the channel
/// closes once the bus and every turn are gone.
struct Shared {
    state: Arc<Mutex<State>>,
    sinks: Vec<Arc<dyn EventSink>>,
    tx: broadcast::Sender<Envelope>,
}

impl Shared {
    fn publish(&self, conversation_id: &str, turn_id: &str, at_ms: u64, event: TurnEvent) {
        let mut state = lock(&self.state);
        state.seq += 1;
        let envelope = Envelope {
            seq: state.seq,
            conversation_id: conversation_id.to_owned(),
            turn_id: turn_id.to_owned(),
            at_ms,
            event,
        };
        for sink in &self.sinks {
            sink.send(&envelope);
        }
        if envelope.event.is_finished() {
            if state.finished.len() == FINISHED_KEPT {
                if let Some(old) = state.finished.pop_front() {
                    state.evicted = old.seq;
                }
            }
            state.finished.push_back(envelope.clone());
        }
        // No subscribers is fine.
        let _ = self.tx.send(envelope);
    }
}

/// The bus. Cheap to clone; clones share it.
#[derive(Clone)]
pub struct EventBus {
    shared: Arc<Shared>,
}

impl Default for EventBus {
    fn default() -> Self {
        EventBus::new(DEFAULT_CAPACITY, Vec::new())
    }
}

impl EventBus {
    /// A bus whose subscribers may fall `capacity` events behind, with these sinks.
    pub fn new(capacity: usize, sinks: Vec<Arc<dyn EventSink>>) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        EventBus {
            shared: Arc::new(Shared {
                state: Arc::new(Mutex::new(State {
                    seq: 0,
                    finished: VecDeque::new(),
                    evicted: 0,
                })),
                sinks,
                tx,
            }),
        }
    }

    /// Events sent from now on.
    pub fn subscribe(&self) -> Subscriber {
        // Under the lock, so no event falls between rx and last_seq.
        let state = lock(&self.shared.state);
        Subscriber {
            rx: self.shared.tx.subscribe(),
            last_seq: state.seq,
            state: Arc::clone(&self.shared.state),
            pending: None,
        }
    }

    /// Starts a turn with a new id and sends `Started`.
    pub fn start_turn(&self, conversation_id: &str, capability: &str, model: &str) -> Turn {
        let turn = Turn {
            shared: Arc::clone(&self.shared),
            conversation_id: conversation_id.to_owned(),
            turn_id: Uuid::now_v7().to_string(),
            started: Instant::now(),
            finished: false,
        };
        turn.publish(TurnEvent::Started {
            capability: capability.to_owned(),
            model: model.to_owned(),
        });
        turn
    }
}

/// One running turn. Ends with exactly one `Finished`, even when dropped unfinished.
pub struct Turn {
    shared: Arc<Shared>,
    conversation_id: String,
    turn_id: String,
    started: Instant,
    finished: bool,
}

impl Turn {
    pub fn id(&self) -> &str {
        &self.turn_id
    }

    pub fn conversation_id(&self) -> &str {
        &self.conversation_id
    }

    fn publish(&self, event: TurnEvent) {
        let at_ms = self.started.elapsed().as_millis() as u64;
        self.shared
            .publish(&self.conversation_id, &self.turn_id, at_ms, event);
    }

    /// Sends an event. `Finished` cannot be sent this way (use [`finish`](Self::finish));
    /// nothing is sent after the turn finished. Returns whether it was sent.
    pub fn emit(&mut self, event: TurnEvent) -> bool {
        if self.finished || event.is_finished() {
            return false;
        }
        self.publish(event);
        true
    }

    /// Ends the turn with `status`. Later calls do nothing.
    pub fn finish(&mut self, status: TurnStatus) {
        if !self.finished {
            self.finished = true;
            self.publish(TurnEvent::Finished { status });
        }
    }

    /// Sends `Error`, then ends the turn as failed.
    pub fn fail(&mut self, code: ErrorCode, message: impl Into<String>) {
        if !self.finished {
            self.publish(TurnEvent::Error {
                code,
                message: message.into(),
            });
            self.finish(TurnStatus::Failed);
        }
    }

    pub fn cancel(&mut self) {
        self.finish(TurnStatus::Cancelled);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// What a subscriber receives.
#[derive(Clone, Debug, PartialEq)]
pub enum Received {
    Event(Envelope),
    /// The subscriber fell behind and `missed` events were dropped for it. `finished`
    /// holds every `Finished` among them, in order; `complete` is false if so many turns
    /// ended meanwhile that some of their `Finished` were no longer kept.
    Lagged {
        missed: u64,
        finished: Vec<Envelope>,
        complete: bool,
    },
}

/// A listener on the broadcast channel.
pub struct Subscriber {
    rx: broadcast::Receiver<Envelope>,
    state: Arc<Mutex<State>>,
    last_seq: u64,
    pending: Option<Envelope>,
}

impl Subscriber {
    /// The next event, or `None` once the bus is gone and everything was received.
    pub async fn recv(&mut self) -> Option<Received> {
        if let Some(envelope) = self.pending.take() {
            return Some(self.deliver(envelope));
        }
        let mut missed = 0;
        loop {
            match self.rx.recv().await {
                Ok(envelope) if missed == 0 => return Some(self.deliver(envelope)),
                Ok(envelope) => {
                    let lagged = self.lagged(missed, envelope.seq);
                    self.pending = Some(envelope);
                    return Some(lagged);
                }
                Err(broadcast::error::RecvError::Lagged(n)) => missed += n,
                Err(broadcast::error::RecvError::Closed) if missed > 0 => {
                    return Some(self.lagged(missed, u64::MAX));
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    fn deliver(&mut self, envelope: Envelope) -> Received {
        self.last_seq = envelope.seq;
        Received::Event(envelope)
    }

    fn lagged(&mut self, missed: u64, before: u64) -> Received {
        let (finished, complete) = finished_between(&self.state, self.last_seq, before);
        if let Some(last) = finished.last() {
            self.last_seq = last.seq;
        }
        Received::Lagged {
            missed,
            finished,
            complete,
        }
    }
}
