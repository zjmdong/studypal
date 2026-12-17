#[cfg(test)]
mod baseline;
#[cfg(test)]
mod golden;
mod speech;
use crate::options::{Endpoint, Options, SpeechProvider};
use anyhow::{ensure, Result};
use reqwest::Client;
#[cfg(test)]
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use studypal_harness::channels::endpoint as harness_endpoint;
use studypal_harness::channels::listen::Transcriber;
use studypal_harness::channels::speech::{SpeechQueue, Synthesizer};
use studypal_harness::llm::{ByokConfig, ByokProvider, ConfigError, Identity, Wire};
use studypal_harness::registry::capability::Kind;
use tokio_util::sync::CancellationToken;

// The scene of a turn and its attachments live in the harness (scene channel); hearing
// the question, answering and speaking it too (listen channel, turn runner, speech
// channel). What is left here is the student's settings turned into those services.
pub use studypal_harness::channels::scene::{validate_attachments, Attachment, Scene};
/// The third field is optional for clients with legacy text-only histories.
#[cfg(test)]
#[derive(Clone, Deserialize)]
pub struct Previous(
    pub String,
    pub String,
    #[serde(default)] pub Vec<Attachment>,
);

#[derive(Clone)]
pub struct Cloud {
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

/// A stable id for a conversation, for services that route by it. It is derived, so the
/// app's own id does not leave the computer. A check has no conversation: a new one.
fn session_id(chat: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let Some(chat) = chat else {
        return uuid::Uuid::new_v4().simple().to_string();
    };
    let hash = Sha256::digest(format!("StudyPal conversation {chat}"));
    hash[..16].iter().map(|b| format!("{b:02x}")).collect()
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
        let listen = Transcriber::new(http, speech_endpoint(&options.apis.asr, &key));
        Ok(Self {
            key,
            options,
            listen,
            speech: Arc::new(SpeechQueue::new(voice)),
        })
    }

    pub fn bind(&mut self, turn: crate::conversations::turn::Active) {
        self.options.turn = Some(turn);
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
        let mut config = ByokConfig::new(ep.url.clone(), key.as_str(), wire);
        config.identity = Some(Identity {
            agent: crate::models::AGENT.into(),
            session: session_id(self.options.turn.as_ref().map(|t| t.chat.as_str())),
        });
        ByokProvider::new(config)
    }

    /// Every key these settings use, for the developer panel to redact.
    pub fn keys(&self) -> [&str; 4] {
        let apis = &self.options.apis;
        [&self.key, &apis.chat.key, &apis.asr.key, &apis.tts.key]
    }

    pub async fn check(&self, service: &str) -> Result<()> {
        match service {
            "chat" => {
                // A short question through the tutor, as a text question goes.
                let scene = Scene::default();
                let input = crate::tutor_turn::TutorTurn {
                    options: &self.options,
                    kind: Kind::Text,
                    conversation: "check",
                    question: "请简单回应“收到”。",
                    scene: &scene,
                    history: &[],
                    voice: None,
                    started: Instant::now(),
                    offset_ms: 0,
                };
                let ignore: crate::tutor_turn::Notify = Arc::new(|_: &str, _: Value| {});
                let cancel = CancellationToken::new();
                crate::tutor_turn::answer(self, input, ignore, None, &cancel)
                    .await
                    .map_err(anyhow::Error::msg)?;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_conversation_keeps_its_session_id() {
        let id = session_id(Some("old/对话"));
        assert_eq!(id, session_id(Some("old/对话")));
        assert_ne!(id, session_id(Some("another")));
        assert!(id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(session_id(None), session_id(None));
    }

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
