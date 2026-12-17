//! The output channel (harness.md §6.4): turns the model's streamed reply into whole
//! sentences as soon as each one is complete, and lays the captions out.
//!
//! The reply format is the sentence JSON of 0.2.0:
//! `{"sentences":[{"display":"…","speech":"…"}]}`. Models get LaTeX backslashes wrong
//! inside JSON strings, so the text is repaired before it is parsed ([`repair`], [`tidy`]).
//! A reply cut off at the length limit keeps the sentences already shown and ends with a
//! notice instead of failing. Every rule and message here is the one 0.2.0 used.

mod repair;

pub use repair::{repair, tidy};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

/// One sentence of a reply: the caption and what is said aloud.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Line {
    pub display: String,
    pub speech: String,
}

impl Line {
    /// Folds LaTeX that was escaped twice back to single backslashes.
    pub fn tidy(self) -> Self {
        Self {
            display: tidy(&self.display),
            speech: tidy(&self.speech),
        }
    }

    fn check(&self) -> Result<()> {
        ensure!(
            !self.speech.trim().is_empty() && !self.display.trim().is_empty(),
            "模型返回空句"
        );
        Ok(())
    }
}

#[derive(Deserialize)]
struct Answer {
    sentences: Vec<Line>,
}

/// How the model's reply stream ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplyEnd {
    /// The stream ended properly (`[DONE]`), not with a dropped connection.
    pub complete: bool,
    /// The model stopped at the output length limit.
    pub cut: bool,
}

/// What the agent loop hands the model's reply text to, piece by piece (harness.md §8).
///
/// Items found before an error are still appended to `out`: they were complete and
/// shown before the reply failed, as in 0.2.0.
///
/// H-08 (the agent loop) is not merged yet; this is the smallest interface the output
/// channel needs, to be aligned with the loop's when both are in.
pub trait ReplyProcessor: Send {
    type Item;
    /// A new piece of reply text arrived.
    fn push(&mut self, text: &str, out: &mut Vec<Self::Item>) -> Result<()>;
    /// The reply stream ended.
    fn finish(&mut self, end: ReplyEnd, out: &mut Vec<Self::Item>) -> Result<()>;
}

/// The reply processor for the `Sentences` output mode: whole sentences of the sentence
/// JSON, each as soon as it is complete.
#[derive(Debug)]
pub struct Sentences {
    pending: String,
    count: usize,
    chinese: bool,
    cut_off: bool,
}

impl Sentences {
    /// `chinese`: whether the question was asked in Chinese, which picks the language of
    /// the notice after a cut-off reply.
    pub fn new(chinese: bool) -> Self {
        Self {
            pending: String::new(),
            count: 0,
            chinese,
            cut_off: false,
        }
    }

    /// Sentences given out so far.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Whether the reply was cut off mid-sentence at the length limit.
    pub fn cut_off(&self) -> bool {
        self.cut_off
    }

    /// The raw reply text so far.
    pub fn text(&self) -> &str {
        &self.pending
    }
}

/// The last line of a reply that hit the length limit mid-sentence.
pub fn cut_off_notice(chinese: bool) -> &'static str {
    if chinese {
        "回答太长，后面的内容没有说完。需要的话可以让我接着讲。"
    } else {
        "The answer was too long and got cut off. Ask me to continue if you need the rest."
    }
}

impl ReplyProcessor for Sentences {
    type Item = Line;

    fn push(&mut self, text: &str, out: &mut Vec<Line>) -> Result<()> {
        self.pending.push_str(text);
        // A sentence can only have ended where an object closed.
        if text.contains('}') {
            let repaired = repair(&self.pending);
            for line in complete_sentences(&repaired).into_iter().skip(self.count) {
                line.check()?;
                out.push(line);
                self.count += 1;
            }
        }
        Ok(())
    }

    fn finish(&mut self, end: ReplyEnd, out: &mut Vec<Line>) -> Result<()> {
        ensure!(end.complete, "回答连接提前结束，请重试");
        let parsed = serde_json::from_str::<Answer>(json_object(&repair(&self.pending)));
        if end.cut && parsed.is_err() {
            // Cut off mid-sentence: keep what was shown and say so.
            self.cut_off = true;
            ensure!(
                self.count > 0,
                "回答太长，超出了单次回答的长度上限，请把问题拆开问"
            );
            let notice = cut_off_notice(self.chinese);
            out.push(Line {
                display: notice.into(),
                speech: notice.into(),
            });
            return Ok(());
        }
        let answer = parsed.context("模型未返回完整的字幕与朗读稿")?;
        ensure!(!answer.sentences.is_empty(), "模型返回了空回答");
        for line in answer
            .sentences
            .into_iter()
            .skip(self.count)
            .map(Line::tidy)
        {
            line.check()?;
            out.push(line);
            self.count += 1;
        }
        Ok(())
    }
}

