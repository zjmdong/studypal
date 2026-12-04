use crate::{
    cloud::{Cloud, Scene},
    options::Options,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::path::Path;
use tauri::{ipc::Channel, State};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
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
    pub history: Vec<(String, String)>,
    pub speak: bool,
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
    let scene = Scene::default();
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
pub async fn preview_voice(options: Options) -> Result<String, String> {
    let client = Cloud::new(root(), options).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    client
        .speak("我们一起看这一步。先看等号左边。", |chunk| {
            bytes.extend_from_slice(chunk)
        })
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
