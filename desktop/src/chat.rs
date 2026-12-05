use crate::{
    cloud::{Attachment, Cloud, Previous, Scene},
    options::Options,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::path::Path;
use tauri::{ipc::Channel, State};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub fn root() -> &'static Path {
    #[cfg(all(windows, not(debug_assertions)))]
    {
        static INSTALL_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        INSTALL_DIR.get_or_init(|| {
            std::env::current_exe()
                .expect("StudyPal executable path")
                .parent()
                .expect("StudyPal installation directory")
                .to_owned()
        })
    }
    #[cfg(not(all(windows, not(debug_assertions))))]
    {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }
}
#[derive(Default)]
pub struct TextJobs(Mutex<Option<(u32, CancellationToken)>>);

#[tauri::command]
pub async fn cancel_text(state: State<'_, TextJobs>, id: u32) -> Result<(), String> {
    let mut lock = state.0.lock().await;
    if lock.as_ref().is_some_and(|(tag, _)| *tag == id) {
        if let Some((_, token)) = lock.take() {
            token.cancel();
        }
    }
    Ok(())
}
#[derive(serde::Deserialize)]
pub struct Question {
    pub id: u32,
    pub question: String,
    pub history: Vec<Previous>,
    pub speak: bool,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub options: Options,
}
#[tauri::command]
pub async fn ask_text(
    state: State<'_, TextJobs>,
    request: Question,
    events: Channel<Value>,
) -> Result<(), String> {
    if request.question.trim().is_empty() || request.question.chars().count() > 5000 {
        return Err("请输入 1 至 5000 字的问题".into());
    }
    let client = Cloud::new(root(), request.options).map_err(|e| e.to_string())?;
    let token = CancellationToken::new();
    {
        let mut lock = state.0.lock().await;
        if let Some((_, old)) = lock.replace((request.id, token.clone())) {
            old.cancel();
        }
    }
    let scene = Scene {
        attachments: request.attachments,
        ..Default::default()
    };
    let history = &request.history[request.history.len().saturating_sub(10)..];
    let result = tokio::select! {
        _=token.cancelled()=>Ok(()),
        result=client.reply(&request.question,&scene,history,request.speak,0,|kind,data|{let _=events.send(json!({"kind":kind,"data":data}));})=>result.map(|_|()).map_err(|e|format!("{e:#}")),
    };
    let mut lock = state.0.lock().await;
    if lock.as_ref().is_some_and(|(id, _)| *id == request.id) {
        if result.is_ok() {
            let _ = events.send(json!({"kind":"complete","data":{}}));
        }
        lock.take();
    }
    result
}
#[tauri::command]
pub async fn preview_voice(options: Options, language: Option<String>) -> Result<String, String> {
    let client = Cloud::new(root(), options).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    let sample = if language.as_deref() == Some("en") {
        "Let's look at this step together. Start with the left side of the equation."
    } else {
        "我们一起看这一步。先看等号左边。"
    };
    client
        .speak(sample, |chunk| bytes.extend_from_slice(chunk))
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(STANDARD.encode(bytes))
}
#[tauri::command]
pub async fn check_service(options: Options, service: String) -> Result<(), String> {
    Cloud::new(root(), options)
        .map_err(|e| e.to_string())?
        .check(&service)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub fn default_tutor_prompt() -> &'static str {
    crate::cloud::DEFAULT_TUTOR.trim()
}

#[tauri::command]
pub fn preview_instruction(options: Options) -> String {
    crate::cloud::system_instruction(&options)
}

#[tauri::command]
pub fn project_key(reveal: bool, service: String, url: String) -> Result<String, String> {
    let endpoint = crate::options::Endpoint {
        url,
        ..Default::default()
    };
    let stored = crate::credentials::get(&service, &endpoint).map_err(|e| e.to_string())?;
    let key = stored.or_else(|| {
        endpoint
            .official()
            .ok()
            .filter(|v| *v)
            .and_then(|_| crate::cloud::key(root()).ok())
    });
    Ok(key
        .map(|k| {
            if reveal {
                k
            } else {
                "••••••••••••".into()
            }
        })
        .unwrap_or_default())
}

#[tauri::command]
pub async fn pdf_pages(data: String) -> Result<Vec<String>, String> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    if data.len() > 14 * 1024 * 1024 {
        return Err("PDF 最大为 10 MB".into());
    }
    let bytes = STANDARD.decode(data).map_err(|_| "文件内容无效")?;
    let mut child = crate::session::worker("pdf_pages.py")?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "无法启动 PDF 读取器")?;
    let mut input = child.stdin.take().ok_or("无法读取附件")?;
    input
        .write_all(&bytes)
        .await
        .map_err(|_| "请运行 desktop/setup.ps1 安装 PDF 读取器")?;
    drop(input);
    let output = child.wait_with_output().await.map_err(|_| "无法解析 PDF")?;
    let value: Value =
        serde_json::from_slice(&output.stdout).map_err(|_| "无法解析 PDF，请检查本机 PDF 依赖")?;
    if let Some(err) = value["error"].as_str() {
        return Err(err.to_owned());
    }
    serde_json::from_value(value["pages"].clone()).map_err(|_| "PDF 页面无效".into())
}

#[tauri::command]
pub fn open_chat_link(href: String) -> Result<(), String> {
    let url = reqwest::Url::parse(&href).map_err(|_| "链接格式无效")?;
    if !matches!(url.scheme(), "https" | "http") || url.host().is_none() {
        return Err("仅支持网页链接".into());
    }
    open::that_detached(url.as_str()).map_err(|_| "无法打开系统浏览器".into())
}
