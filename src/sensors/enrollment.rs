pub use super::audio::WakeProfile;
use super::audio::{energy, Input, Keywords, Samples, BLOCK};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, State};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct Recordings(Mutex<Option<(u32, CancellationToken)>>);

#[tauri::command]
pub async fn validate_wake_words(zh: String, en: String, custom: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || Keywords::new(&zh, &en, &custom).map(|_| ()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_wake_sample(state: State<'_, Recordings>, id: u32) {
    if let Some((_, token)) = state
        .0
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(active, _)| *active == id)
    {
        token.cancel();
    }
}

#[derive(Deserialize)]
pub struct Request {
    zh: String,
    en: String,
    custom: String,
    phrase: String,
    microphone: String,
    profiles: Vec<WakeProfile>,
    previous: Vec<Trial>,
}

#[derive(Serialize, Deserialize)]
pub struct Trial {
    microphone: String,
    hits: [bool; 3],
    noise_hits: [bool; 3],
}

#[derive(Serialize)]
pub struct Assessment {
    trial: Trial,
    verified: Option<WakeProfile>,
}

fn check(cancel: &CancellationToken) -> Result<()> {
    ensure!(!cancel.is_cancelled(), "录入已取消");
    Ok(())
}

fn capture(
    input: &mut Input,
    events: &Channel<&str>,
    cancel: &CancellationToken,
) -> Result<(Vec<Samples>, Vec<Samples>)> {
    let start = Instant::now();
    let mut ambient = Vec::new();
    while ambient.len() < 25 {
        check(cancel)?;
        ensure!(
            start.elapsed() < Duration::from_secs(3),
            "麦克风没有返回音频"
        );
        if let Some(block) = input.read() {
            ambient.push(block);
        }
    }
    let mut rms: Vec<f32> = ambient.iter().map(energy).collect();
    rms.sort_by(f32::total_cmp);
    let floor = rms[rms.len() / 2];
    let onset = (floor * 2.4).max(0.002);
    let offset = (floor * 1.6).max(0.0015);
    events.send("listen")?;
    let mut clip = Vec::new();
    let mut voiced = 0;
    let mut quiet = 0;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(7) {
        check(cancel)?;
        let Some(block) = input.read() else { continue };
        let level = energy(&block);
        clip.push(block);
        if level >= if voiced == 0 { onset } else { offset } {
            voiced += 1;
            quiet = 0;
        } else {
            quiet += 1;
        }
        if voiced > 0 && quiet >= 32 {
            if voiced >= 6 {
                break;
            }
            voiced = 0;
        }
        if voiced == 0 && clip.len() > 20 {
            clip.remove(0);
        }
    }
    ensure!(voiced >= 6, "没有录到清晰的唤醒词，请靠近麦克风再试。");
    let clipped = clip.iter().flatten().filter(|x| x.abs() >= 0.985).count();
    ensure!(
        clipped * 100 < clip.len() * BLOCK,
        "录音有削波，请离麦克风稍远一些再试。"
    );
    Ok((ambient, clip))
}

// Reject presets that fired on any room-tone recording. Prefer the preset
// with the most training hits, breaking ties in favour of the strictest.
fn choose<'a>(trials: impl IntoIterator<Item = &'a Trial>) -> Option<usize> {
    let mut hits = [0; 3];
    let mut noise = [false; 3];
    for trial in trials {
        for i in 0..3 {
            hits[i] += usize::from(trial.hits[i]);
            noise[i] |= trial.noise_hits[i];
        }
    }
    (0..3)
        .filter(|&i| hits[i] >= 3 && !noise[i])
        .max_by_key(|&i| (hits[i], 2 - i))
}

fn detects(
    model: &mut super::audio::Wake,
    audio: &[Samples],
    tag: &str,
    cancel: &CancellationToken,
) -> Result<bool> {
    model.reset();
    for block in audio.iter().chain(std::iter::repeat_n(&[0.; BLOCK], 45)) {
        check(cancel)?;
        if let Some(hit) = model.feed(block) {
            if hit == tag {
                return Ok(true);
            }
            model.reset();
        }
    }
    Ok(false)
}

fn assess(
    request: Request,
    events: Channel<&str>,
    cancel: CancellationToken,
) -> Result<Assessment> {
    let _apartment = super::Apartment::new()?;
    let keywords = Keywords::new(&request.zh, &request.en, &request.custom)?;
    let tag = keywords
        .tag(&request.phrase)
        .context("请选择要训练的唤醒词")?;
    ensure!(request.previous.len() < 5, "录入次数有误");
    let replay = std::env::var_os("STUDYPAL_TEST_WAV").map(PathBuf::from);
    let mut input = Input::open(&request.microphone, replay.as_deref(), None)?;
    let mic = input.name.clone();
    ensure!(
        request.previous.iter().all(|t| t.microphone == mic),
        "麦克风已改变，请重新开始训练。"
    );
    let (ambient, clip) = capture(&mut input, &events, &cancel)?;
    drop(input);
    events.send("check")?;
    let last = request.previous.len() == 4;
    let selected = if last {
        Some(choose(&request.previous).context("样本差异过大，请重新开始训练。")?)
    } else {
        None
    };
    let mut trial = Trial {
        microphone: mic.clone(),
        hits: [false; 3],
        noise_hits: [false; 3],
    };
    let mut profiles = request.profiles;
    let mut profile = WakeProfile {
        phrase: request.phrase,
        microphone: mic,
        level: 1,
    };
    profiles.push(profile.clone());
    for level in 0..3 {
        if selected.is_some_and(|s| s != level) {
            continue;
        }
        check(&cancel)?;
        profiles.last_mut().unwrap().level = level;
        let mut model = keywords.detector(&profile.microphone, &profiles)?;
        trial.noise_hits[level] = detects(&mut model, &ambient, tag, &cancel)?;
        trial.hits[level] = detects(&mut model, &clip, tag, &cancel)?;
    }
    ensure!(
        (0..3).any(|i| trial.hits[i] && !trial.noise_hits[i]),
        "未能确认唤醒词，请自然地再说一次。"
    );
    if request.previous.len() == 3 {
        ensure!(
            choose(request.previous.iter().chain([&trial])).is_some(),
            "样本差异过大，请重新开始训练。"
        );
    }
    Ok(Assessment {
        trial,
        verified: selected.map(|level| {
            profile.level = level;
            profile
        }),
    })
}

#[tauri::command]
pub async fn record_wake_sample(
    state: State<'_, Recordings>,
    id: u32,
    request: Request,
    events: Channel<&'static str>,
) -> Result<Assessment, String> {
    let cancel = CancellationToken::new();
    {
        let mut active = state.0.lock().unwrap();
        if active.is_some() {
            return Err("麦克风正在录入".into());
        }
        *active = Some((id, cancel.clone()));
    }
    let result = tokio::task::spawn_blocking(move || assess(request, events, cancel)).await;
    state.0.lock().unwrap().take();
    result
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calibration_scores_real_detections_and_rejects_noise() {
        let mut trials: Vec<_> = (0..4)
            .map(|_| Trial {
                microphone: String::new(),
                hits: [false, true, true],
                noise_hits: [false; 3],
            })
            .collect();
        assert_eq!(choose(&trials), Some(1));
        trials[0].noise_hits[1] = true;
        assert_eq!(choose(&trials), Some(2));
        trials[1].hits[2] = false;
        trials[2].hits[2] = false;
        assert_eq!(choose(&trials), None);
    }
}
