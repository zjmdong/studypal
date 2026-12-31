use super::{
    enhance::{self, percentile, Style},
    exposure::Meter,
    hands,
    orientation::{self, turned},
    paper::Paper,
};
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use opencv::{
    core::{self, Mat, Point, Point2f, Rect, Scalar, Size, Vector},
    imgcodecs, imgproc,
    prelude::*,
};
use std::collections::VecDeque;

pub type Quad = [Point2f; 4];
pub fn pt(x: f32, y: f32) -> Point2f {
    Point2f::new(x, y)
}
pub fn dist(a: Point2f, b: Point2f) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}
pub fn dot(a: Point2f, b: Point2f) -> f32 {
    a.x * b.x + a.y * b.y
}
fn cross(a: Point2f, b: Point2f) -> f32 {
    a.x * b.y - a.y * b.x
}
/// Shrinks by averaging. OpenCV halves a picture many times faster than it handles any other
/// ratio, so a large one is halved first, for as long as that leaves the result as it was.
pub fn shrink(image: &Mat, size: Size) -> Result<Mat> {
    let mut out = Mat::default();
    let area = |from: &Mat, to: &mut Mat, size: Size| {
        imgproc::resize(from, to, size, 0., 0., imgproc::INTER_AREA)
    };
    let halves = |m: &Mat| {
        m.cols() % 2 == 0
            && m.rows() % 2 == 0
            && m.cols() >= 6 * size.width
            && m.rows() >= 6 * size.height
    };
    if !halves(image) {
        area(image, &mut out, size)?;
        return Ok(out);
    }
    let mut half = Mat::default();
    area(
        image,
        &mut half,
        Size::new(image.cols() / 2, image.rows() / 2),
    )?;
    while halves(&half) {
        let mut next = Mat::default();
        area(
            &half,
            &mut next,
            Size::new(half.cols() / 2, half.rows() / 2),
        )?;
        half = next;
    }
    area(&half, &mut out, size)?;
    Ok(out)
}
/// The size OpenCV gives a picture that is scaled by `scale`.
pub fn scaled(image: &Mat, scale: f64) -> Size {
    let side = |n: i32| ((n as f64 * scale).round_ties_even() as i32).max(1);
    Size::new(side(image.cols()), side(image.rows()))
}
pub fn resize(image: &Mat, limit: i32) -> Result<(Mat, f32)> {
    let scale = (limit as f64 / image.rows().max(image.cols()) as f64).min(1.);
    let out = shrink(image, scaled(image, scale))?;
    Ok((out, scale as f32))
}
/// A quick JPEG for previews.
pub fn jpeg(image: &Mat, limit: i32) -> Result<String> {
    Ok(url(&encode(image, limit, 88)?))
}
/// A page image for the model: full colour resolution, so thin coloured strokes and
/// stroke edges are not smeared by chroma subsampling.
fn page_jpeg(image: &Mat, limit: i32) -> Result<String> {
    Ok(url(&encode(image, limit, 92)?))
}
fn url(bytes: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes))
}
fn encode(image: &Mat, limit: i32, quality: i32) -> Result<Vec<u8>> {
    let mut buf = Vector::new();
    let mut params = vec![imgcodecs::IMWRITE_JPEG_QUALITY, quality];
    if quality > 88 {
        params.extend([
            imgcodecs::IMWRITE_JPEG_SAMPLING_FACTOR,
            imgcodecs::IMWRITE_JPEG_SAMPLING_FACTOR_444,
        ]);
    }
    let params = Vector::from_slice(&params);
    if image.rows().max(image.cols()) > limit {
        imgcodecs::imencode(".jpg", &resize(image, limit)?.0, &mut buf, &params)?;
    } else {
        imgcodecs::imencode(".jpg", image, &mut buf, &params)?;
    }
    Ok(buf.to_vec())
}
/// One moment of the page, kept until a question needs it.
#[derive(Clone)]
pub struct Shot {
    page: Vec<u8>,
    roi: Option<Vec<u8>>,
    /// Fingertip and crop size on the stored page.
    mark: Option<(Point, i32)>,
    sharpness: f64,
}
impl Shot {
    pub fn pointed(&self) -> bool {
        self.roi.is_some()
    }
    pub fn sharpness(&self) -> f64 {
        self.sharpness
    }
    /// Whether the finger rests on the same spot in both shots.
    pub fn same_spot(&self, other: &Self) -> bool {
        match (self.mark, other.mark) {
            (None, None) => true,
            (Some((a, side)), Some((b, _))) => {
                let d = a - b;
                d.x.abs().max(d.y.abs()) * 12 < side
            }
            _ => false,
        }
    }
    /// The page and fingertip images as the model receives them.
    pub fn render(&self, style: Style) -> Result<(String, Option<String>)> {
        let open = |bytes: &[u8]| -> Result<Mat> {
            let image = imgcodecs::imdecode(&Mat::from_slice(bytes)?, imgcodecs::IMREAD_COLOR)?;
            enhance::apply(&image, style)
        };
        let mut page = open(&self.page)?;
        if let Some((pos, side)) = self.mark {
            mark(&mut page, pos, side)?;
        }
        let roi = self
            .roi
            .as_deref()
            .map(|bytes| page_jpeg(&open(bytes)?, 800))
            .transpose()?;
        Ok((page_jpeg(&page, i32::MAX)?, roi))
    }
}
pub fn area(q: Quad) -> f32 {
    (0..4)
        .map(|i| cross(q[i], q[(i + 1) % 4]))
        .sum::<f32>()
        .abs()
        / 2.
}
pub fn sort_quad(mut q: Quad) -> Quad {
    let c = q.into_iter().fold(pt(0., 0.), |a, p| a + p) * 0.25;
    q.sort_by(|a, b| {
        (a.y - c.y)
            .atan2(a.x - c.x)
            .total_cmp(&(b.y - c.y).atan2(b.x - c.x))
    });
    let start = (0..4)
        .min_by(|&a, &b| (q[a].x + q[a].y).total_cmp(&(q[b].x + q[b].y)))
        .unwrap();
    q.rotate_left(start);
    q
}
pub fn inside(q: Quad, p: Point2f) -> bool {
    (0..4).all(|i| cross(q[(i + 1) % 4] - q[i], p - q[i]) >= -0.5)
}
fn median(mut a: Vec<f32>) -> f32 {
    a.sort_by(f32::total_cmp);
    a[a.len() / 2]
}
/// Square, so a page that turns can still be compared with itself.
pub const SIGNATURE: i32 = 64;
pub struct LabPage {
    pub plain: Mat,
    pub crop: Option<Mat>,
    pub marked: Mat,
    pub point: Option<Point>,
    pub matrix: Mat,
    pub corners: Quad,
}
pub struct Snapshot {
    pub lab: Option<LabPage>,
    pub shot: Shot,
    pub meter: Meter,
    pub signature: Vec<u8>,
    pub edges: Vec<u8>,
    pub hand_visible: bool,
    /// Quarter turns clockwise since the previous snapshot of the same page.
    pub turned: usize,
}
fn mark(image: &mut Mat, pos: Point, side: i32) -> Result<()> {
    let (w, h) = (image.cols(), image.rows());
    let x = (pos.x - side / 2).max(0);
    let y = (pos.y - side / 2).max(0);
    let x1 = (pos.x - side / 2 + side).min(w);
    let y1 = (pos.y - side / 2 + side).min(h);
    let mut stroke = |xa: f32, ya: f32, xb: f32, yb: f32| -> Result<()> {
        for j in ((ya + 0.5).floor() as i32).max(0)..((yb + 0.5).ceil() as i32).min(h) {
            for i in ((xa + 0.5).floor() as i32).max(0)..((xb + 0.5).ceil() as i32).min(w) {
                let a = (xb.min(i as f32 + 0.5) - xa.max(i as f32 - 0.5))
                    * (yb.min(j as f32 + 0.5) - ya.max(j as f32 - 0.5));
                let p = image.at_2d_mut::<core::Vec3b>(j, i)?;
                for k in 0..3 {
                    p[k] =
                        (p[k] as f32 * (1. - a) + if k == 2 { 255. * a } else { 0. }).round() as u8;
                }
            }
        }
        Ok(())
    };
    for v in [y, y1 - 1] {
        stroke(
            x as f32 - 0.5,
            v as f32 - 0.75,
            x1 as f32 - 0.5,
            v as f32 + 0.75,
        )?
    }
    for v in [x, x1 - 1] {
        stroke(
            v as f32 - 0.75,
            y as f32 - 0.5,
            v as f32 + 0.75,
            y1 as f32 - 0.5,
        )?
    }
    let (x, y) = (pos.x as f32, pos.y as f32);
    let r = 0.9375 / 2.;
    stroke(x - 15.5, y - r, x + 15.5, y + r)?;
    stroke(x - r, y - 15.5, x + r, y + 15.5)
}
fn project(matrix: &Mat, point: Point2f) -> Result<Point2f> {
    let mut mapped = Vector::<Point2f>::new();
    core::perspective_transform(
        &Vector::<Point2f>::from_slice(&[point]),
        &mut mapped,
        matrix,
    )?;
    Ok(mapped.get(0)?)
}

