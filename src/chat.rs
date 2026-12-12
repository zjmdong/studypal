use crate::{
    cloud::{Attachment, Cloud, Scene},
    options::Options,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use studypal_harness::agent::events::TurnStatus;
use tauri::{ipc::Channel, AppHandle, Emitter, State};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub fn root() -> &'static Path {
    #[cfg(all(any(windows, target_os = "macos"), not(debug_assertions)))]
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
    #[cfg(not(all(any(windows, target_os = "macos"), not(debug_assertions))))]
    {
        Path::new(env!("CARGO_MANIFEST_DIR"))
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
    pub conversation_id: String,
    pub anchor: String,
    pub speak: bool,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub options: Options,
}
#[tauri::command]
pub async fn ask_text(
    app: AppHandle,
    state: State<'_, TextJobs>,
    db: State<'_, crate::conversations::Database>,
    request: Question,
    events: Channel<Value>,
) -> Result<(), String> {
    if request.question.trim().is_empty() || request.question.chars().count() > 5000 {
        return Err("请输入 1 至 5000 字的问题".into());
    }
    let mut client = Cloud::new(request.options).map_err(|e| e.to_string())?;
    client.bind(db.bind(&request.conversation_id, request.anchor).await?);
    let history = db.history(&request.conversation_id).await?;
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
    let recorder = crate::developer_panel::recorder(&app, &client.keys());
    let sender = events.clone();
    let notify: crate::tutor_turn::Notify = Arc::new(move |kind: &str, data: Value| {
        let _ = sender.send(json!({"kind": kind, "data": data}));
    });
    let ask = crate::tutor_turn::TextQuestion {
        question: &request.question,
        scene: &scene,
        history: &history,
        conversation: &request.conversation_id,
        speak: request.speak,
    };
    let result =
        crate::tutor_turn::answer_text(&client, ask, notify, recorder.clone(), &token).await;
    if recorder.is_some() {
        // The ledgers are added after the turn's own notice.
        let _ = app.emit("developer-turn", ());
    }
    let mut lock = state.0.lock().await;
    if lock.as_ref().is_some_and(|(id, _)| *id == request.id) {
        if result == Ok(TurnStatus::Completed) {
            let _ = events.send(json!({"kind":"complete","data":{}}));
        }
        lock.take();
    }
    result.map(drop)
}
#[tauri::command]
pub async fn preview_voice(options: Options, language: Option<String>) -> Result<String, String> {
    let client = Cloud::new(options).map_err(|e| e.to_string())?;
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
    Cloud::new(options)
        .map_err(|e| e.to_string())?
        .check(&service)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// The built-in tutor profiles, the automatic one first, and earlier default prompts
/// that settings replace with the automatic one.
#[tauri::command]
pub fn tutor_profiles() -> Value {
    studypal_harness::modules::tutor::profiles()
}

#[tauri::command]
pub fn preview_instruction(options: Options) -> String {
    crate::tutor_turn::system_prompt(&options)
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
            .and_then(|_| crate::cloud::deepseek_key())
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
    if data.len() > 14 * 1024 * 1024 {
        return Err("PDF 最大为 10 MB".into());
    }
    let bytes = STANDARD.decode(data).map_err(|_| "文件内容无效")?;
    if bytes.len() > 10 * 1024 * 1024 {
        return Err("PDF 最大为 10 MB".into());
    }
    tokio::task::spawn_blocking(move || crate::pdf::render(&bytes))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_chat_link(href: String) -> Result<(), String> {
    let url = reqwest::Url::parse(&href).map_err(|_| "链接格式无效")?;
    if !matches!(url.scheme(), "https" | "http") || url.host().is_none() {
        return Err("仅支持网页链接".into());
    }
    open::that_detached(url.as_str()).map_err(|_| "无法打开系统浏览器".into())
}
