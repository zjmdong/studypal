use anyhow::{ensure, Context, Result};
use reqwest::Url;
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SpeechProvider {
    Deepseek,
    Zhipu,
    Siliconflow,
    Bailian,
    Doubao,
    Compatible,
}

#[derive(Default, Clone, Deserialize)]
#[serde(default)]
pub struct Endpoint {
    pub provider: Option<SpeechProvider>,
    pub url: String,
    pub model: String,
    pub key: String,
}
#[derive(Default, Clone, Deserialize)]
#[serde(default)]
pub struct Services {
    pub chat: Endpoint,
    pub asr: Endpoint,
    pub tts: Endpoint,
}

#[derive(Default, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    #[serde(skip)]
    pub turn: Option<crate::conversations::turn::Active>,
    pub apis: Services,
    pub language: String,
    pub preferences: String,
    pub system_prompt: String,
    pub voice: String,
    /// The wake words in use. Replies must not say them aloud.
    pub wake_words: Vec<String>,
}
impl Endpoint {
    pub fn base(&self) -> Result<Url> {
        let raw = if self.url.is_empty() {
            "https://api.deepseek.com"
        } else {
            self.url.trim_end_matches('/')
        };
        let url = Url::parse(raw).context("服务地址无效")?;
        let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
        ensure!(
            url.scheme() == "https" || (local && url.scheme() == "http"),
            "远程服务需要 HTTPS 地址"
        );
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "服务地址不能包含凭据、查询或片段"
        );
        Ok(url)
    }
    pub fn official(&self) -> Result<bool> {
        let url = self.base()?;
        Ok(url.origin().ascii_serialization() == "https://api.deepseek.com")
    }
}
