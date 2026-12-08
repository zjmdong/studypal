pub use super::audio::WakeProfile;
use super::audio::{energy, Input, Keywords, Samples, Wake, BLOCK};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::{
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, State};
use tokio_util::sync::CancellationToken;
use webrtc_vad::{SampleRate, Vad, VadMode};

#[derive(Default)]
pub struct Recordings(Mutex<Option<(u32, CancellationToken)>>);

impl Recordings {
    pub fn stop(&self) {
        if let Some((_, token)) = self.0.lock().unwrap().as_ref() {
            token.cancel();
        }
    }
}

#[tauri::command]
pub async fn validate_wake_words(zh: String, en: String, custom: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || Keywords::new(&zh, &en, &custom).map(|_| ()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_wake_training(state: State<'_, Recordings>, id: u32) {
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
}

#[derive(Serialize)]
pub struct Progress {
    step: usize,
    phase: &'static str,
    message: &'static str,
}

fn check(cancel: &CancellationToken) -> Result<()> {
    ensure!(!cancel.is_cancelled(), "录入已取消");
    Ok(())
}

fn next_block(input: &mut Input, cancel: &CancellationToken) -> Result<Samples> {
    let waiting = Instant::now();
    loop {
        check(cancel)?;
        if let Some(block) = input.read() {
            return Ok(block);
        }
        ensure!(
            waiting.elapsed() < Duration::from_secs(3),
            "麦克风没有返回音频"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

enum Utterance {
    Speech(Vec<Samples>),
    Retry(&'static str),
}

struct SpeechGate {
    vad: Vad,
    floor: f32,
    levels: VecDeque<f32>,
    await_pause: bool,
}

impl SpeechGate {
    fn new(floor: f32) -> Self {
        Self {
            vad: Vad::new_with_rate_and_mode(SampleRate::Rate16kHz, VadMode::LowBitrate),
            floor,
            levels: VecDeque::with_capacity(25),
            await_pause: false,
        }
    }

    fn voiced(&mut self, block: &Samples, recording: bool) -> bool {
        let level = energy(block);
        let pcm = block.map(|s| ((s * 3.).clamp(-1., 1.) * 32767.) as i16);
        let speech = self.vad.is_voice_segment(&pcm).unwrap_or(false);
        if self.levels.len() == 25 {
            self.levels.pop_front();
        }
        self.levels.push_back(level);
        // A steady fan can itself trip VAD. Learn its level when the last
        // half-second is stationary, even if it started midway through training.
        let steady = self.levels.len() == 25 && {
            let low = self.levels.iter().copied().fold(f32::MAX, f32::min);
            let high = self.levels.iter().copied().fold(0., f32::max);
            high <= low * 1.25 + 0.0001
        };
        if !speech || steady {
            let rate = if steady { 0.15 } else { 0.04 };
            self.floor += rate * (level - self.floor);
        }
        let ratio = if recording { 1.25 } else { 1.6 };
        speech && level > (self.floor * ratio).max(0.0006)
    }
}

// Keep the start of short words and cap each capture at seven seconds. After
// an overlong sound, require a pause so it cannot count as multiple attempts.
fn utterance(
    input: &mut Input,
    gate: &mut SpeechGate,
    cancel: &CancellationToken,
    status: impl Fn(&'static str) -> tauri::Result<()>,
) -> Result<Utterance> {
    let mut pre = VecDeque::with_capacity(16);
    let (mut idle, mut pause) = (0, 0);
    loop {
        let block = next_block(input, cancel)?;
        let voiced = gate.voiced(&block, false);
        if gate.await_pause {
            pause = if voiced { 0 } else { pause + 1 };
            if pause >= 16 {
                gate.await_pause = false;
            }
            continue;
        }
        if !voiced {
            idle += 1;
            if idle == 250 {
                status("还没听到你，请靠近麦克风说出唤醒词。")?;
            }
            if pre.len() == 16 {
                pre.pop_front();
            }
            pre.push_back(block);
            continue;
        }
        let mut clip: Vec<Samples> = pre.drain(..).collect();
        clip.push(block);
        let (mut voiced, mut quiet, mut length) = (1, 0, 1);
        while quiet < 22 {
            let block = next_block(input, cancel)?;
            length += 1;
            if gate.voiced(&block, true) {
                voiced += 1;
                if voiced == 5 {
                    status("听到了，正在录入…")?;
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
            if length >= 350 {
                gate.await_pause = true;
                return Ok(Utterance::Retry("停一下，再说一次唤醒词。"));
            }
            clip.push(block);
        }
        if voiced < 5 {
            continue;
        }
        if clip.iter().flatten().filter(|v| v.abs() >= 0.985).count() * 100 >= clip.len() * BLOCK {
            return Ok(Utterance::Retry("录音有削波，请离麦克风稍远一些再试。"));
        }
        return Ok(Utterance::Speech(clip));
    }
}

// Require three of the first four samples AND the independent final sample
// on the same noise-safe preset. Prefer the normal sensitivity on ties, then
// the responsive preset. The strict preset must earn its lower recall.
fn choose(trials: &[[bool; 3]], eligible: [bool; 3]) -> Option<usize> {
    let hits = |i: usize| trials.iter().filter(|trial| trial[i]).count();
    (0..3)
        .filter(|&i| eligible[i] && hits(i) >= 3)
        .max_by_key(|&i| (hits(i), i == 1, i == 2))
}

fn detects(
    model: &mut super::audio::Wake,
    audio: &[Samples],
    tag: &str,
    room: &[Samples],
    cancel: &CancellationToken,
) -> Result<bool> {
    model.reset();
    // The live detector has normally been listening before the speaker
    // starts. Do not count a keyword produced by room tone as a sample hit.
    for block in room.iter().cycle().take(100) {
        check(cancel)?;
        if model.feed(block).is_some() {
            return Ok(false);
        }
    }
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

fn train(
    request: Request,
    events: Channel<Progress>,
    cancel: CancellationToken,
) -> Result<WakeProfile> {
    let notify = |step, phase, message| {
        events.send(Progress {
            step,
            phase,
            message,
        })
    };
    notify(1, "prepare", "")?;
    #[cfg(windows)]
    let _apartment = super::Apartment::new()?;
    let keywords = Keywords::new(&request.zh, &request.en, &request.custom)?;
    let tag = keywords
        .tag(&request.phrase)
        .context("请选择要训练的唤醒词")?;
    let replay = std::env::var_os("STUDYPAL_TEST_WAV").map(PathBuf::from);
    let mut input = Input::open(&request.microphone, replay.as_deref(), None)?;
    let mut ambient = Vec::with_capacity(25);
    for _ in 0..25 {
        ambient.push(next_block(&mut input, &cancel)?);
    }
    let mut rms: Vec<_> = ambient.iter().map(energy).collect();
    rms.sort_by(f32::total_cmp);
    let mut gate = SpeechGate::new(rms[rms.len() / 4]);

    let mut profile = WakeProfile {
        phrase: request.phrase,
        microphone: input.name.clone(),
        level: 1,
    };
    let mut profiles = request.profiles;
    profiles.push(profile.clone());
    let mut models: Vec<Wake> = Vec::with_capacity(3);
    let mut noise_hits = [false; 3];
    for (level, noise) in noise_hits.iter_mut().enumerate() {
        check(&cancel)?;
        profiles.last_mut().unwrap().level = level;
        let mut model = keywords.detector(&input.name, &profiles)?;
        *noise = detects(&mut model, &ambient, tag, &[], &cancel)?;
        models.push(model);
    }
    ensure!(
        noise_hits.contains(&false),
        "周围声音太大，请换个安静的位置再训练。"
    );
    let mut trials = Vec::with_capacity(4);
    let mut message = "";
    loop {
        let step = trials.len() + 1;
        notify(step, "listen", message)?;
        let clip = match utterance(&mut input, &mut gate, &cancel, |hint| {
            notify(step, "listen", hint)
        })? {
            Utterance::Speech(clip) => clip,
            Utterance::Retry(reason) => {
                message = reason;
                continue;
            }
        };
        notify(step, "check", "")?;
        message = "未能确认唤醒词，请自然地再说一次。";
        if step == 5 {
            // Check the best-supported eligible model first, with the same
            // ambient lead-in as a microphone already listening on the desk.
            for room in [ambient.as_slice(), &[]] {
                let mut eligible = noise_hits.map(|noisy| !noisy);
                while let Some(level) = choose(&trials, eligible) {
                    if detects(&mut models[level], &clip, tag, room, &cancel)? {
                        profile.level = level;
                        return Ok(profile);
                    }
                    eligible[level] = false;
                }
            }
            continue;
        }
        let mut hits = [false; 3];
        for (i, model) in models.iter_mut().enumerate() {
            hits[i] = !noise_hits[i]
                && (detects(model, &clip, tag, &[], &cancel)?
                    || detects(model, &clip, tag, &ambient, &cancel)?);
        }
        if !hits.contains(&true) {
            continue;
        }
        trials.push(hits);
        message = "";
        if trials.len() == 4 && choose(&trials, [true; 3]).is_none() {
            trials.clear();
            message = "样本差异过大，请重新开始训练。";
        }
    }
}

#[tauri::command]
pub async fn train_wake_word(
    state: State<'_, Recordings>,
    id: u32,
    request: Request,
    events: Channel<Progress>,
) -> Result<WakeProfile, String> {
    let cancel = CancellationToken::new();
    {
        let mut active = state.0.lock().unwrap();
        if active.is_some() {
            return Err("麦克风正在录入".into());
        }
        *active = Some((id, cancel.clone()));
    }
    let result = tokio::task::spawn_blocking(move || train(request, events, cancel)).await;
    state.0.lock().unwrap().take();
    match &result {
        Ok(Ok(_)) => crate::diag!("wake-training", "trained"),
        Ok(Err(e)) => crate::diag!("wake-training", "not trained: {e:#}"),
        Err(e) => crate::diag!("wake-training", "stopped: {e}"),
    }
    result
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn final_sample_selects_a_supported_preset() {
        let mut trials = [[true; 3]; 4];
        assert_eq!(choose(&trials, [true; 3]), Some(1));
        assert_eq!(choose(&trials, [true, false, true]), Some(2));
        assert_eq!(choose(&trials, [false, false, true]), Some(2));
        assert_eq!(choose(&trials, [false; 3]), None);
        trials[1][2] = false;
        trials[2][2] = false;
        assert_eq!(choose(&trials, [false, false, true]), None);
    }
}
