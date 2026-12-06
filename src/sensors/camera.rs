#[cfg(windows)]
use super::Apartment;
use super::{dwell::Dwell, emit, vision};
use anyhow::{bail, ensure, Context, Result};
use opencv::{
    core::{Mat, Point, Point2f, Scalar, Size, Vector},
    imgproc,
    prelude::*,
    videoio,
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(windows)]
use windows::Win32::{Media::MediaFoundation::*, System::Com::CoTaskMemFree};

#[cfg(target_os = "macos")]
pub use crate::native::camera_names as names;
#[cfg(windows)]
pub fn names() -> Result<Vec<String>> {
    let _apartment = Apartment::new()?;
    struct Media;
    impl Drop for Media {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let _media = Media;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.context("无法列出摄像头")?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut raw = std::ptr::null_mut();
        let mut len = 0;
        MFEnumDeviceSources(&attrs, &mut raw, &mut len)?;
        let mut devices = Vec::new();
        if !raw.is_null() {
            for i in 0..len as usize {
                devices.push((*raw.add(i)).take());
            }
            CoTaskMemFree(Some(raw.cast()));
        }
        let mut names = Vec::new();
        for (i, dev) in devices.into_iter().enumerate() {
            let name = dev
                .and_then(|d| {
                    let len = d
                        .GetStringLength(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                        .ok()?;
                    let mut text = vec![0; len as usize + 1];
                    d.GetString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut text, None)
                        .ok()?;
                    Some(String::from_utf16_lossy(&text[..len as usize]))
                })
                .unwrap_or_else(|| format!("Camera {i}"));
            let mut label = name.clone();
            let mut n = 2;
            while names.contains(&label) {
                label = format!("{name} ({n})");
                n += 1;
            }
            names.push(label);
        }
        Ok(names)
    }
}
#[derive(Default)]
struct Scenes {
    gesture_since: Option<f64>,
    dwell: Dwell,
    gesture_wake: Option<(f64, Value)>,
    page_id: u64,
    last: f64,
    signature: Vec<u8>,
    edges: Vec<u8>,
    frames: VecDeque<(f64, String, Option<String>)>,
}
impl Scenes {
    fn observe(&mut self, now: f64, image: vision::Snapshot) {
        let changed_fraction = |previous: &[u8], current: &[u8], threshold: u8| {
            previous
                .iter()
                .zip(current)
                .filter(|(a, b)| a.abs_diff(**b) > threshold)
                .count() as f32
                / previous.len().max(1) as f32
        };
        let changed = self.signature.is_empty()
            || now - self.last > 1.
            || changed_fraction(&self.signature, &image.signature, 28) > 0.26
            || changed_fraction(&self.edges, &image.edges, 15) > 0.22;
        if changed {
            self.dwell = Dwell::default();
            self.gesture_wake = None;
            self.frames.clear();
            self.page_id += 1
        }
        if changed || !image.hand_visible {
            self.edges = image.edges;
            self.signature = image.signature
        }
        self.last = now;
        self.frames.push_back((now, image.page, image.roi));
        while self.frames.front().is_some_and(|(t, _, _)| now - t > 32.) || self.frames.len() > 165
        {
            self.frames.pop_front();
        }
    }
    fn select(&self, start: f64, now: f64) -> Value {
        if now - self.last <= 1. {
            if let Some((_, page, roi)) = self
                .frames
                .iter()
                .rev()
                .find(|(t, _, r)| *t >= start - 2. && r.is_some())
                .or_else(|| self.frames.back())
            {
                return json!({"page":page,"roi":roi,"page_id":self.page_id});
            }
        }
        json!({"page":null,"roi":null,"page_id":0})
    }
}
type Latest = Arc<(Mutex<Option<(f64, Mat)>>, Condvar)>;
pub struct Camera {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    scenes: Arc<Mutex<Scenes>>,
}
impl Camera {
    pub fn set_gesture(&self, enabled: bool, now: f64) {
        let mut scenes = self.scenes.lock().unwrap();
        if scenes.gesture_since.is_some() != enabled {
            scenes.gesture_since = enabled.then_some(now);
            scenes.dwell = Dwell::default();
            scenes.gesture_wake = None;
        }
    }

