use crate::cloud::{validate_attachments, Attachment, Cloud, Scene};
use crate::live_turn::{self, Live, Outcome};
use crate::options::Options;
use crate::tutor_turn::{Notify, Voice};
use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::process::Stdio;
use std::sync::Arc;
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    AppHandle, Emitter, Manager, State,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{mpsc, Mutex},
    task::{JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct Sessions(Mutex<Option<Running>>);
#[derive(Serialize)]
struct SensorCommand {
    action: String,
    value: String,
    #[serde(skip)]
    attachments: Vec<Attachment>,
    #[serde(skip)]
    turn: u32,
}
struct Running {
    conversation: String,
    id: u32,
    cancel: CancellationToken,
    commands: mpsc::Sender<SensorCommand>,
    job: JoinHandle<()>,
}

impl Sessions {
    pub async fn while_idle(
        &self,
        install: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let running = self.0.lock().await;
        if running.as_ref().is_some_and(|r| !r.job.is_finished()) {
            return Err("请先结束实时学习".into());
        }
        install()
    }

    pub async fn close(&self) {
        let mut lock = self.0.lock().await;
        if let Some(old) = lock.take() {
            old.cancel.cancel();
            let _ = old.job.await;
        }
    }
}

/// The session's speech switch: cancelled while the student's audio is off.
pub(crate) fn speech_token(enabled: bool) -> CancellationToken {
    let token = CancellationToken::new();
    if !enabled {
        token.cancel();
    }
    token
}

/// Sends a turn's events with its number, the way every live event goes out.
fn turn_notify(app: &AppHandle, id: u32, turn: u32, anchor: String) -> Notify {
    let app = app.clone();
    Arc::new(move |kind: &str, mut data: Value| {
        if kind == "transcript" {
            data["anchor"] = json!(anchor);
        }
        if !crate::tutor_turn::global_event(&app, kind, &data) {
            notify(&app, id, turn, kind, data);
        }
    })
}

fn notify(app: &AppHandle, id: u32, turn: u32, kind: &str, data: Value) {
    let _ = app.emit_to(
        "main",
        "tutor",
        json!({"session":id,"turn":turn,"kind":kind,"data":data}),
    );
}

/// Logs what the sensors did, without the words, pictures or sound.
fn log_sensor_event(data: &Value, stats_logged: &mut Option<std::time::Instant>) {
    let kind = data["kind"].as_str().unwrap_or("");
    match kind {
        "ready" | "camera" => {
            crate::diag!("sensors", "{kind} {}", data["name"].as_str().unwrap_or(""))
        }
        "camera_error" | "mic_error" | "error" => {
            crate::diag!(
                "sensors",
                "{kind}: {}",
                data["message"].as_str().unwrap_or("")
            )
        }
        "camera_stats" => {
            // Every two seconds from the camera; once a minute is enough here.
            if stats_logged.is_none_or(|t| t.elapsed().as_secs() >= 60) {
                *stats_logged = Some(std::time::Instant::now());
                crate::diag!(
                    "camera",
                    "{}x{} at {:.1} fps",
                    data["width"],
                    data["height"],
                    data["fps"].as_f64().unwrap_or(0.)
                );
            }
        }
        "listening" => {
            let wake = match data["wake"].as_str().unwrap_or("") {
                how @ ("manual" | "follow" | "gesture" | "text") => how,
                // The wake word itself may be a name the family chose.
                _ => "keyword",
            };
            crate::diag!("voice", "listening ({wake})");
        }
        "utterance" => {
            let bytes = data["wav"].as_str().map_or(0, str::len) * 3 / 4;
            crate::diag!(
                "voice",
                "utterance {:.1}s, end detected after {} ms",
                bytes.saturating_sub(44) as f64 / 32000.,
                data["endpoint_ms"]
            );
        }
        "typed" => crate::diag!("chat", "typed question"),
        "empty" | "camera_off" | "mic_off" | "example" => crate::diag!("sensors", "{kind}"),
        _ => {}
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct LiveOptions {
    options: Options,
    camera: String,
    resolution: String,
    whole_view: String,
    image_style: String,
    auto_exposure: String,
    microphone: String,
    camera_off: bool,
    mic_off: bool,
    tts_off: bool,
    gesture_wake: bool,
    custom_wake: String,
    wake_profiles: Vec<crate::sensors::enrollment::WakeProfile>,
    conversation_id: String,
}

#[tauri::command]
pub async fn list_devices() -> Result<Value, String> {
    tokio::task::spawn_blocking(crate::sensors::devices)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_camera_modes(camera: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || crate::sensors::camera_modes(&camera))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn start_session(
    app: AppHandle,
    state: State<'_, Sessions>,
    id: u32,
    zh: String,
    en: String,
    config: Option<LiveOptions>,
    frames: Channel<InvokeResponseBody>,
) -> Result<Value, String> {
    let mut lock = state.0.lock().await;
    if let Some(old) = lock.take() {
        old.cancel.cancel();
        let _ = old.job.await;
    }
    let mut config = config.unwrap_or_default();
    let names = crate::sensors::active_wake_words(&zh, &en, &config.custom_wake);
    config.options.wake_words = names;
    let cloud = Cloud::new(std::mem::take(&mut config.options)).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    {
        let camera = !config.camera_off && std::env::var_os("STUDYPAL_TEST_VIDEO").is_none();
        let mic = !config.mic_off && std::env::var_os("STUDYPAL_TEST_WAV").is_none();
        tokio::task::spawn_blocking(move || {
            // Request from the UI app. The sensor child reports denied devices independently.
            if camera {
                let _ = crate::native::permission(true, true);
            }
            if mic {
                let _ = crate::native::permission(false, true);
            }
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    cmd.arg("--sensors")
        .kill_on_drop(true)
        .env_remove("DEEPSEEK_API_KEY");
    #[cfg(windows)]
    cmd.env("OPENCV_VIDEOIO_MSMF_ENABLE_HW_TRANSFORMS", "0");
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.args([
        "--zh",
        &zh,
        "--en",
        &en,
        "--custom-wake",
        &config.custom_wake,
        "--wake-profiles",
        &serde_json::to_string(&config.wake_profiles).map_err(|e| e.to_string())?,
        "--camera",
        &config.camera,
        "--resolution",
        &config.resolution,
        "--whole-view",
        &config.whole_view,
        "--image-style",
        &config.image_style,
        "--auto-exposure",
        &config.auto_exposure,
        "--microphone",
        &config.microphone,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    crate::diag!(
        "session",
        "start: camera {} ({}, {}, style {}, exposure {}), microphone {}, camera {}, mic {}, speech {}, gesture wake {}, custom wake word {}, {} trained wake profiles",
        if config.camera.is_empty() { "default" } else { &config.camera },
        config.resolution,
        config.whole_view,
        config.image_style,
        config.auto_exposure,
        if config.microphone.is_empty() { "default" } else { &config.microphone },
        if config.camera_off { "off" } else { "on" },
        if config.mic_off { "off" } else { "on" },
        if config.tts_off { "off" } else { "on" },
        config.gesture_wake,
        !config.custom_wake.trim().is_empty(),
        config.wake_profiles.len()
    );
    if config.camera_off {
        cmd.arg("--camera-off");
    }
    if config.mic_off {
        cmd.arg("--mic-off");
    }
    if config.gesture_wake {
        cmd.args(["--gesture-wake", "on"]);
    }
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
    let mut child = cmd.spawn().map_err(|e| {
        crate::diag!("session", "sensors failed to start: {e}");
        format!("采集进程启动失败：{e}")
    })?;
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(async move {
            // Library warnings and device errors. Capped so a noisy driver cannot flood the log.
            let mut lines = BufReader::new(stderr).lines();
            let mut count = 0;
            while let Ok(Some(line)) = lines.next_line().await {
                if count < 200 && !line.trim().is_empty() {
                    crate::diag!("sensors-stderr", "{line}");
                }
                count += 1;
            }
            if count > 200 {
                crate::diag!("sensors-stderr", "{} more lines not logged", count - 200);
            }
        });
    }
    let (commands, rx) = mpsc::channel(16);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let conversation = config.conversation_id.clone();
    let db = app.state::<crate::conversations::Database>();
    let active = db.bind(&conversation, String::new()).await?;
    let mut probe = cloud.clone();
    probe.bind(active);
    if crate::tutor_turn::selection(probe.options())?
        .reasoning
        .enabled()
    {
        crate::conversations::turn::warn(&app, &conversation).await?;
    }
    let save_camera = db.begin_live(conversation.clone()).await?;
    let job = tokio::spawn(async move {
        if let Err(e) = run(
            &app,
            id,
            child,
            cloud,
            (
                config.conversation_id,
                speech_token(!config.tts_off),
                frames,
            ),
            rx,
            token,
        )
        .await
        {
            crate::diag!("session", "ended with error: {e:#}");
            notify(&app, id, 0, "fatal", json!({"message":e.to_string()}));
        } else {
            crate::diag!("session", "stopped");
        }
        app.state::<crate::conversations::Database>()
            .end_live(&app)
            .await;
    });
    *lock = Some(Running {
        conversation,
        id,
        cancel,
        commands,
        job,
    });
    Ok(json!({"save_camera":save_camera}))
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
    value: Option<String>,
    attachments: Option<Vec<Attachment>>,
) -> Result<(), String> {
    if ![
        "ask",
        "follow",
        "idle",
        "finish",
        "camera_off",
        "camera_on",
        "mic_off",
        "mic_on",
        "tts_off",
        "tts_on",
        "gesture_on",
        "gesture_off",
        "text",
        "example",
        "speaking",
        "quiet",
        "stop",
        "preview_on",
        "preview_off",
    ]
    .contains(&action.as_str())
    {
        return Err("未知采集命令".into());
    }
    let lock = state.0.lock().await;
    let running = lock.as_ref().filter(|r| r.id == id).ok_or("会话已结束")?;
    let attachments = attachments.unwrap_or_default();
    validate_attachments(&attachments).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    if matches!(action.as_str(), "mic_on" | "camera_on") {
        let camera = action == "camera_on";
        tokio::task::spawn_blocking(move || crate::native::permission(camera, true))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
    }
    let command = SensorCommand {
        attachments,
        action,
        value: value.unwrap_or_default(),
        turn,
    };
    running
        .commands
        .send(command)
        .await
        .map_err(|_| "采集进程已退出".into())
}

/// Ends the running turn: cancels its token (stopping a passage read aloud in the
/// background), drops its job, and gives the next turn a new token.
fn interrupt(
    token: &mut CancellationToken,
    session: &CancellationToken,
    jobs: &mut JoinSet<(u32, Outcome)>,
) -> CancellationToken {
    token.cancel();
    jobs.abort_all();
    *token = session.child_token();
    token.clone()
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
    context: (String, CancellationToken, Channel<InvokeResponseBody>),
    mut commands: mpsc::Receiver<SensorCommand>,
    cancel: CancellationToken,
) -> Result<()> {
    let mut input = child.stdin.take().context("无法控制麦克风")?;
    let mut lines = BufReader::new(child.stdout.take().context("无法读取采集事件")?).lines();
    let mut turn = 0;
    let mut jobs: JoinSet<(u32, Outcome)> = JoinSet::new();
    let (conversation, mut speech, frames) = context;
    // The running turn's own token. Ending a turn cancels it before its job is
    // dropped, so a passage being read aloud in the background stops with it.
    let mut turn_cancel = cancel.child_token();
    let mut typed_reply = false;
    let mut typed_files = std::collections::VecDeque::new();
    let mut stats_logged = None;
    let result:Result<()> = async {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                Some(command) = commands.recv() => {
                    if command.action == "tts_off" {
                        speech.cancel();
                        continue;
                    }
                    if command.action == "tts_on" {
                        if speech.is_cancelled() {
                            speech = CancellationToken::new();
                        }
                        continue;
                    }
                    // The person stopped the answer: drop it and its remaining speech.
                    if command.action == "stop" {
                        interrupt(&mut turn_cancel, &cancel, &mut jobs);
                        turn += 1;
                        crate::diag!("chat", "answer stopped by the person");
                        notify(app,id,turn,"stopped",json!({}));
                        continue;
                    }
                    if command.action != "follow" || command.turn == turn {
                        let mut line=serde_json::to_vec(&command)?;
                        line.push(b'\n');
                        input.write_all(&line).await?;
                        if command.action == "text" && !command.value.trim().is_empty() { typed_files.push_back(command.attachments); }
                    }
                }
                Some(result) = jobs.join_next(), if !jobs.is_empty() => {
                    if let Ok((tag, result)) = result {
                        if tag != turn { continue; }
                        match result {
                            Ok(Some(_)) => {
                                notify(app,id,turn,"complete",json!({}));
                            }
                            Ok(None) => {}
                            Err(message) => {
                                crate::diag!("chat", "answer failed: {message}");
                                notify(app,id,turn,"error",json!({"code":"internal","message":message}))
                            }
                        }
                    }
                }
                line = lines.next_line() => {
                    let line = line?.context("采集进程已退出")?;
                    let data:Value = serde_json::from_str(&line).context("无法读取采集事件")?;
                    log_sensor_event(&data, &mut stats_logged);
                    match data["kind"].as_str().unwrap_or("") {
                        "error" => anyhow::bail!("{}",data["message"].as_str().unwrap_or("采集失败")),
                        "listening" => {
                            typed_reply=false;
                            interrupt(&mut turn_cancel, &cancel, &mut jobs);
                            turn += 1;
                            notify(app,id,turn,"listening",data);
                        }
                        "typed" => {
                            let token = interrupt(&mut turn_cancel, &cancel, &mut jobs);
                            turn+=1;
                            typed_reply=true;
                            let mut scene:Scene=serde_json::from_value(data["scene"].clone())?;
                            scene.attachments=typed_files.pop_front().unwrap_or_default();
                            let question=data["text"].as_str().unwrap_or("").to_owned();
                            notify(app,id,turn,"listening",json!({"wake":"text"}));
                            notify(app,id,turn,"scene",json!({"page":scene.page,"roi":scene.roi,"endpoint_ms":0}));
                            let anchor=studypal_harness::store::new_id();
                            notify(app,id,turn,"transcript",json!({"text":question,"ms":0,"anchor":anchor}));
                            let (client,handle)=(cloud.clone(),app.clone());
                            let voice = Voice { queue: cloud.speech_queue(), mute: speech.clone() };
                            let (tag, conversation) = (turn, conversation.clone());
                            jobs.spawn(async move {
                                let recorder = crate::developer_panel::recorder(&handle, &client.keys());
                                let db = handle.state::<crate::conversations::Database>();
                                let mut client=client;
                                match db.bind(&conversation,anchor.clone()).await {
                                    Ok(active)=>client.bind(active),
                                    Err(e)=>return (tag,Err(e)),
                                }
                                let prior = match db.history(&conversation).await {
                                    Ok(turns) => turns,
                                    Err(e) => return (tag, Err(e)),
                                };
                                let live = Live { cloud: &client, conversation: &conversation, scene: &scene, history: &prior, voice: Some(voice), notify: turn_notify(&handle,id,tag,anchor), recorder: recorder.clone(), cancel: &token };
                                let outcome = live_turn::typed(live, &question).await;
                                if recorder.is_some() { let _ = handle.emit("developer-turn", ()); }
                                (tag, outcome)
                            });
                        }
                        "mic_off" if !typed_reply => {
                            interrupt(&mut turn_cancel, &cancel, &mut jobs);
                            turn+=1;
                            notify(app,id,turn,"mic_off",data);
                        }
                        "utterance" => {
                            let clip:Utterance = serde_json::from_value(data)?;
                            notify(app,id,turn,"scene",json!({"page":clip.scene.page,"roi":clip.scene.roi,"endpoint_ms":clip.endpoint_ms}));
                            let anchor=studypal_harness::store::new_id();
                            let wav = STANDARD.decode(&clip.wav)?;
                            let (client, handle) = (cloud.clone(),app.clone());
                            let voice = Voice { queue: cloud.speech_queue(), mute: speech.clone() };
                            let (tag, conversation, token) = (turn, conversation.clone(), turn_cancel.clone());
                            jobs.spawn(async move {
                                let recorder = crate::developer_panel::recorder(&handle, &client.keys());
                                let db = handle.state::<crate::conversations::Database>();
                                let mut client=client;
                                match db.bind(&conversation,anchor.clone()).await {
                                    Ok(active)=>client.bind(active),
                                    Err(e)=>return (tag,Err(e)),
                                }
                                let prior = match db.history(&conversation).await {
                                    Ok(turns) => turns,
                                    Err(e) => return (tag, Err(e)),
                                };
                                let live = Live { cloud: &client, conversation: &conversation, scene: &clip.scene, history: &prior, voice: Some(voice), notify: turn_notify(&handle,id,tag,anchor), recorder: recorder.clone(), cancel: &token };
                                let outcome = live_turn::spoken(live, wav, clip.endpoint_ms).await;
                                if recorder.is_some() { let _ = handle.emit("developer-turn", ()); }
                                (tag, outcome)
                            });
                        }
                        // Preview frames go to the page as raw JPEG bytes. As base64 text in
                        // an event, each frame was copied several times inside the WebView,
                        // which at 4K left gigabytes of garbage between collections.
                        "preview" => {
                            let image = data["image"].as_str().and_then(|url| url.split_once(","));
                            if let Some((_, encoded)) = image {
                                if let Ok(bytes) = STANDARD.decode(encoded) {
                                    let _ = frames.send(InvokeResponseBody::Raw(bytes));
                                }
                            }
                        }
                        kind => notify(app,id,turn,kind,data.clone()),
                    }
                }
            }
        }
        Ok(())
    }.await;
    interrupt(&mut turn_cancel, &cancel, &mut jobs);
    drop(input);
    if tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn interrupting_cancels_the_turn_and_gives_a_fresh_token() {
        // The running turn sees its token cancelled (so read_aloud stops too), its job is
        // gone, and the next turn gets a new token that the session still owns.
        let session = CancellationToken::new();
        let mut token = session.child_token();
        let running = token.clone();
        let mut jobs: JoinSet<(u32, Outcome)> = JoinSet::new();
        jobs.spawn(async {
            std::future::pending::<()>().await;
            (1, Ok(None))
        });
        let next = interrupt(&mut token, &session, &mut jobs);
        assert!(running.is_cancelled());
        assert!(!next.is_cancelled());
        assert!(matches!(jobs.join_next().await, Some(Err(e)) if e.is_cancelled()));
        session.cancel();
        assert!(next.is_cancelled() && token.is_cancelled());
    }
}

impl Sessions {
    pub async fn is_live(&self, chat: &str) -> bool {
        self.0
            .lock()
            .await
            .as_ref()
            .is_some_and(|r| r.conversation == chat && !r.cancel.is_cancelled())
    }
}
