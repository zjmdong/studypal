#[cfg(test)]
mod baseline;
#[cfg(test)]
mod golden;
mod speech;
use crate::options::{Endpoint, Options, SpeechProvider};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studypal_harness::channels::endpoint as harness_endpoint;
use studypal_harness::channels::listen::{self, Transcriber};
use studypal_harness::channels::output::{Captions, ReplyEnd, ReplyProcessor, Sentences};
use studypal_harness::channels::speech::{spoken_text, SpeechQueue, Synthesizer};
use studypal_harness::llm::{ByokConfig, ByokProvider, ConfigError, Wire};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub fn speech_token(enabled: bool) -> CancellationToken {
    let token = CancellationToken::new();
    if !enabled {
        token.cancel();
    }
    token
}

// The scene of a turn and its attachments now live in the harness (scene channel).
use studypal_harness::channels::scene::{append_files, asks_in_chinese};
pub use studypal_harness::channels::scene::{validate_attachments, Attachment, Scene};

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

// Hearing the question, cutting the reply into sentences and speaking them live in the
// harness (listen, output and speech channels).
pub use studypal_harness::channels::output::Line;

#[derive(Clone)]
pub struct Cloud {
    http: Client,
    key: String,
    options: Options,
    listen: Transcriber,
    speech: Arc<SpeechQueue>,
}

