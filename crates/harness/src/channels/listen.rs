//! The listen channel (harness.md §6.4): what the student said becomes the question.
//!
//! The recording is transcribed by the configured service, the wake word is taken off
//! either end, and nothing is answered when there is nothing left or when the
//! microphone only picked up StudyPal's own last answer. Every rule here is 0.2.0's.

use crate::channels::endpoint::{checked, Endpoint, Provider};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::multipart;
use serde_json::{json, Value};

/// Transcribes recordings with one configured service.
#[derive(Clone, Debug)]
pub struct Transcriber {
    http: reqwest::Client,
    endpoint: Endpoint,
}

impl Transcriber {
    /// Nothing is checked until the first recording, so a bad setting fails where it
    /// did in 0.2.0.
    pub fn new(http: reqwest::Client, endpoint: Endpoint) -> Self {
        Self { http, endpoint }
    }

    /// The text of a WAV recording, trimmed.
    pub async fn transcribe(&self, wav: Vec<u8>) -> Result<String> {
        let ep = &self.endpoint;
        let provider = ep.provider()?;
        let path = match provider {
            Provider::Bailian => "chat/completions",
            Provider::Deepseek => "v1/tools/asr",
            Provider::Doubao => "api/v3/auc/bigmodel/recognize/flash",
            _ => "audio/transcriptions",
        };
        let req = ep.post_path(&self.http, provider, path)?;
        let (req, pointer) = match provider {
            Provider::Bailian => {
                let audio = format!("data:audio/wav;base64,{}", STANDARD.encode(wav));
                let body = json!({
                    "model": ep.model,
                    "stream": false,
                    "messages": [{"role": "user", "content": [
                        {"type": "input_audio", "input_audio": {"data": audio}}
                    ]}]
                });
                (req.json(&body), "/choices/0/message/content")
            }
            Provider::Doubao => (
                req.header("X-Api-Request-Id", uuid::Uuid::new_v4().to_string())
                    .header("X-Api-Sequence", "-1")
                    .header("X-Api-Resource-Id", &ep.model)
                    .json(&json!({
                        "user": {"uid": "studypal"},
                        "audio": {"data": STANDARD.encode(wav)},
                        "request": {"model_name": "bigmodel"}
                    })),
                "/result/text",
            ),
            _ => {
                let file = multipart::Part::bytes(wav)
                    .file_name("question.wav")
                    .mime_str("audio/wav")?;
                let mut form = multipart::Form::new().part("file", file);
                if provider != Provider::Deepseek {
                    form = form.text("model", ep.model.clone());
                }
                (req.multipart(form), "/text")
            }
        };
        let res = checked(req, "语音识别").await?;
        if provider == Provider::Doubao {
            let code = res
                .headers()
                .get("X-Api-Status-Code")
                .and_then(|s| s.to_str().ok())
                .context("豆包识别响应缺少状态码")?;
            ensure!(code == "20000000", "豆包语音识别失败（{code}）");
        }
        let body: Value = res.json().await?;
        Ok(body
            .pointer(pointer)
            .and_then(Value::as_str)
            .context("语音识别响应缺少文本字段")?
            .trim()
            .to_owned())
    }
}

/// The question in a transcript, or `None` when there is nothing to answer: only the
/// wake word, or StudyPal's own `last_answer` picked up by the microphone.
pub fn question<'a>(
    transcript: &'a str,
    wake_words: &[String],
    last_answer: &str,
) -> Option<&'a str> {
    let question = strip_wake(transcript, wake_words);
    (!question.is_empty() && !echoes(question, last_answer)).then_some(question)
}

fn letters(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether a transcript is StudyPal's own previous reply picked up by the microphone.
pub fn echoes(question: &str, answer: &str) -> bool {
    let (q, a) = (letters(question), letters(answer));
    if q.len() < 6 || a.is_empty() {
        return false;
    }
    let pairs: std::collections::HashSet<_> = a.windows(2).collect();
    let found = q.windows(2).filter(|w| pairs.contains(w)).count();
    // Transcription changes some words ("3" heard as "三"), so most, not all, must match.
    found * 10 >= (q.len() - 1) * 6
}

/// Takes the wake word (the longest that fits) off the start and the end, with the
/// punctuation around it.
pub fn strip_wake<'a>(text: &'a str, names: &[String]) -> &'a str {
    let trim = |c: char| c.is_whitespace() || "，。！？、,.!?：:".contains(c);
    let mut q = text.trim_matches(trim);
    if let Some(name) = names
        .iter()
        .filter(|s| !s.is_empty())
        .filter(|name| {
            q.get(..name.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(name))
                && !(name.is_ascii()
                    && q.as_bytes()
                        .get(name.len())
                        .is_some_and(u8::is_ascii_alphabetic))
        })
        .max_by_key(|s| s.len())
    {
        q = q[name.len()..].trim_matches(trim);
    }
    // A question can also end with the name: "这一步怎么来的，小派？"
    if let Some(name) = names
        .iter()
        .filter(|s| !s.is_empty() && q.len() > s.len())
        .filter(|name| {
            let cut = q.len() - name.len();
            q.is_char_boundary(cut)
                && q[cut..].eq_ignore_ascii_case(name)
                && !(name.is_ascii() && q.as_bytes()[cut - 1].is_ascii_alphabetic())
        })
        .max_by_key(|s| s.len())
    {
        q = q[..q.len() - name.len()].trim_matches(trim);
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_voice_is_not_a_question() {
        let answer = "小派觉得这一步要先移项，把 3 移到右边。";
        assert!(echoes("小派觉得这一步要先移项", answer));
        assert!(echoes("这一步要先移像，把三移到右边", answer));
        assert!(!echoes("为什么要先移项呢，我没听懂", answer));
        assert!(!echoes("移项", answer));
    }

    #[test]
    fn remove_wake_at_either_end() {
        let names = ["小派", "Hey Pal", "小派同学", "Hi"].map(str::to_owned);
        assert_eq!(strip_wake("小派同学，这一步？", &names), "这一步");
        assert_eq!(strip_wake("History?", &names), "History");
        assert_eq!(strip_wake("Hey pal, why?", &names), "why");
        assert_eq!(strip_wake("小派！", &names), "");
        assert_eq!(strip_wake("为什么？", &names), "为什么");
        assert_eq!(
            strip_wake("这一步怎么来的，小派？", &names),
            "这一步怎么来的"
        );
        assert_eq!(
            strip_wake("Why is this true, hey pal?", &names),
            "Why is this true"
        );
        assert_eq!(strip_wake("Is it Yeti", &names), "Is it Yeti");
        assert_eq!(strip_wake("小派讲的小派", &names), "讲的");
    }

    #[test]
    fn nothing_is_answered_for_a_bare_wake_word_or_an_echo() {
        let names = ["小派".to_owned()];
        let answer = "小派觉得这一步要先移项，把 3 移到右边。";
        assert_eq!(question("小派，为什么？", &names, answer), Some("为什么"));
        assert_eq!(question("小派！", &names, answer), None);
        assert_eq!(
            question("这一步要先移项，把三移到右边", &names, answer),
            None
        );
        assert_eq!(
            question("这一步要先移项，把三移到右边", &names, ""),
            Some("这一步要先移项，把三移到右边")
        );
    }
}
