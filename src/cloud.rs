#[cfg(test)]
mod baseline;
mod speech;
use crate::options::{Options, Service};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use reqwest::{Client, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_TUTOR: &str = include_str!("tutors/auto.txt");
/// Built-in tutor profiles. The first chooses among the others' styles by itself.
pub const TUTORS: [(&str, &str); 6] = [
    ("小派老师", DEFAULT_TUTOR),
    ("仅提示", include_str!("tutors/hints.txt")),
    ("仅找错", include_str!("tutors/mistakes.txt")),
    ("给答案", include_str!("tutors/answer.txt")),
    ("教学", include_str!("tutors/teach.txt")),
    ("复习", include_str!("tutors/review.txt")),
];
/// The default prompt before tutor profiles, as stored in older settings.
pub const LEGACY_TUTOR: &str = include_str!("tutors/legacy.txt");

pub fn speech_token(enabled: bool) -> CancellationToken {
    let token = CancellationToken::new();
    if !enabled {
        token.cancel();
    }
    token
}
const OUTPUT_FORMAT: &str = r#"回答简洁，通常一至三句，不说空话；只有讲解、对比、总结或复习时才写长一些，也尽量不超过十个短条目。输出单个 JSON 对象，格式为 {"sentences":[{"display":"一句字幕","speech":"这句的口播稿"}]}。每个完整短句或一个块放在一个对象内。display 用 Markdown 排版：关键结论用 **加粗**，最需要记住的一处用 ==高亮==（高亮里不放公式），内容较多时用“### 小标题”分段，并列要点用列表，对比用表格；一张表格或一个列表整体放在同一个 display 中，块与块之间分成不同对象，短回答不要加标题。数学和物理公式用 $...$ 或 $$...$$ 的 LaTeX，化学反应用 $\ce{...}$；在 JSON 字符串中正确转义反斜杠，speech 是相同内容的课堂口语，不念 Markdown 符号，表格和列表只念出要点。sin²(2x) 念“sin方2x”，8sin²(2x) 念“八倍sin方2x”，sin(x²) 念“sin括号x方”，cos(4x) 念“cos 4x”。保留数学含义和必要括号，不把公式展开念成定义。每个公式中的等号、乘除和导数都要写入口播稿。"#;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Attachment {
    pub name: String,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub text: String,
}

pub fn validate_attachments(items: &[Attachment]) -> Result<()> {
    ensure!(items.len() <= 6, "每条消息最多添加 6 个附件");
    let mut images = 0;
    let mut size = 0;
    for item in items {
        ensure!(
            item.name.chars().count() <= 255 && item.text.chars().count() <= 40000,
            "附件名称或文本过长"
        );
        ensure!(
            !item.images.is_empty() || !item.text.trim().is_empty(),
            "附件为空"
        );
        for url in &item.images {
            ensure!(
                [
                    "data:image/jpeg;base64,",
                    "data:image/png;base64,",
                    "data:image/webp;base64,"
                ]
                .iter()
                .any(|p| url.starts_with(p)),
                "图片格式无效"
            );
            images += 1;
            size += url.len();
        }
    }
    ensure!(
        images <= 12 && size <= 20 * 1024 * 1024,
        "图片总量过大，请减少附件"
    );
    Ok(())
}

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct Scene {
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub page: Option<String>,
    pub roi: Option<String>,
    pub page_id: u64,
    #[serde(default)]
    pub example: bool,
}

/// The third field is optional for clients with legacy text-only histories.
#[derive(Clone, Deserialize)]
pub struct Previous(
    pub String,
    pub String,
    #[serde(default)] pub Vec<Attachment>,
);

impl Previous {
    pub fn with_scene(question: String, answer: String, scene: &Scene) -> Self {
        let mut files = Vec::new();
        for (name, image) in [("本轮纸面", &scene.page), ("指尖局部", &scene.roi)] {
            if let Some(url) = image {
                files.push(Attachment {
                    name: name.into(),
                    images: vec![url.clone()],
                    text: String::new(),
                });
            }
        }
        files.extend(scene.attachments.iter().cloned());
        Self(question, answer, files)
    }
}

/// Earlier questions a live session sends with each new one.
pub const LIVE_TURNS: usize = 5;
/// Earlier questions a text chat sends with each new one.
pub const TEXT_TURNS: usize = 10;

