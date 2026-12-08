use super::{emit, models};
use anyhow::{anyhow, bail, ensure, Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, Stream, StreamConfig,
};
use pinyin::ToPinyin;
use serde_json::json;
use sherpa_onnx::{KeywordSpotter, KeywordSpotterConfig, OnlineStream};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::Cursor,
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use webrtc_vad::{SampleRate, Vad, VadMode};
pub const BLOCK: usize = 320;
const RATE: u32 = 16000;
pub const MODEL: &str = "sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20";
pub type Samples = [f32; BLOCK];

pub fn microphones() -> Result<Vec<String>> {
    Ok(cpal::default_host()
        .input_devices()?
        .filter_map(|d| d.name().ok())
        .collect())
}

fn capture<T: cpal::SizedSample + Copy + 'static>(
    device: &Device,
    cfg: &StreamConfig,
    send: SyncSender<Samples>,
    convert: fn(T) -> f32,
) -> Result<Stream> {
    let mut phase = 0u64;
    let mut sum = 0.;
    let mut count = 0;
    let mut block = [0.; BLOCK];
    let mut pos = 0;
    let rate = cfg.sample_rate.0 as u64;
    let channels = cfg.channels as usize;
    // Integrate input frames over each 16 kHz interval. Carry phase across callbacks.
    let stream = device.build_input_stream(
        cfg,
        move |data: &[T], _| {
            for f in data.chunks_exact(channels) {
                let v = f.iter().map(|&s| convert(s)).sum::<f32>() / channels as f32;
                sum += v;
                count += 1;
                phase += RATE as u64;
                while phase >= rate {
                    block[pos] = if count > 0 { sum / count as f32 } else { v };
                    pos += 1;
                    if pos == BLOCK {
                        let _ = send.try_send(block);
                        pos = 0
                    }
                    phase -= rate;
                    sum = 0.;
                    count = 0;
                }
            }
        },
        |e| {
            if std::env::args().nth(1).as_deref() == Some("--sensors") {
                #[cfg(target_os = "macos")]
                if matches!(e, cpal::StreamError::DeviceNotAvailable) {
                    emit(
                        "mic_error",
                        json!({"message":"麦克风连接已断开，请重新选择设备。"}),
                    );
                    return;
                }
                emit("mic_error", json!({"message":e.to_string()}));
            } else {
                eprintln!("Microphone stream: {e}");
            }
        },
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

enum Source {
    Mic {
        _stream: Stream,
        rx: Receiver<Samples>,
    },
    Replay {
        samples: Vec<f32>,
        offset: usize,
        next: Instant,
    },
}
fn wav(path: &Path, leading: f32) -> Result<Vec<f32>> {
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    ensure!(
        spec.channels == 1 && spec.sample_rate == RATE && spec.bits_per_sample == 16,
        "需要 16 kHz 单声道 PCM16"
    );
    let mut data = vec![0.; (RATE as f32 * leading) as usize];
    for s in r.samples::<i16>() {
        data.push(s? as f32 / 32768.)
    }
    Ok(data)
}
pub struct Input {
    source: Source,
    follow: Option<Vec<f32>>,
    pub name: String,
}
impl Input {
    pub fn open(selected: &str, replay: Option<&Path>, follow: Option<&Path>) -> Result<Self> {
        if let Some(path) = replay {
            return Ok(Self {
                source: Source::Replay {
                    samples: wav(path, 2.)?,
                    offset: 0,
                    next: Instant::now(),
                },
                follow: follow.map(|p| wav(p, 0.25)).transpose()?,
                name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
            });
        }
        let host = cpal::default_host();
        #[cfg(target_os = "macos")]
        crate::native::permission(
            false,
            std::env::args().nth(1).as_deref() != Some("--sensors"),
        )?;
        let device = if selected.is_empty() {
            host.default_input_device()
        } else {
            // Older MME profiles can contain a friendly name truncated to 31 characters.
            let devices: Vec<_> = host
                .input_devices()?
                .filter_map(|d| Some((d.name().ok()?, d)))
                .collect();
            let mut matches = devices.into_iter().filter(|(name, _)| {
                name == selected || (selected.chars().count() >= 30 && name.starts_with(selected))
            });
            let first = matches.next().map(|(_, d)| d);
            ensure!(matches.next().is_none(), "麦克风名称不明确，请重新选择");
            first
        }
        .context("找不到所选麦克风")?;
        let cfg = device.default_input_config()?;
        let (tx, rx) = mpsc::sync_channel(150);
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => capture(&device, &cfg.config(), tx, |s: f32| s)?,
            cpal::SampleFormat::I16 => {
                capture(&device, &cfg.config(), tx, |s: i16| s as f32 / 32768.)?
            }
            cpal::SampleFormat::U16 => capture(&device, &cfg.config(), tx, |s: u16| {
                (s as f32 - 32768.) / 32768.
            })?,
            cpal::SampleFormat::I32 => {
                capture(&device, &cfg.config(), tx, |s: i32| s as f32 / 2147483648.)?
            }
            fmt => bail!("不支持的音频格式 {fmt:?}"),
        };
        Ok(Self {
            source: Source::Mic {
                _stream: stream,
                rx,
            },
            follow: None,
            name: device.name()?,
        })
    }
    pub fn read(&mut self) -> Option<Samples> {
        match &mut self.source {
            Source::Mic { rx, .. } => rx.recv_timeout(Duration::from_millis(25)).ok(),
            Source::Replay {
                samples,
                offset,
                next,
            } => {
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                *next += Duration::from_millis(20);
                let mut block = [0.; BLOCK];
                let len = BLOCK.min(samples.len().saturating_sub(*offset));
                block[..len].copy_from_slice(&samples[*offset..*offset + len]);
                *offset += len;
                Some(block)
            }
        }
    }
    pub fn follow(&mut self) {
        if let (
            Some(data),
            Source::Replay {
                samples, offset, ..
            },
        ) = (self.follow.take(), &mut self.source)
        {
            *samples = data;
            *offset = 0;
        }
    }
}

pub struct Wake {
    model: KeywordSpotter,
    raw: OnlineStream,
    loud: OnlineStream,
    peak: f32,
}
/// The middle preset preserves the shipped sensitivity for each language.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct WakeProfile {
    pub phrase: String,
    pub microphone: String,
    pub level: usize,
}

