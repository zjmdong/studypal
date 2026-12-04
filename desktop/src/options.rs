use anyhow::{ensure, Context, Result};
use reqwest::{RequestBuilder, Url};
use serde::Deserialize;

#[derive(Default, Clone, Deserialize)]
#[serde(default)]
pub struct Endpoint {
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
    pub persona: String,
    pub tone: String,
    pub preferences: String,
    pub persona_prompt: String,
    pub tone_prompt: String,
    pub system_prompt: String,
    pub voice: String,
}
#[derive(Clone, Copy)]
pub enum Service {
    Chat,
    Asr,
    Tts,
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
    pub fn request(
        &self,
        http: &reqwest::Client,
        fallback: &str,
        kind: Service,
    ) -> Result<RequestBuilder> {
        let base = self.base()?;
        let official = self.official()?;
        let path = match (kind, official) {
            (Service::Chat, _) => "chat/completions",
            (Service::Asr, true) => "v1/tools/asr",
            (Service::Tts, true) => "v1/tools/tts",
            (Service::Asr, false) => "audio/transcriptions",
            (Service::Tts, false) => "audio/speech",
        };
        let base = base.as_str().trim_end_matches('/');
        let prefix = if official && !matches!(kind, Service::Chat) {
            base.strip_suffix("/v1").unwrap_or(base)
        } else {
            base
        };
        let target = if base.ends_with(&format!("/{path}")) {
            base.to_owned()
        } else {
            format!("{prefix}/{path}")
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
impl Options {
    pub fn instruction(&self) -> String {
        format!("以下是学生设置的辅导风格，沿用当前步骤和输出格式。\n角色（{}）：{}\n性格（{}）：{}\n补充提示：{}\n学习偏好：{}",
            self.persona,self.persona_prompt,self.tone,self.tone_prompt,self.system_prompt,self.preferences)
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
            .request(&reqwest::Client::new(), "private", Service::Tts)
            .unwrap()
            .build()
            .unwrap();
        assert!(request.headers().get("authorization").is_none());
        assert_eq!(
            request.url().as_str(),
            "http://localhost:5432/v1/audio/speech"
        );
        let ep = Endpoint {
            url: "https://api.deepseek.com/v1".into(),
            ..Default::default()
        };
        let req = ep
            .request(&reqwest::Client::new(), "private", Service::Asr)
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(req.url().path(), "/v1/tools/asr");
        assert!(req.headers().contains_key("authorization"));
    }
}
