use super::{checked, Cloud};
use crate::options::{Service, SpeechProvider};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use reqwest::{multipart, Response};
use serde_json::{json, Value};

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

    pub async fn speak(&self, text: &str, mut audio: impl FnMut(&[u8])) -> Result<()> {
        use SpeechProvider::*;
        let ep = &self.options.apis.tts;
        let provider = ep.speech_provider()?;
        let voice = if !self.options.voice.is_empty() {
            self.options.voice.clone()
        } else {
            match provider {
                Deepseek => "stella".into(),
                Compatible => "alloy".into(),
                Zhipu => "tongtong".into(),
                Siliconflow => format!("{}:alex", ep.model),
                Bailian => "Cherry".into(),
                Doubao => "multi_female_tuanzi_v3_uranus_bigtts".into(),
            }
        };
        let req = if provider == Doubao {
            let mut path = ep.base()?;
            path.set_path("/api/v3/text-to-speech");
            path.path_segments_mut()
                .map_err(|_| anyhow::anyhow!("服务地址无效"))?
                .push(&voice)
                .push("streaming");
            ep.post_path(
                &self.http,
                &self.key,
                provider,
                path.path().trim_start_matches('/'),
            )?
            .json(&json!({
                "text": text,
                "model_id": ep.model,
                "output_format": {"format": "pcm", "sample_rate": 24000}
            }))
        } else {
            let req = self.post(Service::Tts)?;
            match provider {
                Deepseek => req.json(&json!({"text":text,"format":"pcm","voice_id":voice})),
                Bailian => req.header("X-DashScope-SSE", "enable").json(&json!({
                    "model":ep.model,"input":{"text":text,"voice":voice,"language_type":"Auto"}
                })),
                _ => {
                    let mut body = json!({"model":ep.model,"input":text,"voice":voice,"response_format":"pcm"});
                    if provider == Siliconflow {
                        body["sample_rate"] = 24000.into();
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
