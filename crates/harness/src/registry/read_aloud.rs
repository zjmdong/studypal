//! `read_aloud` (harness.md §1.1 item 3, H-15): the model reads a text aloud on purpose,
//! such as a passage read slowly or words for dictation.
//!
//! Answers are spoken anyway by the speech channel; this tool is only for what the
//! student asked to hear. The text joins the speech queue after the sentences already
//! queued, so it never interrupts the answer, and stops when the turn is cancelled.
//! Sentences the answer writes after the call queue behind the text, so an
//! explanation that follows a reading is spoken once the reading ends, never over it.
//! A reading that fails in the background is reported to [`ReadAloud::on_failure`],
//! without the text. The tool is offered only where JSON mode and tools work in one
//! request ([`offered`]); elsewhere the request stays as 0.2.0 sent it.

use super::tool::{Permission, Tool, ToolContext, ToolResult, ToolSpec};
use crate::channels::speech::{Delivery, Language, Pace, SpeechQueue};
use crate::llm::catalog::Selection;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;

pub const NAME: &str = "read_aloud";

/// Most characters one call may read.
pub const MAX_CHARS: usize = 500;

const DESCRIPTION: &str = "朗读一段文字给学生听。\
只在学生明确要求听的时候用：要求朗读一段课文或句子、听写单词或句子、给出跟读示范。\
学生这样要求时必须调用它才会真的读出来；只在回答里说“我来读”，学生什么也听不到。\
不要用它朗读你的回答：回答本来就会被逐句朗读，再调用会让学生听两遍。\
text 会排在已经写出的回答后面读；调用之后写的回答，等 text 读完再接着朗读。\
所以学生要求先读再讲时，先调用它，再照常写讲解，讲解会在朗读之后读出来。\
text 只放要读的原文；需要“每个词读两遍”这类跟读安排时，可以写进 text（和原文用同一种语言）。\
回答里不要再写一遍要读的原文，否则学生会听两遍；听写时也不要在回答里写出要听写的内容。\
text 是要读的原文（不超过 500 字）；language 是 zh 或 en，不填按文本判断；\
pace 是 normal 或 slow，听写和跟读示范用 slow。工具只返回确认，不返回音频。";

/// Where the audio goes: the same output as the answer's sentences.
pub type AudioSink = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// The tool names a live-tutoring request may offer with this selection: `read_aloud`
/// only where JSON mode and tools work together (`json_with_tools`), otherwise none, so
/// the request has no tools and is the same as 0.2.0's.
pub fn offered(selection: &Selection) -> &'static [&'static str] {
    if selection.tools_with_json {
        &[NAME]
    } else {
        &[]
    }
}

/// The `read_aloud` tool, reading through the app's speech queue.
pub struct ReadAloud {
    spec: ToolSpec,
    speech: Arc<SpeechQueue>,
    audio: AudioSink,
    failed: Option<Failure>,
}

/// Told why a background reading failed (the error, never the text read).
pub type Failure = Arc<dyn Fn(&str) + Send + Sync>;

impl ReadAloud {
    /// Where a failed background reading is reported, for the diagnostics log: the
    /// tool has already returned, so no one would otherwise know why the student heard
    /// nothing. A cancelled reading is not a failure.
    pub fn on_failure(mut self, failed: Failure) -> ReadAloud {
        self.failed = Some(failed);
        self
    }

    pub fn new(speech: Arc<SpeechQueue>, audio: AudioSink) -> ReadAloud {
        let parameters = json!({
            "type": "object",
            "properties": {
                "text": {
                    "type": "string",
                    "description": "要朗读的原文",
                    "minLength": 1,
                    "maxLength": MAX_CHARS,
                    "pattern": "\\S"
                },
                "language": {
                    "type": "string",
                    "enum": ["zh", "en"],
                    "description": "朗读语言，不填按文本判断"
                },
                "pace": {
                    "type": "string",
                    "enum": ["normal", "slow"],
                    "description": "语速，默认 normal"
                }
            },
            "required": ["text"],
            "additionalProperties": false
        });
        ReadAloud {
            spec: ToolSpec::new(NAME, DESCRIPTION, parameters, Permission::Read),
            speech,
            audio,
            failed: None,
        }
    }
}

/// Chinese if the text has any Chinese character, otherwise English.
fn language_of(text: &str) -> Language {
    let chinese = text
        .chars()
        .any(|c| matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'));
    if chinese {
        Language::Chinese
    } else {
        Language::English
    }
}

#[async_trait]
impl Tool for ReadAloud {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, ctx: &ToolContext, args: Value) -> ToolResult {
        // The executor has checked the arguments against the schema.
        let text = args["text"].as_str().unwrap_or_default().trim().to_owned();
        let language = match args["language"].as_str() {
            Some("en") => Language::English,
            Some(_) => Language::Chinese,
            None => language_of(&text),
        };
        let slow = args["pace"].as_str() == Some("slow");
        let slowed = slow && self.speech.synthesizer().can_slow_down().unwrap_or(false);
        let delivery = Delivery {
            pace: if slowed { Pace::Slow } else { Pace::Normal },
            language: Some(language),
        };
        // The place in line is taken now, before the tool returns, so the text follows
        // exactly the sentences queued so far. Reading then goes on in the background:
        // a slow passage can take minutes, longer than a tool round may wait.
        let ticket = self.speech.ticket();
        let (speech, audio, cancel) = (self.speech.clone(), self.audio.clone(), ctx.cancel.clone());
        let failed = self.failed.clone();
        let spoken = text.clone();
        tokio::spawn(async move {
            let result = speech
                .say_at(ticket, &spoken, delivery, &cancel, |chunk| audio(chunk))
                .await;
            if let (Err(error), Some(failed)) = (result, failed) {
                failed(&error.to_string());
            }
        });
        let count = text.chars().filter(|c| !c.is_whitespace()).count();
        let mut content = format!("已排队朗读 {count} 字");
        if slowed {
            content.push_str("（慢速）");
        } else if slow {
            content.push_str("。当前语音服务不支持调节语速，按正常语速朗读");
        }
        ToolResult::ok(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_follows_the_text() {
        assert_eq!(language_of("床前明月光"), Language::Chinese);
        assert_eq!(language_of("apple, banana"), Language::English);
        assert_eq!(language_of("spell 苹果"), Language::Chinese);
    }
}
