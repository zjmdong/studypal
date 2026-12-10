//! The speech channel (harness.md §6.4): every whole sentence of an answer is turned
//! into what a teacher would say and synthesized, one sentence after another, with the
//! audio streamed out as it arrives. Interrupting stops it at once.
//!
//! Speech is an output channel, not a tool: the runtime hands it each sentence as soon
//! as the output channel has cut it out of the reply (harness.md §1.1, item 2).

pub mod math;
mod tts;

pub use tts::Synthesizer;

use anyhow::Result;
use tokio::sync::Mutex;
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
/// reply; anything else (H-15's `read_aloud`) waits for the sentences already queued.
/// Waiting callers are served first come, first served, and audio of one text is never
/// mixed with another's.
#[derive(Debug)]
pub struct SpeechQueue {
    voice: Synthesizer,
    turn: Mutex<()>,
}

impl SpeechQueue {
    pub fn new(voice: Synthesizer) -> Self {
        Self {
            voice,
            turn: Mutex::new(()),
        }
    }

    pub fn synthesizer(&self) -> &Synthesizer {
        &self.voice
    }

    /// Waits for its turn, then speaks `text`, giving each piece of audio to `audio`.
    /// Returns when the audio has all been given out, or as soon as `cancel` fires;
    /// after that `audio` is not called again.
    pub async fn say(
        &self,
        text: &str,
        cancel: &CancellationToken,
        audio: impl FnMut(&[u8]),
    ) -> Result<Spoken> {
        if cancel.is_cancelled() {
            return Ok(Spoken::Cancelled);
        }
        let _turn = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Ok(Spoken::Cancelled),
            turn = self.turn.lock() => turn,
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Ok(Spoken::Cancelled),
            result = self.voice.speak(text, audio) => result.map(|()| Spoken::Done),
        }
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