// A fixed paper coordinate system keeps the dwell tolerance independent of the camera resolution.
pub(super) fn dwell_point(quad: Option<Quad>, tip: Option<Point2f>) -> Result<Option<Point>> {
    let Some((q, p)) = quad.zip(tip).filter(|(q, p)| inside(*q, *p)) else {
        return Ok(None);
    };
    let matrix = imgproc::get_perspective_transform_slice_def(
        q,
        [pt(0., 0.), pt(800., 0.), pt(800., 800.), pt(0., 800.)],
    )?;
    let p = project(&matrix, p)?;
    Ok(Some(Point::new(p.x.round() as i32, p.y.round() as i32)))
}

fn snapshot(
    frame: &Mat,
    quad: Quad,
    tip: Option<Point2f>,
    limit: i32,
    lab: bool,
) -> Result<Snapshot> {
    let w = 1 + dist(quad[0], quad[1]).max(dist(quad[2], quad[3])).round() as i32;
    let h = 1 + dist(quad[1], quad[2]).max(dist(quad[3], quad[0])).round() as i32;
    ensure!(w > 1 && h > 1, "无效纸面");
    let matrix = imgproc::get_perspective_transform_slice_def(
        quad,
        [
            pt(0., 0.),
            pt((w - 1) as f32, 0.),
            pt((w - 1) as f32, (h - 1) as f32),
            pt(0., (h - 1) as f32),
        ],
    )?;
    let mut page = Mat::default();
    imgproc::warp_perspective_def(frame, &mut page, &matrix, Size::new(w, h))?;
    let mut thumb = Mat::default();
    imgproc::resize(
        &page,
        &mut thumb,
        Size::new(SIGNATURE, SIGNATURE),
        0.,
        0.,
        imgproc::INTER_AREA,
    )?;
    let mut gray = Mat::default();
    imgproc::cvt_color_def(&thumb, &mut gray, imgproc::COLOR_BGR2GRAY)?;
    let signature = gray.data_bytes()?.to_owned();
    let mut page_gray = Mat::default();
    imgproc::cvt_color_def(&page, &mut page_gray, imgproc::COLOR_BGR2GRAY)?;
    let mut edges = Mat::default();
    imgproc::canny_def(&page_gray, &mut edges, 45., 120.)?;
    let mut edge_thumb = Mat::default();
    imgproc::resize(
        &edges,
        &mut edge_thumb,
        Size::new(SIGNATURE / 2, SIGNATURE / 2),
        0.,
        0.,
        imgproc::INTER_AREA,
    )?;
    let plain = if lab {
        page.try_clone()?
    } else {
        Mat::default()
    };
    let mut mapped_point = None;
    let mut full_crop = None;
    let mut roi = None;
    let mut spot = None;
    let stored = encode(&page, limit, 95)?;
    if let Some(p) = tip.filter(|&p| inside(quad, p)) {
        let p = project(&matrix, p)?;
        let pos = Point::new(
            (p.x.round() as i32).clamp(0, w - 1),
            (p.y.round() as i32).clamp(0, h - 1),
        );
        let side = (0.44 * w.min(h) as f32).round().max(1.) as i32;
        let target = Rect::new(pos.x - side / 2, pos.y - side / 2, side, side);
        let visible = target & Rect::new(0, 0, w, h);
        let mut crop =
            Mat::new_rows_cols_with_default(side, side, core::CV_8UC3, Scalar::all(255.))?;
        page.roi(visible)?.copy_to(&mut crop.roi_mut(Rect::new(
            visible.x - target.x,
            visible.y - target.y,
            visible.width,
            visible.height,
        ))?)?;
        roi = Some(encode(&crop, 800, 95)?);
        let shrink = (limit as f32 / w.max(h) as f32).min(1.);
        let scaled = |v: i32| (v as f32 * shrink).round() as i32;
        spot = Some((Point::new(scaled(pos.x), scaled(pos.y)), scaled(side)));
        if lab {
            mapped_point = Some(pos);
            full_crop = Some(crop);
        }
        if lab {
            mark(&mut page, pos, side)?;
        }
    }
    let mut ripple = Mat::default();
    imgproc::laplacian_def(&page_gray, &mut ripple, core::CV_16S)?;
    let (mut mean, mut spread) = (Scalar::default(), Scalar::default());
    core::mean_std_dev_def(&ripple, &mut mean, &mut spread)?;
    Ok(Snapshot {
        shot: Shot {
            page: stored,
            roi,
            mark: spot,
            sharpness: spread[0],
        },
        meter: Meter {
            time: 0.,
            white: percentile(&page_gray, 0.75)?,
            clipped: page_gray
                .data_bytes()?
                .iter()
                .filter(|&&v| v >= 250)
                .count() as f32
                / page_gray.total() as f32,
        },
        lab: lab.then(|| LabPage {
            plain,
            crop: full_crop,
            marked: page,
            point: mapped_point,
            matrix,
            corners: quad,
        }),
        signature,
        edges: edge_thumb.data_bytes()?.to_vec(),
        hand_visible: tip.is_some(),
        turned: 0,
    })
}
pub struct Flow {
    paper: Paper,
    pub hands: hands::Hands,
    pub lab: bool,
    /// A fixed rotation in degrees for development. Pages turn upright by themselves otherwise.
    pub rotation: Option<usize>,
    /// Skips page detection and uses the whole picture, turned clockwise by this many degrees.
    pub whole: Option<usize>,
    /// Quarter turns clockwise that show the camera picture with the page upright.
    pub view: usize,
    reader: orientation::Reader,
    decision: orientation::Decision,
    saved_turn: Option<usize>,
    recent: VecDeque<Point2f>,
    filtered: Option<(Point2f, f64)>,
}
pub type Observation = (Option<Quad>, Option<Point2f>, Option<Snapshot>);
impl Flow {
    pub fn new() -> Result<Self> {
        Ok(Self {
            paper: Paper::new()?,
            hands: hands::Hands::new()?,
            lab: false,
            rotation: None,
            whole: None,
            view: 0,
            reader: orientation::Reader::new()?,
            decision: Default::default(),
            saved_turn: None,
            recent: VecDeque::new(),
            filtered: None,
        })
    }
    /// Finds the page and fingertip on at most 1920 pixels, whatever the camera
    /// delivers. Only the page image itself is cut from the full frame.
    pub fn analyze(&mut self, frame: &Mat, now: f64, save: bool) -> Result<Observation> {
        if frame.cols().max(frame.rows()) <= 1920 {
            let (seen, q, tip) = self.track(frame, now)?;
            return self.finish(frame, now, save, (seen, q, tip));
        }
        let (small, scale) = resize(frame, 1920)?;
        let (seen, q, tip) = self.track(&small, now)?;
        let full = |p: Point2f| p * (1. / scale);
        for (joints, _) in &mut self.hands.skeletons {
            *joints = joints.map(full);
        }
        self.finish(
            frame,
            now,
            save,
            (seen, q.map(|q| q.map(full)), tip.map(full)),
        )
    }
    fn finish(
        &mut self,
        frame: &Mat,
        now: f64,
        save: bool,
        (seen, q, tip): (bool, Option<Quad>, Option<Point2f>),
    ) -> Result<Observation> {
        let Some(quad) = q else {
            return Ok((None, tip, None));
        };
        if let Some(degrees) = self.whole {
            self.view = degrees / 90 % 4;
        } else if self.rotation.is_none() {
            self.orient(frame, quad, now, save)?;
        }
        let mut image = save.then(|| self.snapshot(frame, quad, tip)).transpose()?;
        if let Some(snapshot) = &mut image {
            snapshot.hand_visible |= seen;
        }
        Ok((q, tip, image))
    }
    fn orient(&mut self, frame: &Mat, quad: Quad, now: f64, save: bool) -> Result<()> {
        if self.paper.fresh {
            self.decision.restart();
            self.saved_turn = None;
        }
        if save && self.decision.due(now) {
            let text = self.reader.read(frame, quad)?;
            // From the wrist towards the fingers. Two hands at odds cancel out.
            let reach = self
                .hands
                .skeletons
                .iter()
                .map(|(joints, _)| joints[9] - joints[0])
                .fold(pt(0., 0.), |a, v| {
                    a + v * (1. / dist(v, pt(0., 0.)).max(1.))
                });
            let hand = (dist(reach, pt(0., 0.)) > 0.5).then_some(reach);
            self.decision.observe(text, quad, hand, now);
        }
        if self.decision.sure {
            let up = orientation::up(turned(quad, self.decision.turn()));
            let needed = -90. - up.y.atan2(up.x).to_degrees();
            // Past the halfway point, so a page lying at 45 degrees does not flip the view.
            let off = (needed - 90. * self.view as f32 + 180.).rem_euclid(360.) - 180.;
            if off.abs() > 60. {
                self.view = (needed / 90.).round().rem_euclid(4.) as usize;
            }
        }
        Ok(())
    }
    pub fn snapshot(&mut self, frame: &Mat, quad: Quad, tip: Option<Point2f>) -> Result<Snapshot> {
        if let Some(degrees) = self.whole {
            return snapshot(frame, turned(quad, degrees / 90), tip, 2000, self.lab);
        }
        if let Some(degrees) = self.rotation {
            let quad = turned(sort_quad(quad), degrees / 90);
            return snapshot(frame, quad, tip, 1400, self.lab);
        }
        let turn = self.decision.turn();
        let mut image = snapshot(frame, turned(quad, turn), tip, 1400, self.lab)?;
        image.turned = (turn + 4 - self.saved_turn.unwrap_or(turn)) % 4;
        self.saved_turn = Some(turn);
        Ok(image)
    }
    fn track(&mut self, frame: &Mat, now: f64) -> Result<(bool, Option<Quad>, Option<Point2f>)> {
        let (seen, hint) = self.hands.locate(frame, now)?;
        let q = if self.whole.is_some() {
            let (w, h) = (frame.cols() as f32, frame.rows() as f32);
            Some([pt(0., 0.), pt(w, 0.), pt(w, h), pt(0., h)])
        } else {
            self.paper.find(frame, now, hint)?
        };
        let raw = match (seen, q) {
            // Without a page, skin tones on the desk look like a fingertip.
            _ if self.whole.is_some() => hint,
            (false, Some(quad)) => hands::partial(frame, quad)?,
            _ => hint,
        };
        let tip = raw.map(|p| {
            let old = self
                .filtered
                .filter(|(v, t)| now - t <= 0.25 && dist(*v, p) < 0.095 * frame.cols() as f32);
            if old.is_none() {
                self.recent.clear()
            }
            self.recent.push_back(p);
            if self.recent.len() > 3 {
                self.recent.pop_front();
            }
            let filtered = if let Some((v, t)) = old {
                let m = pt(
                    median(self.recent.iter().map(|p| p.x).collect()),
                    median(self.recent.iter().map(|p| p.y).collect()),
                );
                let drift = dist(v, m) / frame.cols() as f32;
                let tau = 0.112 - 0.1 * ((drift - 0.0015) / 0.0135).clamp(0., 1.);
                v + (m - v) * (1. - (-((now - t) as f32) / tau).exp())
            } else {
                p
            };
            self.filtered = Some((filtered, now));
            filtered
        });
        Ok((seen, q, tip))
    }
}
