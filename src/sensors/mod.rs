mod audio;
pub use audio::active_wake_words;
mod camera;
mod dwell;
mod enhance;
pub mod enrollment;
mod exposure;
mod hands;
pub mod lab;
mod orientation;
mod paper;
#[cfg(test)]
mod tests;
mod vision;
use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(windows)]
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

/// Seconds after StudyPal stops speaking during which its echo may still reach the microphone.
const ECHO_TAIL: f64 = 0.8;

#[cfg(windows)]
pub struct Apartment(bool);
#[cfg(windows)]
impl Apartment {
    pub fn new() -> Result<Self> {
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Ok(Self(true)),
            Err(e) if e.code().0 as u32 == 0x80010106 => Ok(Self(false)), // RPC_E_CHANGED_MODE
            Err(e) => Err(e.into()),
        }
    }
}
#[cfg(windows)]
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() }
        }
    }
}
fn models() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(contents) = crate::native::contents() {
        return contents.join("Resources/models");
    }
    if cfg!(debug_assertions) {
        crate::chat::root().join("local-data/models")
    } else {
        crate::chat::root().join("models")
    }
}
pub fn devices() -> Result<Value> {
    Ok(json!({"camera":camera::names()?,"microphone":audio::microphones()?}))
}
/// Resolutions to offer for a camera, or for the default one when the name is empty.
pub fn camera_modes(name: &str) -> Result<Value> {
    Ok(json!(camera::usable(camera::modes(name)?)))
}
pub fn emit(kind: &str, mut body: Value) {
    body["kind"] = kind.into();
    let mut out = std::io::stdout().lock();
    if serde_json::to_writer(&mut out, &body).is_err()
        || out.write_all(b"\n").and_then(|_| out.flush()).is_err()
    {
        std::process::exit(0)
    }
}
pub fn run() -> Result<()> {
    // Set before OpenCV starts Media Foundation or launches capture threads.
    #[cfg(windows)]
    std::env::set_var("OPENCV_VIDEOIO_MSMF_ENABLE_HW_TRANSFORMS", "0");
    opencv::core::set_num_threads(3)?;
    #[cfg(target_os = "macos")]
    if std::env::args().nth(2).as_deref() == Some("--self-check") {
        vision::Flow::new()?;
        audio::Keywords::new("小派", "Hey Pal", "")?;
        return Ok(());
    }
    let mut args = std::env::args().skip(2);
    let mut opts = HashMap::new();
    while let Some(flag) = args.next() {
        let value = if flag.ends_with("-off") {
            String::new()
        } else {
            args.next().context("缺少采集参数")?
        };
        opts.insert(flag, value);
    }
    let arg = |f: &str| opts.get(f).map(String::as_str).unwrap_or("");
    let path = |f: &str| opts.get(f).map(Path::new);
    let origin = Instant::now();
    let clock = || origin.elapsed().as_secs_f64();
    let (tx, rx) = mpsc::channel();
    let eof = Arc::new(AtomicBool::new(false));
    let done = eof.clone();
    thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(msg) = serde_json::from_str::<Value>(&l) {
                if tx.send(msg).is_err() {
                    break;
                }
            }
        }
        done.store(true, Ordering::Release);
    });
    let mut camera = None;
    let mut example = false;
    let start_camera = |name: &str, size: &str, whole: &str, style: &str, exposure: &str| {
        camera::Camera::start(
            name.to_owned(),
            camera::parse_size(size),
            whole.parse().ok(),
            (enhance::Style::parse(style), exposure != "off"),
            path("--video").map(Path::to_owned),
            arg("--rotation").parse().ok(),
            origin,
        )
    };
    if !opts.contains_key("--camera-off") {
        camera = Some(start_camera(
            arg("--camera"),
            arg("--resolution"),
            arg("--whole-view"),
            arg("--image-style"),
            arg("--auto-exposure"),
        ))
    } else {
        emit("camera_off", json!({}));
    }
    let start_mic = |selected: &str| -> Option<(audio::Input, audio::Wake)> {
        let create = || -> Result<_> {
            let i = audio::Input::open(selected, path("--wav"), path("--follow-wav"))?;
            let profiles: Vec<audio::WakeProfile> =
                serde_json::from_str(arg("--wake-profiles")).unwrap_or_default();
            let w = audio::Keywords::new(arg("--zh"), arg("--en"), arg("--custom-wake"))?
                .detector(&i.name, &profiles)?;
            Ok((i, w))
        };
        match create() {
            Ok((i, w)) => {
                emit("ready", json!({"name":i.name}));
                Some((i, w))
            }
            Err(e) => {
                emit("mic_error", json!({"message":format!("{e:#}")}));
                None
            }
        }
    };
    let mut mic = if !opts.contains_key("--mic-off") {
        start_mic(arg("--microphone"))
    } else {
        emit("mic_off", json!({}));
        None
    };
    let mut recorder = audio::Recorder::new();
    // While StudyPal speaks, and briefly after, the microphone hears its voice.
    // Wake words are ignored then, so a reply that says one cannot wake it again.
    let mut speaking = false;
    let mut quiet_from = 0.;
    let mut was_muted = false;
    let mut gesture_enabled = arg("--gesture-wake") == "on";
    let mut preview = camera::PREVIEW_SIDE;
    let mut pointed_scene = None;
    if let Some(cam) = &camera {
        cam.set_gesture(gesture_enabled && mic.is_some(), clock());
    }
    let mut next_meter = 0.;
    let scene = |cam: &Option<camera::Camera>, t: f64, ex: bool| {
        let mut s = cam
            .as_ref()
            .map(|c| c.scene(t, clock()))
            .unwrap_or_else(|| json!({"page":null,"roi":null,"page_id":0}));
        s["example"] = ex.into();
        s
    };
    while !eof.load(Ordering::Acquire) {
        for msg in rx.try_iter() {
            let cmd = msg["action"].as_str().unwrap_or("");
            let value = msg["value"].as_str().unwrap_or("");
            let now = clock();
            match cmd {
                "ask" => {
                    if let Some((_, w)) = &mut mic {
                        pointed_scene = None;
                        recorder.arm(now, false);
                        w.reset();
                        emit("listening", json!({"wake":"manual"}));
                    }
                }
                "follow" => {
                    if let Some((i, _)) = &mut mic {
                        recorder.follow_until = now + 7.;
                        i.follow();
                    }
                }
                "idle" => recorder.follow_until = 0.,
                "speaking" => speaking = true,
                "quiet" => {
                    speaking = false;
                    quiet_from = now + ECHO_TAIL;
                }
                // The user tapped stop: transcribe what has been said so far.
                "finish" => {
                    if let Some((_, w)) = &mut mic {
                        let started = recorder.started;
                        if deliver(recorder.finish(now)?, &mut pointed_scene, || {
                            scene(&camera, started, example)
                        }) {
                            w.reset();
                        }
                    }
                }
                "camera_on" | "camera_off" | "example" => {
                    drop(camera.take());
                    pointed_scene = None;
                    example = cmd == "example";
                    if cmd == "camera_on" {
                        let mut part = value.split('\n');
                        let mut next = || part.next().unwrap_or("");
                        let cam = start_camera(next(), next(), next(), next(), next());
                        cam.set_gesture(gesture_enabled && mic.is_some(), now);
                        cam.set_preview(preview);
                        camera = Some(cam);
                    } else {
                        emit("camera_off", json!({}));
                        if example {
                            emit("example", json!({}));
                        }
                    }
                }
                "mic_on" | "mic_off" => {
                    pointed_scene = None;
                    if let Some(cam) = &camera {
                        cam.set_gesture(false, now);
                    }
                    drop(mic.take());
                    recorder = audio::Recorder::new();
                    if cmd == "mic_on" {
                        mic = start_mic(value);
                        if let Some(cam) = &camera {
                            cam.set_gesture(gesture_enabled && mic.is_some(), clock());
                        }
                    } else {
                        emit("mic_off", json!({}));
                    }
                }
                // The window is hidden, or shown again. The value is the size to show the
                // picture at, in pixels.
                "preview_on" | "preview_off" => {
                    preview = match cmd {
                        "preview_on" => value
                            .parse()
                            .map_or(camera::PREVIEW_SIDE, |side: i32| side.clamp(320, 4096)),
                        _ => 0,
                    };
                    if let Some(cam) = &camera {
                        cam.set_preview(preview);
                    }
                }
                "gesture_on" | "gesture_off" => {
                    gesture_enabled = cmd == "gesture_on";
                    if let Some(cam) = &camera {
                        cam.set_gesture(gesture_enabled && mic.is_some(), now);
                    }
                }
                "text" if !value.trim().is_empty() => {
                    pointed_scene = None;
                    recorder = audio::Recorder::new();
                    if let Some((_, w)) = &mut mic {
                        w.reset()
                    }
                    emit(
                        "typed",
                        json!({"text":value.chars().take(5000).collect::<String>(),"scene":scene(&camera,now,example)}),
                    );
                }
                _ => {}
            }
        }
        let Some((input, wake)) = &mut mic else {
            thread::sleep(Duration::from_millis(15));
            continue;
        };
        let Some(block) = input.read() else { continue };
        let now = clock();
        if now >= next_meter {
            emit("meter", json!({"level":(audio::energy(&block)*5.).min(1.)}));
            next_meter = now + if recorder.recording() { 0.04 } else { 0.12 };
        }
        let gesture = camera.as_ref().and_then(|cam| cam.take_gesture(now));
        let muted = speaking || now < quiet_from;
        if was_muted && !muted {
            // Drop what the detector heard of StudyPal's own voice.
            wake.reset();
        }
        was_muted = muted;
        if muted && !recorder.recording() {
            // StudyPal's own voice must not lead the next question.
            recorder.forget();
        }
        if !recorder.recording() {
            let source = if gesture.is_some() {
                Some("gesture".to_owned())
            } else {
                wake.feed(&block).filter(|_| !muted)
            };
            if let Some(word) = source {
                pointed_scene = gesture;
                wake.reset();
                recorder.arm(now, true);
                emit("listening", json!({"wake":word}));
            }
        }
        let started = recorder.started;
        if deliver(recorder.feed(block, now)?, &mut pointed_scene, || {
            scene(&camera, started, example)
        }) {
            wake.reset();
        }
    }
    Ok(())
}

/// Reports a recorder event. Returns true when an utterance was sent for transcription.
fn deliver(
    event: Option<audio::Event>,
    pointed_scene: &mut Option<Value>,
    scene: impl FnOnce() -> Value,
) -> bool {
    match event {
        Some(audio::Event::Listening) => emit("listening", json!({"wake":"follow"})),
        Some(audio::Event::Empty) => {
            *pointed_scene = None;
            emit("empty", json!({}));
        }
        Some(audio::Event::Utterance(data, ms)) => {
            emit(
                "utterance",
                json!({"wav":STANDARD.encode(data),"scene":pointed_scene.take().unwrap_or_else(scene),"endpoint_ms":ms}),
            );
            return true;
        }
        None => {}
    }
    false
}
