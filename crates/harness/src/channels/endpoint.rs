//! Where the speech services live and how they are signed in to: the address and
//! authentication rules of 0.2.0 (`src/options.rs`) for speech synthesis, and later
//! transcription (H-70). The caller supplies the address, model and key.

use anyhow::{ensure, Context, Result};
use reqwest::{RequestBuilder, Response, Url};
use serde::Deserialize;
use std::fmt;

/// A speech service's API flavour, as chosen in the settings.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Deepseek,
    Zhipu,
    Siliconflow,
    Bailian,
    Doubao,
    Compatible,
}

const OFFICIAL: &str = "https://api.deepseek.com";

/// One configured service: its address, model and key, as the student entered them.
///
/// `key` must already be the key to use: the caller fills in any fallback key. It never
/// appears in `Debug` output.
#[derive(Clone, Default)]
pub struct Endpoint {
    /// `None` picks DeepSeek for its own address and an OpenAI-compatible API otherwise.
    pub provider: Option<Provider>,
    /// The service's base address; empty means DeepSeek's.
    pub url: String,
    pub model: String,
    pub key: String,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("provider", &self.provider)
            .field("url", &self.url)
            .field("model", &self.model)
            .field("key", &if self.key.is_empty() { "" } else { "<set>" })
            .finish()
    }
}

impl Endpoint {
    /// The base address: HTTPS, or HTTP to this computer; no credentials, query or
    /// fragment.
    pub fn base(&self) -> Result<Url> {
        let raw = if self.url.is_empty() {
            OFFICIAL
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

    /// Whether this is DeepSeek's own API.
    pub fn official(&self) -> Result<bool> {
        Ok(self.base()?.origin().ascii_serialization() == OFFICIAL)
    }

    pub fn provider(&self) -> Result<Provider> {
        Ok(match self.provider {
            Some(p) => p,
            None if self.official()? => Provider::Deepseek,
            None => Provider::Compatible,
        })
    }

    /// A POST to `path` under the base address, signed in the provider's way: Doubao
    /// takes the key in `X-Api-Key`, everyone else as a bearer token (none when empty).
    pub fn post_path(
        &self,
        http: &reqwest::Client,
        provider: Provider,
        path: &str,
    ) -> Result<RequestBuilder> {
        let base = self.base()?;
        let official = base.origin().ascii_serialization() == OFFICIAL;
        let base = base.as_str().trim_end_matches('/');
        let prefix = if path.starts_with("v1/tools/") {
            base.strip_suffix("/v1").unwrap_or(base)
        } else if path.starts_with("api/v3/text-to-speech/") {
            base.split_once("/api/v3/text-to-speech/")
                .map_or(base, |(prefix, _)| prefix)
        } else {
            base
        };
        let target = if base.ends_with(&format!("/{path}")) {
            base.to_owned()
        } else {
            format!("{prefix}/{path}")
        };
        let req = http.post(target);
        let key = &self.key;
        ensure!(!official || !key.is_empty(), "请配置 DeepSeek API Key");
        Ok(if provider == Provider::Doubao {
            ensure!(!key.is_empty(), "请填写豆包语音 API Key");
            req.header("X-Api-Key", key)
        } else if key.is_empty() {
            req
        } else {
            req.bearer_auth(key)
        })
    }
}

/// Sends a request and requires a success status. `stage` names the service in errors.
pub(crate) async fn checked(req: RequestBuilder, stage: &str) -> Result<Response> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn target(url: &str, provider: Provider, path: &str, key: &str) -> reqwest::Request {
        Endpoint {
            url: url.into(),
            key: key.into(),
            ..Default::default()
        }
        .post_path(&reqwest::Client::new(), provider, path)
        .unwrap()
        .build()
        .unwrap()
    }

    #[test]
    fn addresses_follow_the_0_2_0_rules() {
        let r = target(
            "https://api.deepseek.com/v1",
            Provider::Deepseek,
            "v1/tools/tts",
            "k",
        );
        assert_eq!(r.url().as_str(), "https://api.deepseek.com/v1/tools/tts");
        let r = target(
            "http://localhost:5432/v1/",
            Provider::Compatible,
            "audio/speech",
            "",
        );
        assert_eq!(r.url().as_str(), "http://localhost:5432/v1/audio/speech");
        assert!(r.headers().get("authorization").is_none());
        let r = target(
            "https://x.test/v1/audio/speech",
            Provider::Compatible,
            "audio/speech",
            "k",
        );
        assert_eq!(r.url().as_str(), "https://x.test/v1/audio/speech");
        assert_eq!(r.headers()["authorization"], "Bearer k");
        let r = target(
            "https://x.test/api/v3/text-to-speech/old/streaming",
            Provider::Doubao,
            "api/v3/text-to-speech/v/streaming",
            "k",
        );
        assert_eq!(
            r.url().as_str(),
            "https://x.test/api/v3/text-to-speech/v/streaming"
        );
        assert_eq!(r.headers()["x-api-key"], "k");
        assert!(r.headers().get("authorization").is_none());
    }

    #[test]
    fn unsafe_or_unsigned_addresses_are_refused() {
        let err = |url: &str, provider: Provider, key: &str| {
            Endpoint {
                url: url.into(),
                key: key.into(),
                ..Default::default()
            }
            .post_path(&reqwest::Client::new(), provider, "audio/speech")
            .unwrap_err()
            .to_string()
        };
        assert_eq!(
            err("http://x.test", Provider::Compatible, ""),
            "远程服务需要 HTTPS 地址"
        );
        assert_eq!(
            err("https://u:p@x.test", Provider::Compatible, ""),
            "服务地址不能包含凭据、查询或片段"
        );
        assert_eq!(err("", Provider::Deepseek, ""), "请配置 DeepSeek API Key");
        assert_eq!(
            err("https://x.test", Provider::Doubao, ""),
            "请填写豆包语音 API Key"
        );
        assert_eq!(err("not a url", Provider::Compatible, ""), "服务地址无效");
    }

    #[test]
    fn the_key_stays_out_of_debug_output() {
        let ep = Endpoint {
            key: "secret-key-123".into(),
            ..Default::default()
        };
        assert!(!format!("{ep:?}").contains("secret-key-123"));
    }
}