/// The part of a text chat's history sent with the next question.
pub fn text_history(history: &[Previous]) -> &[Previous] {
    &history[history.len().saturating_sub(TEXT_TURNS)..]
}

/// The history a live session sends: the last few answered questions on the current
/// page. Only the newest question with pictures keeps them.
#[derive(Clone, Default)]
pub struct LiveHistory {
    pairs: Vec<Previous>,
    page_id: u64,
}

impl LiveHistory {
    pub fn new(mut pairs: Vec<Previous>) -> Self {
        pairs.drain(..pairs.len().saturating_sub(LIVE_TURNS));
        Self { pairs, page_id: 0 }
    }

    /// A question arrived about this page. Turning to another page starts afresh.
    pub fn turn_page(&mut self, page_id: u64) {
        if self.page_id != 0 && page_id != 0 && self.page_id != page_id {
            self.pairs.clear();
        }
        self.page_id = page_id;
    }

    /// A question was answered.
    pub fn push(&mut self, pair: Previous) {
        if !pair.2.is_empty() {
            for old in &mut self.pairs {
                old.2.clear();
            }
        }
        self.pairs.push(pair);
        if self.pairs.len() > LIVE_TURNS {
            self.pairs.remove(0);
        }
    }

    pub fn pairs(&self) -> &[Previous] {
        &self.pairs
    }
}

fn append_files(parts: &mut Vec<Value>, files: &[Attachment]) {
    for item in files {
        parts.push(json!({"type":"text","text":format!("学生附件《{}》\n{}",item.name,item.text)}));
        for url in &item.images {
            parts.push(json!({"type":"image_url","image_url":{"url":url}}));
        }
    }
}

#[derive(Clone, Deserialize)]
pub struct Line {
    pub display: String,
    pub speech: String,
}
impl Line {
    fn tidy(self) -> Self {
        Self {
            display: crate::reply_json::tidy(&self.display),
            speech: crate::reply_json::tidy(&self.speech),
        }
    }
}

#[derive(Deserialize)]
struct Answer {
    sentences: Vec<Line>,
}

#[derive(Clone)]
pub struct Cloud {
    http: Client,
    key: String,
    options: Options,
}

pub fn system_instruction(options: &Options) -> String {
    let prompt = options.system_prompt.trim();
    let tutor = if prompt.is_empty() {
        DEFAULT_TUTOR.trim()
    } else {
        prompt
    };
    let mut result = tutor.to_string();
    let wake: Vec<_> = options
        .wake_words
        .iter()
        .filter(|w| !w.trim().is_empty())
        .collect();
    if !wake.is_empty() {
        let list = wake
            .iter()
            .map(|w| format!("“{w}”"))
            .collect::<Vec<_>>()
            .join("、");
        result.push_str(&format!(
            "\n\n{list} 是唤醒词，回答的字幕和口播稿里都不要出现，称呼自己时用“我”。"
        ));
    }
    if !options.preferences.trim().is_empty() {
        result.push_str("\n\n学生的学习偏好\n");
        result.push_str(options.preferences.trim());
    }
    format!("{result}\n\n{OUTPUT_FORMAT}")
}

fn clean_key(value: &str) -> Option<String> {
    let key = value
        .trim()
        .trim_start_matches('\u{feff}')
        .trim_matches(['"', '\'']);
    (!key.is_empty() && !key.contains(char::is_whitespace)).then(|| key.to_owned())
}

pub(crate) fn deepseek_key() -> Option<String> {
    let key = std::env::var("DEEPSEEK_API_KEY")
        .ok()
        .as_deref()
        .and_then(clean_key);
    #[cfg(debug_assertions)]
    let key = key.or_else(|| development_key(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))));
    key
}

#[cfg(debug_assertions)]
fn development_key(root: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(root.join(".env.local"))
        .ok()
        .and_then(|contents| {
            contents
                .trim_start_matches('\u{feff}')
                .lines()
                .filter_map(|s| s.trim().split_once('='))
                .find(|(name, _)| name.trim() == "DEEPSEEK_API_KEY")
                .and_then(|(_, value)| clean_key(value))
        })
        .or_else(|| {
            std::fs::read_to_string(root.join("API_KEY.txt"))
                .ok()
                .as_deref()
                .and_then(clean_key)
        })
}

