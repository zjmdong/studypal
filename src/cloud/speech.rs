use super::{checked, Cloud};
use crate::options::{Service, SpeechProvider};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::multipart;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

impl Cloud {
    pub(super) async fn transcribe(&self, wav: Vec<u8>) -> Result<String> {
        let ep = &self.options.apis.asr;
        let provider = ep.speech_provider()?;
        let req = self.post(Service::Asr)?;
        let (req, pointer) = match provider {
            SpeechProvider::Bailian => {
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
            SpeechProvider::Doubao => (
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
                if provider != SpeechProvider::Deepseek {
                    form = form.text("model", ep.model.clone());
                }
                (req.multipart(form), "/text")
            }
        };
        let res = checked(req, "语音识别").await?;
        if provider == SpeechProvider::Doubao {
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

    /// Speaks one text with the configured voice, after anything already queued.
    pub async fn speak(&self, text: &str, audio: impl FnMut(&[u8])) -> Result<()> {
        self.speech
            .say(text, &CancellationToken::new(), audio)
            .await
            .map(drop)
    }
}
