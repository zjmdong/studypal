use crate::cloud::{Cloud, Scene, Turn};
use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::PathBuf, process::Stdio};
use tauri::{AppHandle, Emitter, State};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{mpsc, Mutex},
    task::{JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct Sessions(Mutex<Option<Running>>);
struct Running {
    id: u32,
    cancel: CancellationToken,
    commands: mpsc::Sender<(String, u32)>,
    job: JoinHandle<()>,
}

impl Sessions {
    pub async fn close(&self) {
        let mut lock = self.0.lock().await;
        if let Some(old) = lock.take() {
            old.cancel.cancel();
            let _ = old.job.await;
        }
    }
}

fn notify(app: &AppHandle, id: u32, turn: u32, kind: &str, data: Value) {
    let _ = app.emit_to(
        "main",
        "tutor",
        json!({"session":id,"turn":turn,"kind":kind,"data":data}),
    );
}

#[tauri::command]
pub async fn start_session(
    app: AppHandle,
    state: State<'_, Sessions>,
    id: u32,
    zh: String,
    en: String,
) -> Result<(), String> {
    let mut lock = state.0.lock().await;
    if let Some(old) = lock.take() {
        old.cancel.cancel();
        let _ = old.job.await;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned();
    let cloud = Cloud::new(&root).map_err(|e| e.to_string())?;
    let python = root.join(if cfg!(windows) {
        ".venv/Scripts/python.exe"
    } else {
        ".venv/bin/python"
    });
    if !python.is_file() {
        return Err("请先按 desktop/README.md 安装本地采集依赖".into());
    }
    let mut cmd = Command::new(python);
    cmd.arg("-u")
        .arg(root.join("desktop/sensors/worker.py"))
        .args(["--zh", &zh, "--en", &en])
        .current_dir(&root)
        .env("PYTHONUTF8", "1")
        .env_remove("DEEPSEEK_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    for (env, flag) in [
        ("STUDYPAL_TEST_WAV", "--wav"),
        ("STUDYPAL_TEST_FOLLOW_WAV", "--follow-wav"),
        ("STUDYPAL_TEST_VIDEO", "--video"),
        ("STUDYPAL_CAMERA_ROTATION", "--rotation"),
    ] {
        if let Some(value) = std::env::var_os(env) {
            cmd.arg(flag).arg(value);
        }
    }
    let child = cmd.spawn().map_err(|e| format!("采集进程启动失败：{e}"))?;
    let (commands, rx) = mpsc::channel(16);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let job = tokio::spawn(async move {
        if let Err(e) = run(&app, id, child, cloud, [zh, en], rx, token).await {
            notify(&app, id, 0, "fatal", json!({"message":e.to_string()}));
        }
    });
    *lock = Some(Running {
        id,
        cancel,
        commands,
        job,
    });
    Ok(())
}

#[tauri::command]
pub async fn stop_session(state: State<'_, Sessions>) -> Result<(), String> {
    state.close().await;
    Ok(())
}

#[tauri::command]
pub async fn sensor_command(
    state: State<'_, Sessions>,
    id: u32,
    turn: u32,
    action: String,
) -> Result<(), String> {
    if !["ask", "follow", "idle"].contains(&action.as_str()) {
        return Err("未知采集命令".into());
    }
    let lock = state.0.lock().await;
    let running = lock.as_ref().filter(|r| r.id == id).ok_or("会话已结束")?;
    running
        .commands
        .send((action, turn))
        .await
        .map_err(|_| "采集进程已退出".into())
}

#[derive(Deserialize)]
struct Utterance {
    wav: String,
    scene: Scene,
    endpoint_ms: u64,
}

async fn run(
    app: &AppHandle,
    id: u32,
    mut child: tokio::process::Child,
    cloud: Cloud,
    names: [String; 2],
    mut commands: mpsc::Receiver<(String, u32)>,
    cancel: CancellationToken,
) -> Result<()> {
    let mut input = child.stdin.take().context("无法控制麦克风")?;
    let mut lines = BufReader::new(child.stdout.take().context("无法读取采集事件")?).lines();
    let mut turn = 0;
    let mut jobs = JoinSet::new();
    let mut history: Vec<(String, String)> = Vec::new();
    let mut page_id = 0;
    let result:Result<()> = async {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                Some((command, tagged)) = commands.recv() => {
                    if command == "ask" || tagged == turn {
                        input.write_all(format!("{command}\n").as_bytes()).await?;
                    }
                }
                Some(result) = jobs.join_next(), if !jobs.is_empty() => {
                    if let Ok((tag, result)) = result {
                        if tag != turn { continue; }
                        match result {
                            Ok(Some(pair)) => {
                                history.push(pair);
                                if history.len()>5 { history.remove(0); }
                                notify(app,id,turn,"complete",json!({}));
                            }
                            Ok(None) => {}
                            Err(e) => notify(app,id,turn,"error",json!({"message":format!("{e:#}")})),
                        }
                    }
                }
                line = lines.next_line() => {
                    let line = line?.context("采集进程已退出")?;
                    let data:Value = serde_json::from_str(&line).context("无法读取采集事件")?;
                    match data["kind"].as_str().unwrap_or("") {
                        "error" => anyhow::bail!("{}",data["message"].as_str().unwrap_or("采集失败")),
                        "listening" => {
                            jobs.abort_all();
                            turn += 1;
                            notify(app,id,turn,"listening",data);
                        }
                        "utterance" => {
                            let clip:Utterance = serde_json::from_value(data)?;
                            if page_id != clip.scene.page_id { history.clear(); }
                            page_id = clip.scene.page_id;
                            notify(app,id,turn,"scene",json!({"page":clip.scene.page,"roi":clip.scene.roi,"endpoint_ms":clip.endpoint_ms}));
                            let wav = STANDARD.decode(&clip.wav)?;
                            let (client, names, prior, handle) = (cloud.clone(),names.clone(),history.clone(),app.clone());
                            let tag = turn;
                            jobs.spawn(async move {
                                let input = Turn {wav,scene:&clip.scene,endpoint_ms:clip.endpoint_ms,history:&prior,names:&names};
                                (tag, client.turn(input, |kind,data| notify(&handle,id,tag,kind,data)).await)
                            });
                        }
                        kind => notify(app,id,turn,kind,data.clone()),
                    }
                }
            }
        }
        Ok(())
    }.await;
    jobs.abort_all();
    drop(input);
    let _ = child.kill().await;
    result
}