async fn checked(req: RequestBuilder, stage: &str) -> Result<Response> {
    let res = req
        .send()
        .await
        .with_context(|| format!("{stage}连接失败"))?;
    ensure!(
        res.status().is_success(),
        "{stage}返回 HTTP {}",
        res.status().as_u16()
    );
    Ok(res)
}

/// Room for a long reply: every sentence is written twice, as text and as speech.
/// Only a ceiling: the model stops when its answer is done. 8192 is the most that
/// common OpenAI-compatible services accept; one that allows less is retried with
/// its own default.
const ANSWER_TOKENS: u32 = 8192;
/// A long streamed reply outlasts the client's usual timeout; a silent stream does not.
const ANSWER_TIME: Duration = Duration::from_secs(300);

/// Whether the question is written in Chinese, which sets the language of the reply.
fn asks_in_chinese(question: &str) -> bool {
    question
        .chars()
        .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}

/// The body of the chat request for one question, exactly as it is sent.
pub fn chat_request(
    options: &Options,
    question: &str,
    scene: &Scene,
    history: &[Previous],
) -> Result<Value> {
    let mut messages = vec![json!({"role":"system","content":system_instruction(options)})];
    let latest_files = history.iter().rposition(|pair| !pair.2.is_empty());
    for (index, Previous(q, a, files)) in history.iter().enumerate() {
        if Some(index) == latest_files {
            let mut content = vec![json!({"type":"text","text":q})];
            append_files(&mut content, files);
            messages.push(json!({"role":"user","content":content}));
        } else {
            messages.push(json!({"role":"user","content":q}));
        }
        let prior = json!({"sentences":[{"display":a,"speech":a}]}).to_string();
        messages.push(json!({"role":"assistant", "content":prior}));
    }
    let context = match (&scene.page, &scene.roi) {
        _ if scene.example => "正在看应用内示例题面：3(x + 2) = 15，下一行是 3x + 6 = 15。",
        (_, Some(_)) => "有整页及指尖局部。",
        (Some(_), _) => "只有整页，当前未定位到指尖。",
        _ if scene.attachments.iter().any(|file| !file.images.is_empty()) => {
            "学生附上了题图，请结合图中的标记和学生的问题讲解。"
        }
        _ => "当前没有可用纸面图像。",
    };
    let language = if asks_in_chinese(question) {
        "本轮使用中文作答。"
    } else {
        "Answer this question in English, including display and speech."
    };
    let mut parts =
        vec![json!({"type":"text","text":format!("{language}\n{context}\n学生问：{question}")})];
    for url in [scene.page.as_ref(), scene.roi.as_ref()]
        .into_iter()
        .flatten()
    {
        parts.push(json!({"type":"image_url","image_url":{"url":url}}));
    }
    validate_attachments(&scene.attachments)?;
    append_files(&mut parts, &scene.attachments);
    messages.push(json!({"role":"user","content":parts}));
    let ep = &options.apis.chat;
    let model = if ep.model.is_empty() {
        "deepseek-flash"
    } else {
        &ep.model
    };
    let mut body = json!({"model":model,"messages":messages,
                      "response_format":{"type":"json_object"},"max_tokens":ANSWER_TOKENS,"stream":true});
    if ep.official()? {
        body["thinking"] = json!({"type":"disabled"});
    }
    Ok(body)
}

