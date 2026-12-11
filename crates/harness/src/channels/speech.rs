//! The speech channel (harness.md §6.4): every whole sentence of an answer is turned
//! into what a teacher would say and synthesized, one sentence after another, with the
//! audio streamed out as it arrives. Interrupting stops it at once.
//!
//! Speech is an output channel, not a tool: the runtime hands it each sentence as soon
//! as the output channel has cut it out of the reply (harness.md §1.1, item 2).

pub mod math;
mod tts;

pub use tts::{Delivery, Language, Pace, Synthesizer};

use anyhow::Result;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

/// What is said for one sentence: formulas read out the way a teacher says them, and
/// no wake word ("小派觉得" becomes "我觉得").
pub fn spoken_text(display: &str, speech: &str, wake_words: &[String]) -> String {
    unsay_wake_words(&math::render(display, speech), wake_words)
}

/// Keeps wake words out of the voice: "小派觉得" is read as "我觉得".
pub fn unsay_wake_words(text: &str, words: &[String]) -> String {
    let mut out = text.to_owned();
    for word in words.iter().map(|w| w.trim()).filter(|w| !w.is_empty()) {
        let pattern = regex::RegexBuilder::new(&regex::escape(word))
            .case_insensitive(true)
            .build();
        let Ok(pattern) = pattern else { continue };
        out = pattern
            .replace_all(&out, |c: &regex::Captures<'_>| {
                let start = c.get(0).unwrap().start();
                let before = out[..start].chars().last();
                match before {
                    Some('是' | '叫') => "你的学习伙伴".to_owned(),
                    _ if word.is_ascii() => String::new(),
                    _ => "我".to_owned(),
                }
            })
            .into_owned();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How speaking one piece of text ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spoken {
    Done,
    /// Interrupted (or cancelled before it started): no audio is given out after this.
    Cancelled,
}

/// Speaks texts one at a time, in the order they were queued.
///
/// The answer's sentences are queued one after another as they are cut out of the
/// reply; anything else (H-15's `read_aloud`) takes the next place in line, after the
/// sentences already queued, so it never interrupts them. Audio of one text is never
/// mixed with another's.
#[derive(Debug)]
pub struct SpeechQueue {
    voice: Synthesizer,
    line: Arc<Line>,
}

/// A place in the queue, taken when the text is queued. Dropping it (spoken, failed,
/// cancelled, or never used) lets the next place speak.
#[derive(Debug)]
pub struct Ticket {
    number: u64,
    line: Arc<Line>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.line.leave(self.number);
    }
}

#[derive(Debug, Default)]
struct Line {
    state: StdMutex<Places>,
    moved: Notify,
}

#[derive(Debug, Default)]
struct Places {
    next: u64,
    /// The place now speaking (or about to).
    serving: u64,
    /// Places given up before their turn came.
    left: BTreeSet<u64>,
}

impl Line {
    fn places(&self) -> std::sync::MutexGuard<'_, Places> {
        // The lock is never held across a panic-prone call; recover the data anyway.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self) -> u64 {
        let mut places = self.places();
        places.next += 1;
        places.next - 1
    }

    fn leave(&self, number: u64) {
        let mut guard = self.places();
        let places = &mut *guard;
        if places.serving != number {
            places.left.insert(number);
            return;
        }
        places.serving += 1;
        while places.left.remove(&places.serving) {
            places.serving += 1;
        }
        drop(guard);
        self.moved.notify_waiters();
    }

    async fn turn(&self, number: u64) {
        loop {
            let moved = self.moved.notified();
            tokio::pin!(moved);
            moved.as_mut().enable();
            if self.places().serving == number {
                return;
            }
            moved.await;
        }
    }
}

impl SpeechQueue {
    pub fn new(voice: Synthesizer) -> Self {
        Self {
            voice,
            line: Arc::default(),
        }
    }

    pub fn synthesizer(&self) -> &Synthesizer {
        &self.voice
    }

    /// Takes the next place in the queue, now, without waiting.
    pub fn ticket(&self) -> Ticket {
        Ticket {
            number: self.line.take(),
            line: self.line.clone(),
        }
    }

    /// Waits until everything queued so far has been spoken (or given up), without
    /// speaking anything itself. Returns at once when `cancel` fires.
    pub async fn wait_idle(&self, cancel: &CancellationToken) {
        let ticket = self.ticket();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {}
            () = self.line.turn(ticket.number) => {}
        }
    }

    /// Queues `text` and speaks it when its turn comes, giving each piece of audio to
    /// `audio`. Returns when the audio has all been given out, or as soon as `cancel`
    /// fires; after that `audio` is not called again.
    pub async fn say(
        &self,
        text: &str,
        cancel: &CancellationToken,
        audio: impl FnMut(&[u8]),
    ) -> Result<Spoken> {
        let ticket = self.ticket();
        self.say_at(ticket, text, Delivery::default(), cancel, audio)
            .await
    }

    /// Speaks `text` the way `delivery` asks, at the place `ticket` holds: waits for the
    /// texts queued before it, then speaks. Cancelling gives up the place at once.
    pub async fn say_at(
        &self,
        ticket: Ticket,
        text: &str,
        delivery: Delivery,
        cancel: &CancellationToken,
        audio: impl FnMut(&[u8]),
    ) -> Result<Spoken> {
        if cancel.is_cancelled() {
            return Ok(Spoken::Cancelled);
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Ok(Spoken::Cancelled),
            () = self.line.turn(ticket.number) => {}
        }
        let spoken = tokio::select! {
            biased;
            _ = cancel.cancelled() => Ok(Spoken::Cancelled),
            result = self.voice.speak_as(text, delivery, audio) => result.map(|()| Spoken::Done),
        };
        drop(ticket);
        spoken
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_words_are_not_said() {
        let words = ["小派".to_owned(), "Hey Pal".to_owned()];
        assert_eq!(unsay_wake_words("小派觉得可以", &words), "我觉得可以");
        assert_eq!(unsay_wake_words("我是小派。", &words), "我是你的学习伙伴。");
        assert_eq!(unsay_wake_words("Hey pal here, look", &words), "here, look");
    }
}
