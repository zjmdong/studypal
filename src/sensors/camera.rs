use super::{
    dwell::Dwell,
    emit,
    enhance::Style,
    exposure::{Change, Exposure, Meter},
    vision,
};
#[cfg(windows)]
use anyhow::Context;
use anyhow::{bail, ensure, Result};
use opencv::{
    core::{self, Mat, Point, Point2f, Scalar, Size, Vector},
    imgproc,
    prelude::*,
    videoio,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// Width, height and highest frame rate of a camera mode.
pub type Mode = (i32, i32, f64);
/// Modes worth offering: at least 1080p and 15 fps, smallest first, one entry per
/// size. A camera without any gets its largest usable mode.
pub fn usable(modes: Vec<Mode>) -> Vec<Mode> {
    let mut best = BTreeMap::new();
    for (w, h, fps) in modes {
        let rate = best.entry((w as i64 * h as i64, w, h)).or_insert(fps);
        *rate = fps.max(*rate);
    }
    let all: Vec<Mode> = best
        .into_iter()
        .map(|((_, w, h), fps)| (w, h, fps))
        .collect();
    // Drivers report 14.99 for a nominal 15.
    let smooth: Vec<Mode> = all.iter().copied().filter(|m| m.2 >= 14.5).collect();
    let sharp: Vec<Mode> = smooth
        .iter()
        .copied()
        .filter(|m| m.0 >= 1920 && m.1 >= 1080)
        .collect();
    if sharp.is_empty() {
        smooth
            .last()
            .or(all.iter().max_by(|a, b| a.2.total_cmp(&b.2)))
            .copied()
            .into_iter()
            .collect()
    } else {
        sharp
    }
}
pub fn parse_size(text: &str) -> Option<(i32, i32)> {
    let (w, h) = text.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?)).filter(|&(w, h)| w > 0 && h > 0)
}

#[cfg(target_os = "macos")]
pub use crate::native::{camera_modes as modes, camera_names as names};
#[cfg(windows)]
pub use devices::{modes, names};
#[cfg(windows)]
#[path = "devices_windows.rs"]
mod devices;