impl Cloud {
    pub fn new(mut options: Options) -> Result<Self> {
        for (name, ep) in [
            ("chat", &mut options.apis.chat),
            ("asr", &mut options.apis.asr),
            ("tts", &mut options.apis.tts),
        ] {
            if ep.key.is_empty() {
                ep.key = crate::credentials::get(name, ep)?.unwrap_or_default();
            }
        }
        Ok(Self {
            key: deepseek_key().unwrap_or_default(),
            options,
            http: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(50))
                .read_timeout(Duration::from_secs(30))
                .build()?,
        })
    }

    fn post(&self, service: Service) -> Result<RequestBuilder> {
        let ep = match service {
            Service::Chat => &self.options.apis.chat,
            Service::Asr => &self.options.apis.asr,
            Service::Tts => &self.options.apis.tts,
        };
        ep.request(&self.http, &self.key, service)
    }

    async fn answer(
        &self,
        question: &str,
        scene: &Scene,
        history: &[Previous],
        tx: mpsc::Sender<Line>,
    ) -> Result<()> {
        let mut body = chat_request(&self.options, question, scene, history)?;
        let chinese = asks_in_chinese(question);
        let send = |body: &Value| -> Result<_> {
            Ok(self
                .post(Service::Chat)?
                .timeout(ANSWER_TIME)
                .json(body)
                .send())
        };
        let mut res = send(&body)?.await.context("看题答疑连接失败")?;
        if res.status() == reqwest::StatusCode::BAD_REQUEST {
            // A service with a lower output limit rejects the ceiling: use its default.
            let reason = res.text().await.unwrap_or_default();
            ensure!(reason.contains("token"), "看题答疑返回 HTTP 400");
            crate::diag!(
                "cloud",
                "output limit rejected; retrying with the service default"
            );
            body.as_object_mut().map(|b| b.remove("max_tokens"));
            res = send(&body)?.await.context("看题答疑连接失败")?;
        }
        ensure!(
            res.status().is_success(),
            "看题答疑返回 HTTP {}",
            res.status().as_u16()
        );
        let mut stream = res.bytes_stream().eventsource();
        let mut pending = String::new();
        let mut done = false;
        let mut count = 0;
        let mut cut = false;
        while let Some(event) = stream.next().await {
            let data = event?.data;
            if data == "[DONE]" {
                done = true;
                break;
            }
            let delta: Value = serde_json::from_str(&data)?;
            ensure!(delta.get("error").is_none(), "看题服务中断了本轮回答");
            cut |= delta["choices"][0]["finish_reason"] == "length";
            if let Some(token) = delta["choices"][0]["delta"]["content"].as_str() {
                pending.push_str(token);
                if token.contains('}') {
                    let repaired = crate::reply_json::repair(&pending);
                    for line in complete_sentences(&repaired).into_iter().skip(count) {
                        ensure!(
                            !line.speech.trim().is_empty() && !line.display.trim().is_empty(),
                            "模型返回空句"
                        );
                        tx.send(line).await?;
                        count += 1;
                    }
                }
            }
        }
        ensure!(done, "回答连接提前结束，请重试");
        let parsed = serde_json::from_str::<Answer>(&crate::reply_json::repair(&pending));
        if cut && parsed.is_err() {
            // The reply hit the length limit mid-sentence: keep what was shown and say so.
            crate::diag!(
                "cloud",
                "reply cut off at the length limit after {count} sentences"
            );
            ensure!(
                count > 0,
                "回答太长，超出了单次回答的长度上限，请把问题拆开问"
            );
            let notice = if chinese {
                "回答太长，后面的内容没有说完。需要的话可以让我接着讲。"
            } else {
                "The answer was too long and got cut off. Ask me to continue if you need the rest."
            };
            let line = Line {
                display: notice.into(),
                speech: notice.into(),
            };
            tx.send(line).await?;
            return Ok(());
        }
        let answer = parsed.context("模型未返回完整的字幕与朗读稿")?;
        ensure!(!answer.sentences.is_empty(), "模型返回了空回答");
        for line in answer.sentences.into_iter().skip(count).map(Line::tidy) {
            ensure!(
                !line.speech.trim().is_empty() && !line.display.trim().is_empty(),
                "模型返回空句"
            );
            tx.send(line).await?;
        }
        Ok(())
    }

    pub async fn check(&self, service: &str) -> Result<()> {
        match service {
            "chat" => {
                let (tx, mut rx) = mpsc::channel(8);
                let scene = Scene::default();
                let question = self.answer("请简单回应“收到”。", &scene, &[], tx);
                tokio::try_join!(question, async {
                    while rx.recv().await.is_some() {}
                    Ok::<(), anyhow::Error>(())
                })?;
            }
            "tts" => self.speak("你好", |_| {}).await?,
            "asr" => {
                // A short synthetic “小派” exercises the same recognizer as live input.
                let text = self
                    .transcribe(include_bytes!("cloud/check-voice.wav").to_vec())
                    .await?;
                ensure!(!text.is_empty(), "语音识别未能转写测试语音");
            }
            _ => anyhow::bail!("未知服务"),
        }
        Ok(())
    }

    pub async fn turn(
        &self,
        input: Turn<'_>,
        event: impl Fn(&str, Value),
    ) -> Result<Option<Previous>> {
        let clock = Instant::now();
        let elapsed = || input.endpoint_ms + clock.elapsed().as_millis() as u64;
        event("stage", json!({"text":"正在转写"}));
        let transcript = self.transcribe(input.wav).await.inspect_err(|e| {
            crate::diag!(
                "cloud",
                "transcription failed after {} ms: {e:#}",
                clock.elapsed().as_millis()
            )
        })?;
        crate::diag!(
            "cloud",
            "transcribed in {} ms ({} characters)",
            clock.elapsed().as_millis(),
            transcript.chars().count()
        );
        event("transcript", json!({"text": transcript, "ms":elapsed()}));
        let question = strip_wake(&transcript, input.names);
        let last_answer = input.history.last().map_or("", |p| p.1.as_str());
        if question.is_empty() || echoes(question, last_answer) {
            crate::diag!("cloud", "nothing to answer (empty or echo)");
            event("empty", json!({}));
            return Ok(None);
        }
        let answer = self
            .reply(
                question,
                input.scene,
                input.history,
                input.speech,
                input.endpoint_ms + clock.elapsed().as_millis() as u64,
                event,
            )
            .await?;
        Ok(Some(Previous::with_scene(
            question.to_owned(),
            answer,
            input.scene,
        )))
    }

    pub async fn reply(
        &self,
        question: &str,
        scene: &Scene,
        history: &[Previous],
        speech: &CancellationToken,
        offset: u64,
        event: impl Fn(&str, Value),
    ) -> Result<String> {
        let clock = Instant::now();
        let elapsed = || offset + clock.elapsed().as_millis() as u64;
        event("stage", json!({"text":"正在思考"}));
        // Room for every sentence of a long answer: the reply keeps streaming in while
        // earlier sentences are spoken, instead of pausing the connection until it
        // times out.
        let (tx, mut rx) = mpsc::channel::<Line>(1024);
        let mut answer = String::new();
        let first = std::sync::OnceLock::new();
        let mut after_block = false;
        let consume = async {
            while let Some(line) = rx.recv().await {
                first.get_or_init(|| clock.elapsed().as_millis());
                let block = is_block(&line.display);
                let separator = if answer.is_empty() {
                    ""
                } else if block || after_block {
                    "\n\n"
                } else if answer.ends_with(['.', '!', '?'])
                    && line.display.starts_with(|c: char| c.is_ascii_alphabetic())
                {
                    " "
                } else {
                    ""
                };
                after_block = block;
                let caption = format!("{separator}{}", line.display);
                event("answer", json!({"text":caption,"ms":elapsed()}));
                answer.push_str(&caption);
                if speech.is_cancelled() {
                    continue;
                }
                let spoken = unsay_wake_words(
                    &crate::math_speech::render(&line.display, &line.speech),
                    &self.options.wake_words,
                );
                let tts = self.speak(&spoken, |bytes| {
                    event(
                        "audio",
                        json!({"data":STANDARD.encode(bytes),"ms":elapsed()}),
                    )
                });
                tokio::select! {
                    biased;
                    _ = speech.cancelled() => {}
                    result = tts => result?,
                }
            }
            Ok::<(), anyhow::Error>(())
        };
        let result = tokio::try_join!(self.answer(question, scene, history, tx), consume);
        let photos = usize::from(scene.page.is_some()) + scene.attachments.len();
        match &result {
            Ok(_) => crate::diag!(
                "cloud",
                "answered: first sentence {} ms, done {} ms, {} characters, {photos} images",
                first.get().copied().unwrap_or_default(),
                clock.elapsed().as_millis(),
                answer.chars().count()
            ),
            Err(e) => crate::diag!(
                "cloud",
                "answer failed after {} ms: {e:#}",
                clock.elapsed().as_millis()
            ),
        }
        result?;
        Ok(answer)
    }
}