    pub fn take_gesture(&self, now: f64) -> Option<Value> {
        self.scenes
            .lock()
            .unwrap()
            .gesture_wake
            .take()
            .filter(|(stamp, _)| now - stamp < 0.6)
            .map(|(_, scene)| scene)
    }
    pub fn start(name: String, video: Option<PathBuf>, rotation: usize, origin: Instant) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let scenes = Arc::new(Mutex::new(Scenes::default()));
        let (end, history) = (stop.clone(), scenes.clone());
        let thread = thread::spawn(move || {
            if let Err(e) = capture(&name, video, rotation, origin, &end, history) {
                emit("camera_error", json!({"message":format!("{e:#}")}));
            }
        });
        Self {
            stop,
            thread: Some(thread),
            scenes,
        }
    }
    pub fn scene(&self, start: f64, now: f64) -> Value {
        self.scenes.lock().unwrap().select(start, now)
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(windows)]
type Capture = videoio::VideoCapture;
#[cfg(target_os = "macos")]
use crate::native::Capture;

pub(super) fn open(selected: &str, video: &Option<PathBuf>) -> Result<(Capture, String)> {
    if let Some(p) = video {
        // The repeatable fixtures are MJPEG AVI. MSMF does not reliably seek
        // back to frame zero at EOF on a short MJPEG stream.
        let cap = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("avi")) {
            videoio::VideoCapture::from_file(p, videoio::CAP_OPENCV_MJPEG)?
        } else {
            videoio::VideoCapture::from_file(p, videoio::CAP_ANY)?
        };
        ensure!(cap.is_opened()?, "无法打开回放文件");
        return Ok((
            #[cfg(windows)]
            cap,
            #[cfg(target_os = "macos")]
            Capture::Replay(cap),
            p.file_name().unwrap_or_default().to_string_lossy().into(),
        ));
    }
    #[cfg(target_os = "macos")]
    {
        crate::native::open_camera(selected)
    }
    #[cfg(windows)]
    {
        let names = names()?;
        let index = if selected.is_empty() {
            names
                .iter()
                .position(|n| n.contains("C920"))
                .or(Some(0))
                .filter(|_| !names.is_empty())
        } else {
            names.iter().position(|n| n == selected)
        }
        .context("找不到所选摄像头")?;
        // Negotiate the stream type once. Setting properties individually can
        // restart a UVC device several times before the first frame arrives.
        let params = Vector::from_slice(&[
            videoio::CAP_PROP_FRAME_WIDTH,
            1920,
            videoio::CAP_PROP_FRAME_HEIGHT,
            1080,
            videoio::CAP_PROP_FPS,
            30,
        ]);
        let cap = match videoio::VideoCapture::new_with_params(
            index as i32,
            videoio::CAP_MSMF,
            &params,
        ) {
            Ok(cap) if cap.is_opened()? => cap,
            _ => videoio::VideoCapture::new(index as i32, videoio::CAP_MSMF)?,
        };
        ensure!(cap.is_opened()?, "无法打开摄像头 {}", names[index]);
        Ok((cap, names[index].clone()))
    }
}
#[derive(Clone, Default)]
struct Overlay {
    stamp: f64,
    quad: Option<[Point2f; 4]>,
    tip: Option<Point2f>,
    progress: Option<f64>,
}
fn capture(
    name: &str,
    video: Option<PathBuf>,
    rotation: usize,
    origin: Instant,
    stop: &Arc<AtomicBool>,
    scenes: Arc<Mutex<Scenes>>,
) -> Result<()> {
    let (mut cap, name) = open(name, &video)?;
    emit("camera", json!({"name":name}));
    let latest: Latest = Default::default();
    let overlay = Arc::new(Mutex::new(Overlay::default()));
    let (frames, marked, done) = (latest.clone(), overlay.clone(), stop.clone());
    let analysis = thread::spawn(move || -> Result<()> {
        let mut flow = vision::Flow::new()?;
        let mut next_scene = 0.;
        loop {
            let (m, c) = &*frames;
            let mut guard = c
                .wait_while(m.lock().unwrap(), |v| {
                    v.is_none() && !done.load(Ordering::Acquire)
                })
                .unwrap();
            if done.load(Ordering::Acquire) {
                return Ok(());
            }
            let (stamp, frame) = guard.take().unwrap();
            drop(guard);
            let (quad, tip, snap) = flow.analyze(&frame, stamp, rotation, stamp >= next_scene)?;
            let mut scenes = scenes.lock().unwrap();
            let has_snapshot = snap.is_some();
            if let Some(s) = snap {
                scenes.observe(stamp, s);
                next_scene = stamp + 0.19;
            }
            let mut progress = None;
            if scenes.gesture_since.is_some_and(|since| stamp >= since) {
                let point = vision::dwell_point(quad, tip)?;
                const HOLD_SECONDS: f64 = 1.5;
                if scenes.dwell.update(point, stamp, HOLD_SECONDS) {
                    // Pin the exact pointed page before the student moves their hand to speak.
                    let page_id = scenes.page_id;
                    if !has_snapshot {
                        if let Some(q) = quad {
                            scenes
                                .observe(stamp, vision::snapshot(&frame, q, tip, rotation, false)?);
                            next_scene = stamp + 0.19;
                        }
                    }
                    if scenes.page_id == page_id {
                        scenes.gesture_wake = Some((stamp, scenes.select(stamp, stamp)));
                    }
                }
                if point.is_some() {
                    progress = scenes
                        .dwell
                        .elapsed(stamp)
                        .map(|s| (s / HOLD_SECONDS).min(1.));
                }
            }
            *marked.lock().unwrap() = Overlay {
                stamp,
                quad,
                tip,
                progress,
            };
        }
    });
    let result = (|| -> Result<()> {
        while !stop.load(Ordering::Acquire) && !analysis.is_finished() {
            let tick = Instant::now();
            let mut frame = Mat::default();
            if !cap.read(&mut frame)? || frame.empty() {
                if video.is_some() {
                    cap.set(videoio::CAP_PROP_POS_FRAMES, 0.)?;
                    continue;
                }
                bail!("摄像头连接已断开")
            }
            let now = origin.elapsed().as_secs_f64();
            let s = (768. / frame.cols().max(frame.rows()) as f64).min(1.);
            let mut canvas = Mat::default();
            imgproc::resize(
                &frame,
                &mut canvas,
                Size::default(),
                s,
                s,
                imgproc::INTER_LINEAR,
            )?;
            *latest.0.lock().unwrap() = Some((now, frame));
            latest.1.notify_one();
            let mark = overlay.lock().unwrap().clone();
            let current = now - mark.stamp < 0.35;
            let pix = |p: Point2f| {
                Point::new(
                    (p.x * s as f32).round() as i32,
                    (p.y * s as f32).round() as i32,
                )
            };
            if current {
                if let Some(q) = mark.quad {
                    let poly = Vector::<Point>::from_iter(q.map(pix));
                    imgproc::polylines(
                        &mut canvas,
                        &poly,
                        true,
                        Scalar::new(107., 227., 114., 0.),
                        1,
                        imgproc::LINE_AA,
                        0,
                    )?;
                }
                if let Some(t) = mark.tip {
                    if let Some(fraction) = mark.progress {
                        let center = pix(t);
                        imgproc::circle(
                            &mut canvas,
                            center,
                            15,
                            Scalar::all(172.),
                            3,
                            imgproc::LINE_AA,
                            0,
                        )?;
                        if fraction > 0. {
                            imgproc::ellipse(
                                &mut canvas,
                                center,
                                Size::new(15, 15),
                                -90.,
                                0.,
                                360. * fraction,
                                Scalar::new(98., 210., 51., 0.),
                                3,
                                imgproc::LINE_AA,
                                0,
                            )?;
                        }
                    }
                    imgproc::draw_marker(
                        &mut canvas,
                        pix(t),
                        Scalar::new(0., 55., 255., 0.),
                        imgproc::MARKER_CROSS,
                        13,
                        1,
                        imgproc::LINE_AA,
                    )?;
                }
            }
            emit(
                "preview",
                json!({"image":vision::jpeg(&canvas,768)?,"page":current&&mark.quad.is_some(),"point":current&&mark.tip.is_some(),
                    "gesture_progress":mark.progress.filter(|_|current)}),
            );
            if video.is_some() {
                thread::sleep(Duration::from_secs_f64(1. / 30.).saturating_sub(tick.elapsed()));
            }
        }
        Ok(())
    })();
    {
        let _pending = latest.0.lock().unwrap();
        stop.store(true, Ordering::Release);
        latest.1.notify_all();
    }
    let processing = analysis
        .join()
        .map_err(|_| anyhow::anyhow!("图像处理线程退出"))?;
    result.and(processing)
}