#[derive(Default)]
struct Scenes {
    gesture_since: Option<f64>,
    dwell: Dwell,
    gesture_wake: Option<(f64, Value)>,
    page_id: u64,
    last: f64,
    signature: Vec<u8>,
    edges: Vec<u8>,
    frames: VecDeque<(f64, vision::Shot)>,
    style: Style,
}
/// Turns a square thumbnail clockwise.
fn turn_square(mut pixels: Vec<u8>, turns: usize) -> Vec<u8> {
    let n = pixels.len().isqrt();
    for _ in 0..turns % 4 {
        pixels = (0..n * n)
            .map(|i| pixels[(n - 1 - i % n) * n + i / n])
            .collect();
    }
    pixels
}
impl Scenes {
    fn observe(&mut self, now: f64, image: vision::Snapshot) {
        if image.turned != 0 {
            // Same sheet, corrected direction. Keep the conversation, drop the sideways images.
            self.signature = turn_square(std::mem::take(&mut self.signature), image.turned);
            self.edges = turn_square(std::mem::take(&mut self.edges), image.turned);
            self.frames.clear();
        }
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
        self.frames.push_back((now, image.shot));
        while self.frames.front().is_some_and(|(t, _)| now - t > 32.) || self.frames.len() > 165 {
            self.frames.pop_front();
        }
        // A long question needs the page from when it began, but not every shot since:
        // past a few seconds, one plain shot a second is enough. Pointed shots stay.
        let mut kept: Option<f64> = None;
        self.frames.retain(|(t, shot)| {
            let keep = now - t <= 4. || shot.pointed() || kept.is_none_or(|k| t - k >= 1.);
            if keep {
                kept = Some(*t);
            }
            keep
        });
    }
    fn select(&self, start: f64, now: f64) -> Value {
        if now - self.last <= 1. {
            if let Some((time, chosen)) = self
                .frames
                .iter()
                .rev()
                .find(|(t, s)| *t >= start - 2. && s.pointed())
                .or_else(|| self.frames.back())
            {
                // The sharpest shot of the same moment, in case the hand or focus moved.
                let best = self
                    .frames
                    .iter()
                    .filter(|(t, s)| (t - time).abs() <= 0.8 && s.same_spot(chosen))
                    .max_by(|a, b| a.1.sharpness().total_cmp(&b.1.sharpness()))
                    .map_or(chosen, |(_, s)| s);
                if let Ok((page, roi)) = best.render(self.style) {
                    return json!({"page":page,"roi":roi,"page_id":self.page_id});
                }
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
    preview: Arc<AtomicI32>,
}
impl Camera {
    /// The long side of the picture shown to the person, in pixels. 0 while nobody can see
    /// it: then no preview is encoded.
    pub fn set_preview(&self, side: i32) {
        self.preview.store(side, Ordering::Release);
    }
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
    pub fn start(
        name: String,
        size: Option<(i32, i32)>,
        whole: Option<usize>,
        (style, auto_exposure): (Style, bool),
        video: Option<PathBuf>,
        rotation: Option<usize>,
        origin: Instant,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let scenes = Arc::new(Mutex::new(Scenes {
            style,
            ..Default::default()
        }));
        let preview = Arc::new(AtomicI32::new(PREVIEW_SIDE));
        let (end, history, shown) = (stop.clone(), scenes.clone(), preview.clone());
        let thread = thread::spawn(move || {
            if let Err(e) = capture(
                (&name, size),
                video,
                (rotation, whole, auto_exposure),
                origin,
                (&end, &shown),
                history,
            ) {
                emit("camera_error", json!({"message":format!("{e:#}")}));
            }
        });
        Self {
            stop,
            thread: Some(thread),
            scenes,
            preview,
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

/// How a Windows camera is read.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    /// Media Foundation converts frames to BGR.
    Converted,
    /// Media Foundation's MJPEG path rejects some large modes, so the
    /// compressed frames are decoded here.
    Raw,
    /// Media Foundation negotiates some 12 MP modes and then never delivers a frame
    /// (the C15-5000D at 4000×3000 and 4096×3072). DirectShow streams them.
    DirectShow(i32),
}
#[cfg(windows)]
pub struct Capture {
    source: videoio::VideoCapture,
    raw: bool,
    directshow: bool,
    first: Option<Mat>,
}
#[cfg(windows)]
impl Capture {
    fn camera(index: i32, (width, height): (i32, i32), route: Route) -> Result<Self> {
        // Negotiate the stream type once. Setting properties individually can
        // restart a UVC device several times before the first frame arrives.
        let (api, index, params) = match route {
            Route::DirectShow(n) => (
                videoio::CAP_DSHOW,
                n,
                vec![
                    videoio::CAP_PROP_FRAME_WIDTH,
                    width,
                    videoio::CAP_PROP_FRAME_HEIGHT,
                    height,
                    videoio::CAP_PROP_FOURCC,
                    videoio::VideoWriter::fourcc('M', 'J', 'P', 'G')?,
                ],
            ),
            _ => (
                videoio::CAP_MSMF,
                index,
                vec![
                    videoio::CAP_PROP_FRAME_WIDTH,
                    width,
                    videoio::CAP_PROP_FRAME_HEIGHT,
                    height,
                    videoio::CAP_PROP_FPS,
                    30,
                    videoio::CAP_PROP_CONVERT_RGB,
                    i32::from(route != Route::Raw),
                ],
            ),
        };
        let source = videoio::VideoCapture::new_with_params(index, api, &Vector::from(params))?;
        ensure!(source.is_opened()?, "无法打开摄像头");
        let mut capture = Self {
            source,
            raw: route == Route::Raw,
            directshow: matches!(route, Route::DirectShow(_)),
            first: None,
        };
        // A mode can open and still never deliver a picture.
        let mut frame = Mat::default();
        ensure!(
            capture.read(&mut frame)? && !frame.empty(),
            "摄像头没有返回画面"
        );
        // DirectShow falls back to another size instead of failing.
        ensure!(
            !capture.directshow || (frame.cols(), frame.rows()) == (width, height),
            "摄像头不支持该分辨率"
        );
        capture.first = Some(frame);
        Ok(capture)
    }
    pub fn read(&mut self, frame: &mut Mat) -> Result<bool> {
        if let Some(first) = self.first.take() {
            *frame = first;
            return Ok(true);
        }
        if !self.raw {
            return Ok(self.source.read(frame)?);
        }
        let mut packet = Mat::default();
        if !self.source.read(&mut packet)? || packet.empty() {
            return Ok(false);
        }
        let options = zune_jpeg::zune_core::options::DecoderOptions::new_fast()
            .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::BGR);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(
            std::io::Cursor::new(packet.data_bytes()?),
            options,
        );
        let pixels = decoder
            .decode()
            .map_err(|e| anyhow::anyhow!("无法解码摄像头画面：{e:?}"))?;
        let (_, height) = decoder.dimensions().context("无法解码摄像头画面")?;
        Mat::from_slice(&pixels)?
            .reshape(3, height as i32)?
            .copy_to(frame)?;
        Ok(true)
    }
    pub fn set(&mut self, property: i32, mut value: f64) -> Result<bool> {
        if self.directshow && property == videoio::CAP_PROP_AUTO_EXPOSURE {
            // DirectShow turns automatic exposure on only for a positive value.
            value = 0.75;
        }
        Ok(self.source.set(property, value)?)
    }
}
#[cfg(target_os = "macos")]
use crate::native::Capture;

pub(super) fn open(
    selected: &str,
    size: Option<(i32, i32)>,
    video: &Option<PathBuf>,
) -> Result<(Capture, String)> {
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
            Capture {
                source: cap,
                raw: false,
                directshow: false,
                first: None,
            },
            #[cfg(target_os = "macos")]
            Capture::Replay(cap),
            p.file_name().unwrap_or_default().to_string_lossy().into(),
        ));
    }
    open_camera(selected, size)
}

#[cfg(target_os = "macos")]
use crate::native::open_camera;
#[cfg(windows)]
fn open_camera(selected: &str, size: Option<(i32, i32)>) -> Result<(Capture, String)> {
    let names = names()?;
    let index = devices::choose(&names, selected).context("找不到所选摄像头")?;
    let size = size.unwrap_or((1920, 1080));
    let directshow = devices::directshow_index(&names[index]).map(|n| Route::DirectShow(n as i32));
    // Above 4K, Media Foundation can wait ten seconds per attempt for frames that never
    // come, so DirectShow goes first. Up to 4K, Media Foundation keeps the higher frame rate.
    let tries = if size.0 as i64 * size.1 as i64 > 3840 * 2160 {
        [directshow, Some(Route::Converted), Some(Route::Raw)]
    } else {
        [Some(Route::Converted), Some(Route::Raw), directshow]
    };
    // A resolution that does not work must not cost the student the camera.
    let cap = tries
        .into_iter()
        .flatten()
        .map(|route| (size, route))
        .chain([((1920, 1080), Route::Converted)])
        .find_map(|(size, route)| Capture::camera(index as i32, size, route).ok());
    let cap = match cap {
        Some(cap) => cap,
        None => Capture {
            source: videoio::VideoCapture::new(index as i32, videoio::CAP_MSMF)?,
            raw: false,
            directshow: false,
            first: None,
        },
    };
    ensure!(cap.source.is_opened()?, "无法打开摄像头 {}", names[index]);
    Ok((cap, names[index].clone()))
}
/// Any valid exposure works here. Drivers ignore the number in automatic mode.
const AUTOMATIC: f64 = -5.;
/// Seconds between analysed frames while no hand is in view.
const IDLE_PERIOD: f64 = 0.2;
/// Seconds between stored page shots.
const SCENE_PERIOD: f64 = 0.3;
/// Long side of a preview when the interface does not ask for a size.
pub const PREVIEW_SIDE: i32 = 768;
/// Seconds between preview pictures: smooth enough to aim the camera.
const PREVIEW_PERIOD: f64 = 1. / 15.;
#[derive(Clone, Default)]
struct Overlay {
    stamp: f64,
    quad: Option<[Point2f; 4]>,
    tip: Option<Point2f>,
    progress: Option<f64>,
    view: usize,
}
fn capture(
    (name, size): (&str, Option<(i32, i32)>),
    video: Option<PathBuf>,
    (rotation, whole, auto_exposure): (Option<usize>, Option<usize>, bool),
    origin: Instant,
    (stop, shown): (&Arc<AtomicBool>, &Arc<AtomicI32>),
    scenes: Arc<Mutex<Scenes>>,
) -> Result<()> {
    let (mut cap, name) = open(name, size, &video)?;
    emit("camera", json!({"name":name}));
    let latest: Latest = Default::default();
    let overlay = Arc::new(Mutex::new(Overlay::default()));
    let meter: Arc<Mutex<Option<Meter>>> = Default::default();
    let (frames, marked, done) = (latest.clone(), overlay.clone(), stop.clone());
    let metered = meter.clone();
    // Compressing a large preview takes longer than everything else done with a frame here.
    let (pictures, queue) = mpsc::sync_channel::<(Mat, Value)>(1);
    let encoder = thread::spawn(move || {
        for (canvas, mut facts) in queue {
            match vision::jpeg(&canvas, i32::MAX) {
                Ok(image) => {
                    facts["image"] = image.into();
                    emit("preview", facts);
                }
                Err(e) => eprintln!("preview: {e:#}"),
            }
        }
    });
    let analysis = thread::spawn(move || -> Result<()> {
        let mut flow = vision::Flow::new()?;
        flow.rotation = rotation;
        flow.whole = whole;
        let mut next_scene = 0.;
        let mut next_frame = 0.;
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
            if stamp < next_frame {
                continue;
            }
            let (quad, tip, snap) = flow.analyze(&frame, stamp, stamp >= next_scene)?;
            // With no hand in view nothing needs an instant answer, so the page is
            // checked about ten times a second. A hand brings back every frame.
            let hand = tip.is_some() || !flow.hands.skeletons.is_empty();
            next_frame = if hand { 0. } else { stamp + IDLE_PERIOD };
            let mut scenes = scenes.lock().unwrap();
            let has_snapshot = snap.is_some();
            if let Some(s) = snap {
                *metered.lock().unwrap() = Some(Meter {
                    time: stamp,
                    ..s.meter
                });
                scenes.observe(stamp, s);
                next_scene = stamp + SCENE_PERIOD;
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
                            scenes.observe(stamp, flow.snapshot(&frame, q, tip)?);
                            next_scene = stamp + SCENE_PERIOD;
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
                view: flow.view,
            };
        }
    });
    let mut exposure = Exposure::default();
    let result = (|| -> Result<()> {
        let (mut counted, mut since) = (0, Instant::now());
        let mut next_preview = 0.;
        // Only Windows lets an app set a USB camera's exposure.
        let adjust = cfg!(windows) && auto_exposure && video.is_none();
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
            counted += 1;
            let reading = meter.lock().unwrap().take().filter(|_| adjust);
            match reading.and_then(|m| exposure.update(m)) {
                Some(Change::Manual(stops)) => {
                    cap.set(videoio::CAP_PROP_EXPOSURE, stops.into())?;
                }
                Some(Change::Auto) => {
                    cap.set(videoio::CAP_PROP_AUTO_EXPOSURE, AUTOMATIC)?;
                }
                None => {}
            }
            let period = since.elapsed().as_secs_f64();
            if period >= 2. {
                emit(
                    "camera_stats",
                    json!({"width":frame.cols(),"height":frame.rows(),"fps":counted as f64 / period}),
                );
                (counted, since) = (0, Instant::now());
            }
            let side = shown.load(Ordering::Acquire);
            let long = frame.cols().max(frame.rows());
            let s = (side as f64 / long as f64).min(1.);
            // Lines and marks keep their size on screen, however fine the picture is.
            let thick = (long as f64 * s / PREVIEW_SIDE as f64).max(1.);
            let wide = |pixels: i32| (pixels as f64 * thick).round() as i32;
            let mut canvas = Mat::default();
            let show = side > 0 && now >= next_preview;
            if show {
                next_preview = (next_preview + PREVIEW_PERIOD).max(now - PREVIEW_PERIOD);
                imgproc::resize(
                    &frame,
                    &mut canvas,
                    Size::default(),
                    s,
                    s,
                    // Plain interpolation skips pixels when it shrinks, which breaks up thin strokes.
                    if side > PREVIEW_SIDE {
                        imgproc::INTER_AREA
                    } else {
                        imgproc::INTER_LINEAR
                    },
                )?;
            }
            *latest.0.lock().unwrap() = Some((now, frame));
            latest.1.notify_one();
            if !show {
                if video.is_some() {
                    thread::sleep(Duration::from_secs_f64(1. / 30.).saturating_sub(tick.elapsed()));
                }
                continue;
            }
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
                        wide(1),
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
                            wide(15),
                            Scalar::all(172.),
                            wide(3),
                            imgproc::LINE_AA,
                            0,
                        )?;
                        if fraction > 0. {
                            imgproc::ellipse(
                                &mut canvas,
                                center,
                                Size::new(wide(15), wide(15)),
                                -90.,
                                0.,
                                360. * fraction,
                                Scalar::new(98., 210., 51., 0.),
                                wide(3),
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
                        wide(13),
                        wide(1),
                        imgproc::LINE_AA,
                    )?;
                }
            }
            if let Some(code) = [
                core::ROTATE_90_CLOCKWISE,
                core::ROTATE_180,
                core::ROTATE_90_COUNTERCLOCKWISE,
            ]
            .get(mark.view.wrapping_sub(1))
            {
                let mut upright = Mat::default();
                core::rotate(&canvas, &mut upright, *code)?;
                canvas = upright;
            }
            let facts = json!({"page":current&&mark.quad.is_some(),"point":current&&mark.tip.is_some(),
                "gesture_progress":mark.progress.filter(|_|current)});
            if video.is_some() {
                let _ = pictures.send((canvas, facts));
            } else {
                // A picture the encoder has no time for is skipped: the camera never waits.
                let _ = pictures.try_send((canvas, facts));
            }
            if video.is_some() {
                thread::sleep(Duration::from_secs_f64(1. / 30.).saturating_sub(tick.elapsed()));
            }
        }
        Ok(())
    })();
    if exposure.manual() {
        // Cameras remember the setting. Other apps expect automatic exposure.
        let _ = cap.set(videoio::CAP_PROP_AUTO_EXPOSURE, AUTOMATIC);
    }
    {
        let _pending = latest.0.lock().unwrap();
        stop.store(true, Ordering::Release);
        latest.1.notify_all();
    }
    let processing = analysis
        .join()
        .map_err(|_| anyhow::anyhow!("图像处理线程退出"))?;
    drop(pictures);
    let _ = encoder.join();
    result.and(processing)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offers_sharp_and_smooth_modes() {
        let imx766 = vec![
            (8160, 6120, 5.),
            (4080, 3060, 15.),
            (3840, 2160, 30.),
            (2560, 1440, 30.),
            (1920, 1080, 5.),
            (1920, 1080, 30.),
            (1280, 720, 30.),
        ];
        assert_eq!(
            usable(imx766),
            [
                (1920, 1080, 30.),
                (2560, 1440, 30.),
                (3840, 2160, 30.),
                (4080, 3060, 15.)
            ]
        );
        assert_eq!(
            usable(vec![(640, 480, 30.), (1280, 720, 30.), (1920, 1080, 5.)]),
            [(1280, 720, 30.)]
        );
        assert!(usable(vec![]).is_empty());
        assert_eq!(parse_size("3840x2160"), Some((3840, 2160)));
        assert_eq!(parse_size(""), None);
    }
    #[test]
    fn thumbnails_turn_clockwise() {
        assert_eq!(turn_square(vec![1, 2, 3, 4], 1), [3, 1, 4, 2]);
        assert_eq!(turn_square(vec![1, 2, 3, 4], 4), [1, 2, 3, 4]);
    }
}