/// The JSON object in a reply. Without JSON mode some models put it in a Markdown code
/// block or add a word before it.
pub(crate) fn json_object(reply: &str) -> &str {
    match (reply.find('{'), reply.rfind('}')) {
        (Some(start), Some(end)) if start < end => &reply[start..=end],
        _ => reply,
    }
}

/// The sentences that are complete in a partial (repaired) reply.
pub fn complete_sentences(partial: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let Some((_, suffix)) = partial.split_once("\"sentences\"") else {
        return lines;
    };
    let Some(mut remaining) = suffix
        .trim_start()
        .strip_prefix(':')
        .and_then(|s| s.trim_start().strip_prefix('['))
    else {
        return lines;
    };
    loop {
        let mut stream = serde_json::Deserializer::from_str(remaining).into_iter::<Line>();
        let Some(Ok(line)) = stream.next() else {
            break;
        };
        lines.push(line.tidy());
        let Some(next) = remaining[stream.byte_offset()..]
            .trim_start()
            .strip_prefix(',')
        else {
            break;
        };
        remaining = next;
    }
    lines
}

/// Whether a caption is a Markdown block (heading, list, table, quote or display
/// formula) that needs blank lines around it instead of running on after the last one.
pub fn is_block(display: &str) -> bool {
    let text = display.trim_start();
    let numbered = text.find(['.', ')']).is_some_and(|at| {
        at > 0
            && at <= 3
            && text[..at].chars().all(|c| c.is_ascii_digit())
            && text[at + 1..].starts_with(' ')
    });
    numbered
        || text.contains('\n')
        || ["#", "|", "- ", "* ", "+ ", "> ", "$$", "\\["]
            .iter()
            .any(|p| text.starts_with(p))
}

/// Lays the sentences of one answer out as captions: Markdown blocks get a paragraph
/// of their own, English sentences are joined with a space.
#[derive(Debug, Default)]
pub struct Captions {
    answer: String,
    after_block: bool,
}

impl Captions {
    pub fn new() -> Self {
        Self::default()
    }

    /// The caption for the next sentence: its text with the separator before it.
    pub fn caption(&mut self, display: &str) -> String {
        let block = is_block(display);
        let separator = if self.answer.is_empty() {
            ""
        } else if block || self.after_block {
            "\n\n"
        } else if self.answer.ends_with(['.', '!', '?'])
            && display.starts_with(|c: char| c.is_ascii_alphabetic())
        {
            " "
        } else {
            ""
        };
        self.after_block = block;
        let caption = format!("{separator}{display}");
        self.answer.push_str(&caption);
        caption
    }

    /// The whole answer so far, as the student sees it.
    pub fn text(&self) -> &str {
        &self.answer
    }

    pub fn into_text(self) -> String {
        self.answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_blocks_get_their_own_paragraph() {
        for block in [
            "### 思路",
            "| 量 | 值 |\n|---|---|",
            "- 先通分",
            "1. 移项",
            "$$x=1$$",
            "> 注意",
        ] {
            assert!(is_block(block), "{block}");
        }
        for line in [
            "**结论**：对。",
            "2x+1=5，所以 x=2。",
            "10.5 是对的。",
            "*斜体*",
        ] {
            assert!(!is_block(line), "{line}");
        }
    }

    #[test]
    fn stream_only_complete_sentences() {
        let partial =
            r#"{"sentences":[{"display":"区间 [0,1]","speech":"从零到一"}, {"display":"下一句","#;
        let lines = complete_sentences(partial);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].display, "区间 [0,1]");
        assert_eq!(
            complete_sentences(&format!(r#"{partial}"speech":"下一句"}}]}}"#)).len(),
            2
        );
        assert!(complete_sentences(r#"{"sentences":[{"display":"a"}]}"#).is_empty());
    }

    #[test]
    fn a_fenced_reply_is_read_like_a_bare_one() {
        let bare = r#"{"sentences":[{"display":"好。","speech":"好。"}]}"#;
        for reply in [
            bare.to_owned(),
            format!("```json\n{bare}\n```"),
            format!("\n{bare}\n"),
        ] {
            let (mut parser, mut lines) = (Sentences::new(true), Vec::new());
            parser.push(&reply, &mut lines).unwrap();
            let end = ReplyEnd {
                complete: true,
                cut: false,
            };
            parser.finish(end, &mut lines).unwrap();
            assert_eq!(lines.len(), 1, "{reply}");
        }
        assert_eq!(json_object("没有 JSON"), "没有 JSON");
    }

    #[test]
    fn captions_separate_blocks_and_english_sentences() {
        let mut c = Captions::new();
        assert_eq!(c.caption("Good."), "Good.");
        assert_eq!(c.caption("Next"), " Next");
        assert_eq!(c.caption("- item"), "\n\n- item");
        assert_eq!(c.caption("after"), "\n\nafter");
        assert_eq!(c.caption("接着"), "接着");
        assert_eq!(c.text(), "Good. Next\n\n- item\n\nafter接着");
    }
}