pub struct Keywords {
    rows: Vec<(String, String, String)>,
    custom: Option<String>,
}

/// The wake words that work: a custom one replaces the default Chinese and English words.
pub fn active_wake_words(zh: &str, en: &str, custom: &str) -> Vec<String> {
    let custom = custom.trim();
    if custom.is_empty() {
        [zh, en]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        vec![custom.to_owned()]
    }
}

impl Keywords {
    pub fn new(zh: &str, en: &str, custom: &str) -> Result<Self> {
        let path = models().join(MODEL);
        let tokens = fs::read_to_string(path.join("tokens.txt"))?;
        let allowed: HashSet<_> = tokens
            .lines()
            .filter_map(|s| s.split_whitespace().next())
            .collect();
        let dict = fs::read_to_string(path.join("en.phone"))?;
        let words: HashMap<_, _> = dict.lines().filter_map(|l| l.split_once(' ')).collect();
        let mut rows: Vec<(String, String, String)> = Vec::new();
        for (tag, phrase) in [("zh", zh), ("en", en), ("custom", custom)] {
            if tag == "custom"
                && (phrase.is_empty()
                    || rows
                        .iter()
                        .any(|(_, name, _)| name.eq_ignore_ascii_case(phrase)))
            {
                continue;
            }
            let chinese = phrase
                .chars()
                .all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            let phones = if tag == "zh" || (tag == "custom" && chinese) {
                ensure!(
                    chinese && (1..=12).contains(&phrase.chars().count()),
                    "中文唤醒词需要 1 至 12 个汉字"
                );
                let mut cn = Vec::new();
                for c in phrase.chars() {
                    let p = c.to_pinyin().context("唤醒词包含未知读音")?.with_tone();
                    let n = [
                        "zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h",
                        "j", "q", "x", "r", "z", "c", "s", "y", "w",
                    ]
                    .into_iter()
                    .find(|i| p.starts_with(i))
                    .unwrap_or("");
                    if !n.is_empty() {
                        cn.push(n)
                    }
                    let v = &p[n.len()..];
                    if !v.is_empty() {
                        cn.push(v)
                    }
                }
                cn.join(" ")
            } else {
                ensure!(
                    phrase.len() <= 48
                        && (1..=5).contains(&phrase.split(' ').count())
                        && phrase
                            .split(' ')
                            .all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphabetic())),
                    "英文唤醒词需要 1 至 5 个英文单词"
                );
                phrase
                    .split(' ')
                    .map(|w| {
                        words
                            .get(w.to_uppercase().as_str())
                            .copied()
                            .ok_or_else(|| anyhow!("唤醒模型词典中没有 {w}"))
                    })
                    .collect::<Result<Vec<_>>>()?
                    .join(" ")
            };
            ensure!(
                phones.split_whitespace().all(|p| allowed.contains(p)),
                "该唤醒词含有模型无法识别的读音"
            );
            rows.push((tag.into(), phrase.into(), phones));
        }
        let custom = Some(custom.trim().to_owned()).filter(|c| !c.is_empty());
        Ok(Self { rows, custom })
    }

    /// Every phrase is validated, but only the active ones listen.
    fn active(&self) -> impl Iterator<Item = &(String, String, String)> {
        self.rows.iter().filter(|(_, phrase, _)| {
            self.custom
                .as_ref()
                .is_none_or(|c| c.eq_ignore_ascii_case(phrase))
        })
    }

    pub fn tag(&self, phrase: &str) -> Option<&str> {
        self.active()
            .find(|(_, name, _)| name.eq_ignore_ascii_case(phrase))
            .map(|(tag, _, _)| tag.as_str())
    }

    pub fn detector(&self, mic: &str, profiles: &[WakeProfile]) -> Result<Wake> {
        use std::fmt::Write;
        let mut kws = String::new();
        for (tag, phrase, phones) in self.active() {
            let level = profiles
                .iter()
                .rev()
                .find(|p| {
                    p.microphone == mic && p.phrase.eq_ignore_ascii_case(phrase) && p.level < 3
                })
                .map_or(1, |p| p.level);
            let presets = if phrase.is_ascii() {
                [(2.6, 0.16), (3.2, 0.07), (3.6, 0.045)]
            } else {
                [(2.1, 0.25), (2.5, 0.16), (3.0, 0.09)]
            };
            let (boost, threshold) = presets[level];
            writeln!(kws, "{phones} :{boost} #{threshold} @{tag}")?;
        }
        Wake::from_keywords(kws)
    }
}
impl Wake {
    fn from_keywords(kws: String) -> Result<Self> {
        let path = models().join(MODEL);
        let mut cfg = KeywordSpotterConfig {
            keywords_buf: Some(kws),
            max_active_paths: 8,
            ..Default::default()
        };
        let model_file = |name: &str| {
            Some(
                path.join(format!("{name}-epoch-13-avg-2-chunk-8-left-64.onnx"))
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        cfg.model_config.transducer.encoder = model_file("encoder");
        cfg.model_config.transducer.decoder = model_file("decoder");
        cfg.model_config.transducer.joiner = model_file("joiner");
        cfg.model_config.tokens = Some(path.join("tokens.txt").to_string_lossy().into());
        cfg.model_config.num_threads = 1;
        let model = KeywordSpotter::create(&cfg).context("无法加载唤醒模型")?;
        let raw = model.create_stream();
        let loud = model.create_stream();
        Ok(Self {
            model,
            raw,
            loud,
            peak: 0.08,
        })
    }
    pub fn reset(&mut self) {
        self.raw = self.model.create_stream();
        self.loud = self.model.create_stream();
        self.peak = 0.08
    }
    pub fn feed(&mut self, block: &Samples) -> Option<String> {
        self.peak = block
            .iter()
            .fold((self.peak * 0.95).max(0.025), |a, v| a.max(v.abs()));
        let gain = (0.65 / self.peak).min(7.);
        let loud = block.map(|v| v * gain);
        for (stream, samples) in [(&self.raw, block), (&self.loud, &loud)] {
            stream.accept_waveform(RATE as i32, samples);
            while self.model.is_ready(stream) {
                self.model.decode(stream);
                if let Some(r) = self.model.get_result(stream) {
                    if !r.keyword.is_empty() {
                        let name = r.keyword;
                        return Some(name);
                    }
                }
            }
        }
        None
    }
}

pub enum Event {
    Listening,
    Empty,
    Utterance(Vec<u8>, u64),
}
pub fn energy(block: &Samples) -> f32 {
    (block.iter().map(|v| v * v).sum::<f32>() / BLOCK as f32).sqrt()
}
pub struct Recorder {
    // Recent blocks, each with whether it held speech above the noise floor.
    history: VecDeque<(Samples, bool)>,
    clip: Option<Vec<Samples>>,
    pub started: f64,
    after: f64,
    first: Option<f64>,
    last: Option<f64>,
    strong: f64,
    // The last breath, sigh or murmur: sound, but quieter than the speech around it.
    soft: f64,
    softs: u8,
    background: f32,
    least_silence: f64,
    pub follow_until: f64,
    noise: f32,
    voices: u8,
    strongs: u8,
    // Rolling block energies. Their minimum is the noise floor: pauses between syllables
    // reach it even under steady noise, so loud fans or music do not count as speech.
    recent: VecDeque<f32>,
    short: f32,
    talk: f32,
    peak: f32,
    vad: Vad,
}
// Tuned against speech mixed with white, pink, mains hum, music, keyboard and
// background-talk noise at 3–25 dB below the talker.
const FLOOR_BLOCKS: usize = 50;
const FLOOR_MARGIN: f32 = 3.;
const PEAK_RATIO: f32 = 0.3;
const PEAK_DECAY: f32 = 0.98;
const TALK_DROP: f32 = 0.25;
// The pause that ends a question. Short openers ("嗯，这个…") and breaths wait longer,
// up to HESITATION after the last word.
const SILENCE: f64 = 0.7;
const SHORT_SPEECH: f64 = 1.0;
const SHORT_SILENCE: f64 = 1.0;
const AFTER_BREATH: f64 = 0.35;
const HESITATION: f64 = 1.6;
const QUIET_TAIL: f64 = 1.5;
const LONGEST: f64 = 28.;
// Up to 3 s of speech before the trigger, for a question asked while pointing or before
// the wake word. Audio before a pause of PRE_GAP is left out.
const PRE_BLOCKS: usize = 150;
const PRE_GAP: usize = 25;
const PRE_PAD: usize = 10;
impl Recorder {
    pub fn new() -> Self {
        Self {
            history: VecDeque::new(),
            clip: None,
            started: 0.,
            after: 0.,
            first: None,
            last: None,
            strong: 0.,
            soft: 0.,
            softs: 0,
            least_silence: 0.,
            background: 0.,
            follow_until: 0.,
            noise: 0.0015,
            voices: 0,
            strongs: 0,
            recent: VecDeque::new(),
            short: 0.,
            talk: 0.,
            peak: 0.,
            vad: Vad::new_with_rate_and_mode(SampleRate::Rate16kHz, VadMode::Aggressive),
        }
    }
    pub fn recording(&self) -> bool {
        self.clip.is_some()
    }
    /// Forgets the audio heard so far, such as StudyPal's own voice.
    pub fn forget(&mut self) {
        self.history.clear();
    }
    pub fn arm(&mut self, now: f64, keyword: bool) {
        // Start at the speech that runs into the trigger, a little before its first sound.
        let blocks: Vec<_> = self.history.iter().collect();
        let mut start = blocks.len();
        let mut gap = 0;
        while start > 0 && gap < PRE_GAP {
            start -= 1;
            gap = if blocks[start].1 { 0 } else { gap + 1 };
        }
        let start = if gap >= PRE_GAP { start + gap } else { 0 };
        let lead = blocks.len() - start;
        let start = start.saturating_sub(PRE_PAD);
        self.clip = Some(blocks[start..].iter().map(|b| b.0).collect());
        self.started = now;
        self.after = now + if keyword { 0.25 } else { 0. };
        self.first = None;
        self.last = None;
        self.soft = 0.;
        self.softs = 0;
        let floor = self.recent.iter().copied().fold(f32::MAX, f32::min);
        self.background = if self.recent.is_empty() {
            self.noise
        } else {
            self.noise.max(floor)
        };
        // A long run of speech into the wake word may be the question itself, said before
        // the name. End it after a longer pause rather than waiting for more.
        self.least_silence = 0.;
        if keyword && lead * BLOCK > RATE as usize * 3 / 2 {
            self.first = Some(now);
            self.last = Some(now);
            self.strong = now;
            self.least_silence = 1.2;
        }
        self.follow_until = 0.;
        self.voices = 0;
        self.strongs = 0;
        self.talk = 0.;
        self.peak = 0.;
    }
    /// Ends the current recording now, as if the speaker had stopped.
    pub fn finish(&mut self, now: f64) -> Result<Option<Event>> {
        let Some(clip) = self.clip.take() else {
            return Ok(None);
        };
        if self.last.is_none() && now - self.started < 0.3 {
            return Ok(Some(Event::Empty));
        }
        Ok(Some(Event::Utterance(encode_wav(clip)?, 0)))
    }
    pub fn feed(&mut self, block: Samples, now: f64) -> Result<Option<Event>> {
        let e = energy(&block);
        if self.recent.len() == FLOOR_BLOCKS {
            self.recent.pop_front();
        }
        self.recent.push_back(e);
        let floor = self.recent.iter().copied().fold(f32::MAX, f32::min);
        // About 300 ms of smoothed power, to tell the talker from quieter background voices.
        self.short += 0.064 * (e * e - self.short);
        let speech = self
            .vad
            .is_voice_segment(&block.map(|v| ((2. * v).clamp(-1., 1.) * 32767.) as i16))
            .unwrap_or(false);
        // Speech above the noise floor, for finding where the current run of speech began.
        let sound = speech && e > 0.0012f32.max(floor * FLOOR_MARGIN);
        if self.history.len() == PRE_BLOCKS {
            self.history.pop_front();
        }
        self.history.push_back((block, sound));
        let Some(clip) = &mut self.clip else {
            let voiced = speech && e > 0.0017f32.max(self.noise * 1.55);
            self.voices = ((self.voices << 1) | voiced as u8) & 7;
            if now < self.follow_until && voiced && self.voices.count_ones() >= 2 {
                self.arm(now, false);
                self.last = Some(now);
                self.strong = now;
                return Ok(Some(Event::Listening));
            }
            if !speech {
                self.noise = 0.98 * self.noise + 0.02 * e
            }
            return Ok(None);
        };
        clip.push(block);
        let voiced =
            speech && e > 0.0012f32.max(floor * FLOOR_MARGIN) && e > self.peak * PEAK_RATIO;
        let strong = voiced && self.short > TALK_DROP * self.talk;
        if voiced {
            self.peak = e.max(self.peak * PEAK_DECAY);
            // Follow the talker's level, but not down to a quieter background voice.
            if self.short > 0.5 * self.talk {
                self.talk = if self.talk == 0. {
                    self.short
                } else {
                    self.talk + 0.03 * (self.short - self.talk)
                };
            }
        }
        self.voices = ((self.voices << 1) | voiced as u8) & 7;
        self.strongs = ((self.strongs << 1) | strong as u8) & 7;
        // A breath or sigh is well above the room's background, but not speech. The background
        // follows the quiet blocks, and creeps up only slowly through louder ones.
        let soft = !voiced && e > (self.background * 2.5).max(floor * FLOOR_MARGIN);
        if !voiced {
            let rate = if soft { 0.003 } else { 0.03 };
            self.background += rate * (e - self.background);
        }
        self.softs = ((self.softs << 1) | soft as u8) & 7;
        if self.voices.count_ones() >= 2 && now >= self.after {
            if self.last.is_none() {
                self.strong = now;
                self.first = Some(now);
            }
            self.last = Some(now);
        }
        if self.strongs.count_ones() >= 2 && now >= self.after {
            self.strong = now;
        }
        // Clicks are single blocks; breaths and sighs last longer.
        if self.softs.count_ones() >= 2 {
            self.soft = now;
        }
        let Some(last) = self.last else {
            if now - self.started >= 6. {
                self.clip = None;
                return Ok(Some(Event::Empty));
            }
            return Ok(None);
        };
        // Stop after a pause, or a longer stretch with only quieter voices left.
        let spoken = last - self.first.unwrap_or(last);
        let pause = if spoken < SHORT_SPEECH {
            SHORT_SILENCE
        } else {
            SILENCE
        }
        .max(self.least_silence);
        let silent = now - last;
        let ended = silent >= pause && (now - self.soft >= AFTER_BREATH || silent >= HESITATION);
        if !ended && now - self.strong < QUIET_TAIL && now - self.started < LONGEST {
            return Ok(None);
        }
        let clip = self.clip.take().unwrap();
        Ok(Some(Event::Utterance(
            encode_wav(clip)?,
            ((now - last) * 1000.).round() as u64,
        )))
    }
}

fn encode_wav(clip: Vec<Samples>) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    let mut w = hound::WavWriter::new(
        &mut out,
        hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for block in clip {
        for sample in block {
            w.write_sample((sample.clamp(-1., 1.) * 32767.) as i16)?
        }
    }
    w.finalize()?;
    Ok(out.into_inner())
}
