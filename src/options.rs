use anyhow::{ensure, Context, Result};
use reqwest::{RequestBuilder, Url};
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
    pub apis: Services,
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
    /// A chat request to this service: `chat/completions` under the base address, with
    /// the project's DeepSeek key standing in for an empty one on DeepSeek's own address.
    /// Recognition and synthesis are in the harness (listen and speech channels).
    pub fn request(&self, http: &reqwest::Client, fallback: &str) -> Result<RequestBuilder> {
        const PATH: &str = "chat/completions";
        let base = self.base()?;
        let official = base.origin().ascii_serialization() == "https://api.deepseek.com";
        let base = base.as_str().trim_end_matches('/');
        let target = if base.ends_with(&format!("/{PATH}")) {
            base.to_owned()
        } else {
            format!("{base}/{PATH}")
        };
        let req = http.post(target);
        let key = if self.key.is_empty() && official {
            fallback
        } else {
            &self.key
        };
        ensure!(!official || !key.is_empty(), "请配置 DeepSeek API Key");
        Ok(if key.is_empty() {
            req
        } else {
            req.bearer_auth(key)
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_stay_at_the_selected_service() {
        let ep = Endpoint {
            url: "http://localhost:5432/v1".into(),
            ..Default::default()
        };
        let request = ep
            .request(&reqwest::Client::new(), "private")
            .unwrap()
            .build()
            .unwrap();
        assert!(request.headers().get("authorization").is_none());
        assert_eq!(
            request.url().as_str(),
            "http://localhost:5432/v1/chat/completions"
        );
        let ep = Endpoint {
            url: "https://api.deepseek.com/v1/chat/completions".into(),
            ..Default::default()
        };
        let req = ep
            .request(&reqwest::Client::new(), "private")
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(req.url().path(), "/v1/chat/completions");
        assert_eq!(req.headers()["authorization"], "Bearer private");
    }
}
