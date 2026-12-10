//! Speech synthesis with each supported service, exactly as 0.2.0 called them: the
//! same addresses, sign-in, request bodies and audio parsing. Audio is 16-bit PCM at
//! 24 kHz and is handed out as it streams in.

use crate::channels::endpoint::{checked, Endpoint, Provider};
use anyhow::{anyhow, bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use reqwest::Response;
use serde_json::{json, Value};

/// How fast to read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    #[default]
    Normal,
    /// For dictation and reading a text to follow along.
    Slow,
}

/// The language of a text, for services that are told it rather than detecting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Chinese,
    English,
}

/// How to read one text. The default reads it exactly as 0.2.0 read every sentence:
/// the request bodies are the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Delivery {
    pub pace: Pace,
    /// `None`: the service works it out (0.2.0).
    pub language: Option<Language>,
}

/// The `speed` sent for [`Pace::Slow`], where the service takes one.
const SLOW_SPEED: f64 = 0.75;

/// Speaks with one configured service and voice.
#[derive(Clone, Debug)]
pub struct Synthesizer {
    http: reqwest::Client,
    endpoint: Endpoint,
    voice: String,
}

impl Synthesizer {
    /// `voice` empty means the service's default voice. Nothing is checked until the
    /// first sentence is spoken, so a bad setting fails where it did in 0.2.0.
    pub fn new(http: reqwest::Client, endpoint: Endpoint, voice: impl Into<String>) -> Self {
        Self {
            http,
            endpoint,
            voice: voice.into(),
        }
    }

    /// The voice used, the configured one or the service's default.
    pub fn voice(&self) -> Result<String> {
        use Provider::*;
        if !self.voice.is_empty() {
            return Ok(self.voice.clone());
        }
        Ok(match self.endpoint.provider()? {
            Deepseek => "stella".into(),
            Compatible => "alloy".into(),
            Zhipu => "tongtong".into(),
            Siliconflow => format!("{}:alex", self.endpoint.model),
            Bailian => "Cherry".into(),
            Doubao => "multi_female_tuanzi_v3_uranus_bigtts".into(),
        })
    }

    /// Whether the service can read slowly. OpenAI's `audio/speech` and SiliconFlow
    /// document a `speed` field; the others document none that this app can rely on, so
    /// they read [`Pace::Slow`] at the normal pace.
    pub fn can_slow_down(&self) -> Result<bool> {
        Ok(matches!(
            self.endpoint.provider()?,
            Provider::Compatible | Provider::Siliconflow
        ))
    }

    /// Speaks `text`, giving each piece of audio to `audio` as it arrives.
    pub async fn speak(&self, text: &str, audio: impl FnMut(&[u8])) -> Result<()> {
        self.speak_as(text, Delivery::default(), audio).await
    }

