//! Standalone development workbench, launched explicitly with --cv-lab.
use super::{
    camera,
    vision::{self, LabPage},
};
use anyhow::{ensure, Result};
use opencv::{
    core::{Mat, Point, Point2f, Scalar, Vector},
    imgproc,
    prelude::*,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{ipc::Channel, AppHandle, State};
#[derive(Default, Clone, Copy)]
struct View {
    mode: u8,
    rotation: usize,
    edges: bool,
    revision: u64,
}
#[derive(Default)]
pub struct Lab {
    view: Arc<Mutex<View>>,
    worker: Mutex<Option<Worker>>,
}
struct Worker {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
pub fn enabled() -> bool {
    std::env::args().nth(1).as_deref() == Some("--cv-lab")
}
fn captures(_app: &AppHandle) -> Result<PathBuf, String> {
    #[cfg(debug_assertions)]
    {
        Ok(std::env::var_os("STUDYPAL_TEST_CAPTURES")
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::chat::root().join("local-data/captures")))
    }
    #[cfg(not(debug_assertions))]
    {
        use tauri::Manager;
        _app.path()
            .app_local_data_dir()
            .map(|dir| dir.join("captures"))
            .map_err(|e| e.to_string())
    }
}
#[tauri::command]
pub fn lab_view(
    state: State<'_, Lab>,
    mode: u8,
    rotation: usize,
    edges: bool,
) -> Result<(), String> {
    if !enabled() || mode > 4 || ![0, 90, 180, 270].contains(&rotation) {
        return Err("无效实验视图".into());
    }
    let mut view = state.view.lock().unwrap();
    let revision = view.revision + 1;
    *view = View {
        mode,
        rotation,
        edges,
        revision,
    };
    Ok(())
}
#[tauri::command]
pub fn lab_folder(app: AppHandle) -> Result<(), String> {
    if !enabled() {
        return Err("仅供视觉实验台使用".into());
    }
    let p = captures(&app)?;
    fs::create_dir_all(&p)
        .and_then(|_| open::that(p))
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn lab_start(
    app: AppHandle,
    state: State<'_, Lab>,
    camera: String,
    events: Channel<Value>,
) -> Result<(), String> {
    if !enabled() {
        return Err("仅供视觉实验台使用".into());
    }
    let directory = captures(&app)?;
    let mut guard = state.worker.lock().unwrap();
    drop(guard.take());
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let view = state.view.clone();
    let handle = thread::spawn(move || {
        if let Err(e) = run(&camera, &done, &view, &events, &directory) {
            let _ = events.send(json!({"error":format!("{e:#}")}));
        }
    });
    *guard = Some(Worker {
        stop,
        thread: Some(handle),
    });
    Ok(())
}

#[derive(Default)]
struct Dwell {
    anchor: Option<Point>,
    since: f64,
    last: f64,
    paused: bool,
    fired: bool,
}
impl Dwell {
    fn update(&mut self, p: Option<Point>, t: f64) -> bool {
        let gap = t - self.last;
        let Some(p) = p else {
            if gap > 0.14 {
                *self = Self::default()
            } else {
                self.paused = true
            }
            return false;
        };
        if self
            .anchor
            .is_none_or(|a| (p.x - a.x).pow(2) + (p.y - a.y).pow(2) > 144)
            || gap > 0.5
            || self.paused && gap > 0.14
        {
            self.anchor = Some(p);
            self.since = t;
            self.fired = false
        } else if self.paused {
            self.since += gap
        }
        self.last = t;
        self.paused = false;
        if t - self.since >= 2. && !self.fired {
            self.fired = true;
            true
        } else {
            false
        }
    }
}
fn png(mat: &Mat, path: PathBuf) -> Result<()> {
    let mut rgb = Mat::default();
    imgproc::cvt_color_def(mat, &mut rgb, imgproc::COLOR_BGR2RGB)?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(fs::File::create(path)?),
        rgb.cols() as u32,
        rgb.rows() as u32,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()?
        .write_image_data(rgb.data_bytes()?)?;
    Ok(())
}
fn save(root: &Path, page: &LabPage, raw: Point2f, name: &str, time: f64) -> Result<String> {
    fs::create_dir_all(root)?;
    let stage = tempfile::Builder::new()
        .prefix(".pending-")
        .tempdir_in(root)?;
    let crop = page.crop.as_ref().unwrap();
    let point = page.point.unwrap();
    png(&page.marked, stage.path().join("document.png"))?;
    png(crop, stage.path().join("roi.png"))?;
    let matrix: Vec<Vec<f64>> = page
        .matrix
        .data_typed::<f64>()?
        .chunks(3)
        .map(|r| r.to_vec())
        .collect();
    fs::write(
        stage.path().join("coordinates.json"),
        serde_json::to_vec_pretty(
            &json!({"source":name,"source_time_seconds":time,"dwell_seconds":2,
        "raw_tip_xy":[raw.x,raw.y],"page_tip_xy":[point.x,point.y],"roi_origin_xy":[point.x-crop.cols()/2,point.y-crop.rows()/2],
        "roi_size_wh":[crop.cols(),crop.rows()],"page_size_wh":[page.plain.cols(),page.plain.rows()],
        "camera_corners_in_page_order":page.corners.map(|p|[p.x,p.y]),"camera_to_page":matrix}),
        )?,
    )?;
    let result = root.join(format!(
        "capture-{}",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    fs::rename(stage.path(), &result)?;
    Ok(result.display().to_string())
}
fn run(
    selected: &str,
    stop: &AtomicBool,
    view: &Mutex<View>,
    events: &Channel<Value>,
    captures_dir: &Path,
) -> Result<()> {
    let video = std::env::var_os("STUDYPAL_TEST_VIDEO").map(PathBuf::from);
    let (mut cap, name) = camera::open(selected, &video)?;
    let mut flow = vision::Flow::new()?;
    flow.lab = true;
    let start = Instant::now();
    let mut dwell = Dwell::default();
    let mut revision = 0;
    while !stop.load(Ordering::Acquire) {
        let mut frame = Mat::default();
        if !cap.read(&mut frame)? || frame.empty() {
            if video.is_some() {
                ensure!(
                    cap.set(opencv::videoio::CAP_PROP_POS_FRAMES, 0.)?,
                    "无法重新读取录像"
                );
                continue;
            }
            anyhow::bail!("摄像头连接已断开")
        }
        let now = start.elapsed().as_secs_f64();
        let v = *view.lock().unwrap();
        if revision != v.revision {
            dwell = Dwell::default();
            revision = v.revision;
        }
        let (quad, tip, snapshot) = flow.analyze(&frame, now, v.rotation, true)?;
        let (mut left, s) = vision::resize(&frame, 800)?;
        let pix = |p: Point2f| Point::new((p.x * s).round() as i32, (p.y * s).round() as i32);
        if let Some(q) = quad {
            imgproc::polylines(
                &mut left,
                &Vector::<Point>::from_slice(&q.map(pix)),
                true,
                Scalar::new(90., 225., 100., 0.),
                2,
                imgproc::LINE_AA,
                0,
            )?;
        }
        if let Some(p) = tip {
            imgproc::draw_marker(
                &mut left,
                pix(p),
                Scalar::new(0., 50., 255., 0.),
                imgproc::MARKER_CROSS,
                14,
                1,
                imgproc::LINE_AA,
            )?;
        }
        for (joints, pointing) in &flow.hands.skeletons {
            let color = if *pointing {
                Scalar::new(100., 220., 255., 0.)
            } else {
                Scalar::all(170.)
            };
            for chain in [
                &[0, 1, 2, 3, 4][..],
                &[0, 5, 6, 7, 8],
                &[5, 9, 10, 11, 12],
                &[9, 13, 14, 15, 16],
                &[13, 17, 18, 19, 20],
                &[0, 17],
            ] {
                let pts = Vector::<Point>::from_iter(chain.iter().map(|&i| pix(joints[i])));
                imgproc::polylines(&mut left, &pts, false, color, 1, imgproc::LINE_AA, 0)?;
            }
            for &p in joints {
                imgproc::circle(&mut left, pix(p), 2, color, -1, imgproc::LINE_AA, 0)?;
            }
        }
        let page = snapshot.as_ref().and_then(|s| s.lab.as_ref());
        let point = page.and_then(|p| p.point);
        let mut saved = None;
        // Recheck the view after inference so an in-flight frame cannot capture after leaving the tab.
        if v.mode == 4 && view.lock().unwrap().revision == revision && dwell.update(point, now) {
            if let (Some(p), Some(t)) = (page, tip) {
                saved = Some(save(captures_dir, p, t, &name, now)?);
            }
        }
        let right = match v.mode {
            0 if v.edges => {
                let mut gray = Mat::default();
                imgproc::cvt_color_def(&frame, &mut gray, imgproc::COLOR_BGR2GRAY)?;
                let mut edges = Mat::default();
                imgproc::canny_def(&gray, &mut edges, 30., 90.)?;
                Some(vision::jpeg(&edges, 800)?)
            }
            0 => page.map(|p| vision::jpeg(&p.plain, 900)).transpose()?,
            1 => Some(vision::jpeg(&left, 800)?),
            2 => snapshot.as_ref().and_then(|s| s.roi.clone()),
            _ => snapshot.as_ref().map(|s| s.page.clone()),
        };
        let msg = json!({"left":vision::jpeg(&left,800)?,"right":right,"name":name,"point":point.map(|p|[p.x,p.y]),"raw":tip.map(|p|[p.x,p.y]),
            "progress":if v.mode==4 && dwell.anchor.is_some(){(now-dwell.since).clamp(0.,2.)}else{0.},"saved":saved});
        if events.send(msg).is_err() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dwell_once_and_rearm() {
        let mut d = Dwell::default();
        let p = Some(Point::new(30, 40));
        for i in 0..20 {
            assert!(!d.update(p, i as f64 / 10.));
        }
        assert!(d.update(p, 2.));
        assert!(!d.update(p, 2.1));
        assert!(!d.update(None, 2.3));
        assert!(!d.update(p, 2.4));
    }
}