/// Whether a caption is a Markdown block (heading, list, table, quote or display
/// formula) that needs blank lines around it instead of running on after the last one.
fn is_block(display: &str) -> bool {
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

pub struct Turn<'a> {
    pub speech: &'a CancellationToken,
    pub wav: Vec<u8>,
    pub scene: &'a Scene,
    pub endpoint_ms: u64,
    pub history: &'a [Previous],
    pub names: &'a [String],
}

fn complete_sentences(partial: &str) -> Vec<Line> {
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

fn letters(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether a transcript is StudyPal's own previous reply picked up by the microphone.
fn echoes(question: &str, answer: &str) -> bool {
    let (q, a) = (letters(question), letters(answer));
    if q.len() < 6 || a.is_empty() {
        return false;
    }
    let pairs: std::collections::HashSet<_> = a.windows(2).collect();
    let found = q.windows(2).filter(|w| pairs.contains(w)).count();
    // Transcription changes some words ("3" heard as "三"), so most, not all, must match.
    found * 10 >= (q.len() - 1) * 6
}

/// Keeps wake words out of the voice: "小派觉得" is read as "我觉得".
fn unsay_wake_words(text: &str, words: &[String]) -> String {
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

fn strip_wake<'a>(text: &'a str, names: &[String]) -> &'a str {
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
    fn tutor_profiles_share_the_basics() {
        let base = TUTORS[0].1.lines().next().unwrap();
        for (name, prompt) in TUTORS {
            assert!(prompt.starts_with(base), "{name}");
        }
        assert_ne!(LEGACY_TUTOR.trim(), DEFAULT_TUTOR.trim());
    }

    #[tokio::test]
    #[ignore = "Uses the real DeepSeek TTS and ASR with the project credential"]
    async fn live_derivative_roundtrip() -> Result<()> {
        let client = Cloud::new(Options {
            voice: "tide".into(),
            ..Default::default()
        })?;
        let derivative = regex::Regex::new(r"(?i)d\s*v\s*over\s*d\s*t")?;
        for (display, speech) in [
            (
                "这里的 dv/dt 表示速度对时间的变化率。",
                "这里的 dvdt 表示速度对时间的变化率。",
            ),
            (
                r"链式法则是 $\frac{dy}{dx}=\frac{dy}{d\theta}\times\frac{d\theta}{dx}$。",
                "这是链式法则。",
            ),
        ] {
            let line = crate::math_speech::render(display, speech);
            let mut pcm = Vec::new();
            client
                .speak(&line, |chunk| pcm.extend_from_slice(chunk))
                .await?;
            let size = pcm.len() as u32;
            let mut wav = b"RIFF".to_vec();
            wav.extend((36 + size).to_le_bytes());
            wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
            wav.extend(24000u32.to_le_bytes());
            wav.extend(48000u32.to_le_bytes());
            wav.extend(b"\x02\0\x10\0data");
            wav.extend(size.to_le_bytes());
            wav.extend(pcm);
            let heard = client.transcribe(wav).await?;
            println!("导数回听转写：{heard}");
            if display.contains("dv/dt") {
                ensure!(derivative.is_match(&heard), "未听出 dv over dt");
            } else {
                let lower = heard.to_lowercase();
                ensure!(
                    lower.matches("over").count() + lower.matches('/').count() >= 3
                        && ["等于", "=", "equals"].iter().any(|s| lower.contains(s))
                        && ["乘", "×", "times"].iter().any(|s| lower.contains(s)),
                    "未听出完整的链式等式"
                );
            }
        }
        Ok(())
    }
    #[test]
    fn own_voice_is_not_a_question() {
        let answer = "小派觉得这一步要先移项，把 3 移到右边。";
        assert!(echoes("小派觉得这一步要先移项", answer));
        assert!(echoes("这一步要先移像，把三移到右边", answer));
        assert!(!echoes("为什么要先移项呢，我没听懂", answer));
        assert!(!echoes("移项", answer));
        let words = ["小派".to_owned(), "Hey Pal".to_owned()];
        assert_eq!(unsay_wake_words("小派觉得可以", &words), "我觉得可以");
        assert_eq!(unsay_wake_words("我是小派。", &words), "我是你的学习伙伴。");
        assert_eq!(unsay_wake_words("Hey pal here, look", &words), "here, look");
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
}