/// A speech service (recognition or synthesis) as the harness takes it: the key to use,
/// with the project's DeepSeek key standing in for an empty one on DeepSeek's own address.
fn speech_endpoint(ep: &Endpoint, fallback: &str) -> harness_endpoint::Endpoint {
    use harness_endpoint::Provider;
    let provider = ep.provider.map(|p| match p {
        SpeechProvider::Deepseek => Provider::Deepseek,
        SpeechProvider::Zhipu => Provider::Zhipu,
        SpeechProvider::Siliconflow => Provider::Siliconflow,
        SpeechProvider::Bailian => Provider::Bailian,
        SpeechProvider::Doubao => Provider::Doubao,
        SpeechProvider::Compatible => Provider::Compatible,
    });
    let key = if ep.key.is_empty() && ep.official().unwrap_or(false) {
        fallback
    } else {
        &ep.key
    };
    harness_endpoint::Endpoint {
        provider,
        url: ep.url.clone(),
        model: ep.model.clone(),
        key: key.to_owned(),
    }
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

/// Room for a long reply: every sentence is written twice, as text and as speech.
/// Only a ceiling: the model stops when its answer is done. 8192 is the most that
/// common OpenAI-compatible services accept; one that allows less is retried with
/// its own default.
const ANSWER_TOKENS: u32 = 8192;
/// A long streamed reply outlasts the client's usual timeout; a silent stream does not.
const ANSWER_TIME: Duration = Duration::from_secs(300);

/// The body of the chat request for one question, exactly as it is sent.
pub fn chat_request(
    options: &Options,
    question: &str,
    scene: &Scene,
    history: &[Previous],
) -> Result<Value> {
    let mut messages =
        vec![json!({"role":"system","content":crate::tutor_turn::system_prompt(options)})];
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
    messages.push(studypal_harness::channels::scene::user_message(
        question, scene,
    )?);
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
        let key = deepseek_key().unwrap_or_default();
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(50))
            .read_timeout(Duration::from_secs(30))
            .build()?;
        let voice = Synthesizer::new(
            http.clone(),
            speech_endpoint(&options.apis.tts, &key),
            options.voice.clone(),
        );
        let listen = Transcriber::new(http.clone(), speech_endpoint(&options.apis.asr, &key));
        Ok(Self {
            key,
            options,
            http,
            listen,
            speech: Arc::new(SpeechQueue::new(voice)),
        })
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// The voice, shared by everything that speaks with these settings.
    pub fn speech_queue(&self) -> Arc<SpeechQueue> {
        self.speech.clone()
    }

    /// The chat service through the harness (H-06): the student's key, or the project's
    /// DeepSeek key on DeepSeek's own address when theirs is empty, as 0.2.0 sent it.
    pub fn chat_provider(&self, wire: Wire) -> Result<ByokProvider, ConfigError> {
        let ep = &self.options.apis.chat;
        let key = if ep.key.is_empty() && ep.official().unwrap_or(false) {
            &self.key
        } else {
            &ep.key
        };
        ByokProvider::new(ByokConfig::new(ep.url.clone(), key.as_str(), wire))
    }

    /// Every key these settings use, for the developer panel to redact.
    pub fn keys(&self) -> [&str; 4] {
        let apis = &self.options.apis;
        [&self.key, &apis.chat.key, &apis.asr.key, &apis.tts.key]
    }

    fn post(&self) -> Result<RequestBuilder> {
        self.options.apis.chat.request(&self.http, &self.key)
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
        let send =
            |body: &Value| -> Result<_> { Ok(self.post()?.timeout(ANSWER_TIME).json(body).send()) };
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
        let mut sentences = Sentences::new(chinese);
        let mut lines = Vec::new();
        let mut done = false;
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
                let pushed = sentences.push(token, &mut lines);
                for line in lines.drain(..) {
                    tx.send(line).await?;
                }
                pushed?;
            }
        }
        let count = sentences.count();
        let finished = sentences.finish(
            ReplyEnd {
                complete: done,
                cut,
            },
            &mut lines,
        );
        if sentences.cut_off() {
            crate::diag!(
                "cloud",
                "reply cut off at the length limit after {count} sentences"
            );
        }
        for line in lines.drain(..) {
            tx.send(line).await?;
        }
        finished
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
        let last_answer = input.history.last().map_or("", |p| p.1.as_str());
        let Some(question) = listen::question(&transcript, input.names, last_answer) else {
            crate::diag!("cloud", "nothing to answer (empty or echo)");
            event("empty", json!({}));
            return Ok(None);
        };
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
        let mut captions = Captions::new();
        let first = std::sync::OnceLock::new();
        let consume = async {
            while let Some(line) = rx.recv().await {
                first.get_or_init(|| clock.elapsed().as_millis());
                let caption = captions.caption(&line.display);
                event("answer", json!({"text":caption,"ms":elapsed()}));
                if speech.is_cancelled() {
                    continue;
                }
                let spoken = spoken_text(&line.display, &line.speech, &self.options.wake_words);
                // The next caption waits until this sentence's audio is all out, as before.
                self.speech
                    .say(&spoken, speech, |bytes| {
                        event(
                            "audio",
                            json!({"data":STANDARD.encode(bytes),"ms":elapsed()}),
                        )
                    })
                    .await?;
            }
            Ok::<(), anyhow::Error>(())
        };
        let result = tokio::try_join!(self.answer(question, scene, history, tx), consume);
        let answer = captions.into_text();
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

pub struct Turn<'a> {
    pub speech: &'a CancellationToken,
    pub wav: Vec<u8>,
    pub scene: &'a Scene,
    pub endpoint_ms: u64,
    pub history: &'a [Previous],
    pub names: &'a [String],
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_project_key_only_goes_to_deepseek_speech() {
        use harness_endpoint::Provider;
        let local = Endpoint {
            url: "http://localhost:5432/v1".into(),
            ..Default::default()
        };
        assert_eq!(speech_endpoint(&local, "private").key, "");
        let official = Endpoint {
            url: "https://api.deepseek.com/v1".into(),
            ..Default::default()
        };
        assert_eq!(speech_endpoint(&official, "private").key, "private");
        let own = Endpoint {
            provider: Some(SpeechProvider::Doubao),
            url: "https://api.deepseek.com".into(),
            model: "m".into(),
            key: "own".into(),
        };
        let ep = speech_endpoint(&own, "private");
        assert_eq!(
            (
                ep.provider,
                ep.url.as_str(),
                ep.model.as_str(),
                ep.key.as_str()
            ),
            (
                Some(Provider::Doubao),
                "https://api.deepseek.com",
                "m",
                "own"
            )
        );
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
            let line = studypal_harness::channels::speech::math::render(display, speech);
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
}