    /// Speaks `text` the way `delivery` asks, as far as the service allows (see
    /// [`can_slow_down`](Self::can_slow_down)).
    pub async fn speak_as(
        &self,
        text: &str,
        delivery: Delivery,
        mut audio: impl FnMut(&[u8]),
    ) -> Result<()> {
        use Provider::*;
        let ep = &self.endpoint;
        let provider = ep.provider()?;
        let slow = delivery.pace == Pace::Slow && self.can_slow_down()?;
        let voice = self.voice()?;
        let req = if provider == Doubao {
            let mut path = ep.base()?;
            path.set_path("/api/v3/text-to-speech");
            path.path_segments_mut()
                .map_err(|_| anyhow!("服务地址无效"))?
                .push(&voice)
                .push("streaming");
            ep.post_path(&self.http, provider, path.path().trim_start_matches('/'))?
                .json(&json!({
                    "text": text,
                    "model_id": ep.model,
                    "output_format": {"format": "pcm", "sample_rate": 24000}
                }))
        } else {
            let path = match provider {
                Deepseek => "v1/tools/tts",
                Bailian => "services/aigc/multimodal-generation/generation",
                _ => "audio/speech",
            };
            let req = ep.post_path(&self.http, provider, path)?;
            match provider {
                Deepseek => req.json(&json!({"text":text,"format":"pcm","voice_id":voice})),
                Bailian => {
                    let language = match delivery.language {
                        None => "Auto",
                        Some(Language::Chinese) => "Chinese",
                        Some(Language::English) => "English",
                    };
                    req.header("X-DashScope-SSE", "enable").json(&json!({
                        "model":ep.model,"input":{"text":text,"voice":voice,"language_type":language}
                    }))
                }
                _ => {
                    let mut body = json!({"model":ep.model,"input":text,"voice":voice,"response_format":"pcm"});
                    if provider == Siliconflow {
                        body["sample_rate"] = 24000.into();
                    }
                    if slow {
                        body["speed"] = SLOW_SPEED.into();
                    }
                    req.json(&body)
                }
            }
        };
        let res = checked(req, "语音合成").await?;
        let mut size = 0;
        let mut emit = |data: &[u8]| {
            if !data.is_empty() {
                size += data.len();
                audio(data);
            }
        };
        match provider {
            Bailian => bailian_audio(res, &mut emit).await?,
            Doubao => doubao_audio(res, &mut emit).await?,
            _ => {
                let mime = res
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                ensure!(
                    !mime.starts_with("application/json") && !mime.starts_with("text/"),
                    "语音合成未返回音频"
                );
                let mut stream = res.bytes_stream();
                while let Some(chunk) = stream.next().await {
                    emit(&chunk?);
                }
            }
        }
        ensure!(size > 0 && size % 2 == 0, "播报音频为空或不完整");
        Ok(())
    }
}

async fn bailian_audio(res: Response, emit: &mut impl FnMut(&[u8])) -> Result<()> {
    let mut events = res.bytes_stream().eventsource();
    while let Some(event) = events.next().await {
        let event = event?;
        let packet: Value = serde_json::from_str(&event.data)?;
        ensure!(
            event.event != "error"
                && packet["code"].as_str().unwrap_or("").is_empty()
                && packet["status_code"].as_u64().unwrap_or(200) == 200,
            "百炼语音合成失败"
        );
        if let Some(data) = packet.pointer("/output/audio/data").and_then(Value::as_str) {
            emit(&STANDARD.decode(data)?);
        }
        if packet
            .pointer("/output/finish_reason")
            .and_then(Value::as_str)
            == Some("stop")
        {
            return Ok(());
        }
    }
    bail!("百炼语音合成连接提前结束")
}

async fn doubao_audio(res: Response, emit: &mut impl FnMut(&[u8])) -> Result<()> {
    let mut stream = res.bytes_stream();
    let mut line = Vec::new();
    while let Some(chunk) = stream.next().await {
        for part in chunk?.split_inclusive(|&b| b == b'\n') {
            ensure!(
                line.len() + part.len() <= 8 * 1024 * 1024,
                "豆包音频分片过大"
            );
            line.extend_from_slice(part);
            if line.ends_with(b"\n") {
                if doubao_event(&line, emit)? {
                    return Ok(());
                }
                line.clear();
            }
        }
    }
    ensure!(doubao_event(&line, emit)?, "豆包语音合成连接提前结束");
    Ok(())
}

fn doubao_event(line: &[u8], emit: &mut impl FnMut(&[u8])) -> Result<bool> {
    if line.iter().all(u8::is_ascii_whitespace) {
        return Ok(false);
    }
    let event: Value = serde_json::from_slice(line)?;
    match event["event"].as_str() {
        Some("audio") => {
            emit(&STANDARD.decode(event["audio"].as_str().context("豆包音频分片为空")?)?)
        }
        Some("final") => return Ok(event["is_final"] == true),
        Some("error") => bail!("豆包语音合成失败（{}）", event["error"]["code"]),
        _ => {}
    }
    Ok(false)
}
