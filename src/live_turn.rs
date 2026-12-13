//! Live questions through the harness (H-14b): a spoken question goes through the listen
//! channel, then like a typed one through the scene and the turn runner, with the events
//! the live page has always received (see `tutor_turn`).
//!
//! | Step | Events |
//! |---|---|
//! | spoken: transcribing | `stage` "正在转写", `transcript` `{text, ms}` |
//! | spoken: only the wake word, or StudyPal's own answer heard back | `empty` |
//! | answering | `stage` "正在思考", `answer`, `audio` (as for text questions) |
//!
//! `ms` counts from the end of the spoken question (`endpoint_ms` on), or from the
//! start of the reply for a typed one, as in 0.2.0. The session sends `complete` or
//! `error` with the turn's number while the database owns conversation history.

use crate::cloud::{Cloud, Scene};
use crate::tutor_turn::{self, Notify, TutorTurn, Voice};
use serde_json::json;
use std::sync::Arc;
use std::time::Instant;
use studypal_harness::agent::context::AnsweredTurn;
use studypal_harness::agent::devlog::Recorder;
use studypal_harness::agent::events::TurnStatus;
use studypal_harness::channels::listen;
use studypal_harness::registry::capability::Kind;
use tokio_util::sync::CancellationToken;

/// What a live question is answered with.
pub struct Live<'a> {
    pub cloud: &'a Cloud,
    /// The session, for the developer panel and the turn runner.
    pub conversation: &'a str,
    pub scene: &'a Scene,
    pub history: &'a [AnsweredTurn],
    pub voice: Option<Voice>,
    pub notify: Notify,
    pub recorder: Option<Arc<Recorder>>,
    /// This turn's own token: a new question, an interruption or the end of the session
    /// cancels it, which also stops a passage being read aloud.
    pub cancel: &'a CancellationToken,
}

/// An answered question for the history, or `None` when there was nothing to answer
/// or the turn was cancelled. `Err` is the message to show.
pub type Outcome = Result<Option<AnsweredTurn>, String>;

async fn reply(live: Live<'_>, question: &str, started: Instant, offset_ms: u64) -> Outcome {
    let input = TutorTurn {
        options: live.cloud.options(),
        kind: Kind::Live,
        conversation: live.conversation,
        question,
        scene: live.scene,
        history: live.history,
        voice: live.voice,
        started,
        offset_ms,
    };
    let answered =
        tutor_turn::answer(live.cloud, input, live.notify, live.recorder, live.cancel).await?;
    Ok((answered.status == TurnStatus::Completed)
        .then(|| AnsweredTurn::from_scene(0, question.to_owned(), answered.answer, live.scene)))
}

/// A typed question: the session has already shown it.
pub async fn typed(live: Live<'_>, question: &str) -> Outcome {
    reply(live, question, Instant::now(), 0).await
}

/// A spoken question: transcribed, checked for something to answer, then answered.
pub async fn spoken(live: Live<'_>, wav: Vec<u8>, endpoint_ms: u64) -> Outcome {
    let clock = Instant::now();
    let elapsed = || endpoint_ms + clock.elapsed().as_millis() as u64;
    (live.notify)("stage", json!({"text": "正在转写"}));
    let transcribed = tokio::select! {
        biased;
        _ = live.cancel.cancelled() => return Ok(None),
        result = live.cloud.transcribe(wav) => result,
    };
    let transcript = transcribed.map_err(|e| {
        crate::diag!(
            "cloud",
            "transcription failed after {} ms: {e:#}",
            clock.elapsed().as_millis()
        );
        format!("{e:#}")
    })?;
    crate::diag!(
        "cloud",
        "transcribed in {} ms ({} characters)",
        clock.elapsed().as_millis(),
        transcript.chars().count()
    );
    (live.notify)("transcript", json!({"text": transcript, "ms": elapsed()}));
    let last_answer = live.history.last().map_or("", |t| t.answer.as_str());
    let wake_words = &live.cloud.options().wake_words;
    let Some(question) = listen::question(&transcript, wake_words, last_answer) else {
        crate::diag!("cloud", "nothing to answer (empty or echo)");
        (live.notify)("empty", json!({}));
        return Ok(None);
    };
    let question = question.to_owned();
    reply(live, &question, clock, endpoint_ms).await
}

#[cfg(test)]
mod tests;
