use super::{
    hands,
    orientation::{self, turned},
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
pub fn resize(image: &Mat, limit: i32) -> Result<(Mat, f32)> {
    let scale = (limit as f64 / image.rows().max(image.cols()) as f64).min(1.);
    let mut out = Mat::default();
    imgproc::resize(
        image,
        &mut out,
        Size::default(),
        scale,
        scale,
        imgproc::INTER_AREA,
    )?;
    Ok((out, scale as f32))
}
pub fn jpeg(image: &Mat, limit: i32) -> Result<String> {
    let mut buf = Vector::new();
    let params = Vector::from_slice(&[imgcodecs::IMWRITE_JPEG_QUALITY, 88]);
    if image.rows().max(image.cols()) > limit {
        imgcodecs::imencode(".jpg", &resize(image, limit)?.0, &mut buf, &params)?;
    } else {
        imgcodecs::imencode(".jpg", image, &mut buf, &params)?;
    }
    Ok(format!(
        "data:image/jpeg;base64,{}",
        STANDARD.encode(buf.as_slice())
    ))
}
fn area(q: Quad) -> f32 {
    (0..4)
        .map(|i| cross(q[i], q[(i + 1) % 4]))
        .sum::<f32>()
        .abs()
        / 2.
}
fn sort_quad(mut q: Quad) -> Quad {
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
/// Keeps each corner's identity when the page is detected again. Sorting by
/// position alone picks another first corner near 45 degrees. Also returns how
/// far the corners moved.
fn align(q: Quad, old: Quad) -> (Quad, f32) {
    (0..4)
        .map(|turn| {
            let q = turned(q, turn);
            (q, (0..4).map(|i| dist(q[i], old[i])).sum::<f32>() / 4.)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}
fn inside(q: Quad, p: Point2f) -> bool {
    (0..4).all(|i| cross(q[(i + 1) % 4] - q[i], p - q[i]) >= -0.5)
}
fn median(mut a: Vec<f32>) -> f32 {
    a.sort_by(f32::total_cmp);
    a[a.len() / 2]
}
/// Fit each visible edge independently. A covered corner does not invalidate
/// the samples along the rest of its two edges.
fn tracked(q: Quad, gray: &Mat, edges: &Mat) -> Result<Option<Quad>> {
    let (w, h) = (gray.cols(), gray.rows());
    let buf = gray.data_bytes()?;
    let edge = edges.data_bytes()?;
    let at = |p: Point2f| {
        let x = p.x.round() as i32;
        let y = p.y.round() as i32;
        (x >= 0 && x < w && y >= 0 && y < h).then(|| (y * w + x) as usize)
    };
    let mut lines = [None; 4];
    let mut shifts = vec![];
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let e = (b - a) * (1. / dist(a, b).max(1.));
        let n = pt(-e.y, e.x);
        let mut samples = Vec::new();
        for j in 1..32 {
            let t = j as f32 / 32.;
            let base = a + (b - a) * t;
            let mut best = None;
            let mut score = 0.;
            for offset in -11..=11 {
                let p = base + n * (offset as f32);
                let (Some(k), Some(ki), Some(ko)) = (at(p), at(p + n * 3.), at(p - n * 3.)) else {
                    continue;
                };
                if edge[k] == 0 {
                    continue;
                }
                let contrast = buf[ki] as f32 - buf[ko] as f32;
                let s = contrast.abs().min(70.) - 1.7 * (offset as f32).abs();
                if s > 12. && s > score {
                    score = s;
                    best = Some(offset as f32)
                }
            }
            if let Some(v) = best {
                samples.push((t, v));
            }
        }
        if samples.len() < 13 {
            continue;
        }
        let left: Vec<_> = samples.iter().filter(|v| v.0 < 0.5).map(|v| v.1).collect();
        let right: Vec<_> = samples.iter().filter(|v| v.0 >= 0.5).map(|v| v.1).collect();
        if left.len() < 4 || right.len() < 4 {
            continue;
        }
        let (l, r) = (median(left), median(right));
        let predict = |t: f32| l + (r - l) * (t - 0.25) * 2.;
        if samples
            .iter()
            .filter(|(t, d)| (d - predict(*t)).abs() < 2.8)
            .count()
            * 3
            < samples.len() * 2
        {
            continue;
        }
        lines[i] = Some((a + n * predict(0.), b + n * predict(1.)));
        shifts.push((n, (l + r) / 2.));
    }
    if shifts.len() < 3 {
        return Ok(None);
    }
    // Estimate page translation from visible normals for a completely hidden side.
    let (mut xx, mut xy, mut yy, mut dx, mut dy) = (0., 0., 0., 0., 0.);
    for (n, d) in shifts {
        xx += n.x * n.x;
        xy += n.x * n.y;
        yy += n.y * n.y;
        dx += n.x * d;
        dy += n.y * d;
    }
    let det = xx * yy - xy * xy;
    if det.abs() < 0.01 {
        return Ok(None);
    }
    let motion = pt((yy * dx - xy * dy) / det, (xx * dy - xy * dx) / det);
    let side = |i: usize| lines[i].unwrap_or((q[i] + motion, q[(i + 1) % 4] + motion));
    let mut out = q;
    for i in 0..4 {
        let (a, b) = side((i + 3) % 4);
        let (c, d) = side(i);
        let div = cross(b - a, d - c);
        if div.abs() < 1. {
            return Ok(None);
        }
        let p = a + (b - a) * (cross(c - a, d - c) / div);
        let drift = dist(p, q[i]);
        if drift > 0.065 * w as f32 || at(p).is_none() {
            return Ok(None);
        }
        if drift > 0.9 {
            out[i] = q[i] + (p - q[i]) * if drift > 3. { 0.85 } else { 0.55 }
        }
    }
    Ok(Some(out))
}
fn proposal(net: &mut ort::session::Session, frame: &Mat) -> Result<Option<Rect>> {
    let s = 960. / frame.cols().max(frame.rows()) as f64;
    let mut small = Mat::default();
    imgproc::resize(
        frame,
        &mut small,
        Size::default(),
        s,
        s,
        imgproc::INTER_LINEAR,
    )?;
    let (x, y) = ((960 - small.cols()) / 2, (960 - small.rows()) / 2);
    let mut boximg = Mat::new_rows_cols_with_default(960, 960, core::CV_8UC3, Scalar::all(114.))?;
    small.copy_to(&mut boximg.roi_mut(Rect::new(x, y, small.cols(), small.rows()))?)?;
    let mut planes = Vector::<Mat>::new();
    core::split(&boximg, &mut planes)?;
    let mut chw = Vec::with_capacity(3 * 960 * 960);
    for channel in [2, 1, 0] {
        let mut float = Mat::default();
        planes
            .get(channel)?
            .convert_to(&mut float, core::CV_32F, 1. / 255., 0.)?;
        chw.extend_from_slice(float.data_typed::<f32>()?);
    }
    let tensor = ort::value::TensorRef::from_array_view(([1, 3, 960, 960], chw.as_slice()))?;
    let outputs = net.run(ort::inputs![tensor])?;
    let (_, v) = outputs[0].try_extract_tensor::<f32>()?;
    let n = v.len() / 5;
    let best = v[4 * n..]
        .iter()
        .enumerate()
        .filter(|(_, f)| **f >= 0.28)
        .max_by(|a, b| a.1.total_cmp(b.1));
    Ok(best.map(|(i, _)| {
        let w = v[2 * n + i];
        let h = v[3 * n + i];
        Rect::new(
            ((v[i] - w / 2. - x as f32) / s as f32) as i32,
            ((v[n + i] - h / 2. - y as f32) / s as f32) as i32,
            (w / s as f32) as i32,
            (h / s as f32) as i32,
        )
    }))
}
struct Paper {
    previous: Option<Quad>,
    last: Option<(Quad, f64)>,
    /// The current page could not be followed from the previous one.
    fresh: bool,
    net: ort::session::Session,
    until: f64,
    proposal: Option<Rect>,
}
impl Paper {
    fn find(&mut self, frame: &Mat, now: f64, hint: Option<Point2f>) -> Result<Option<Quad>> {
        let (small, s) = resize(frame, 720)?;
        let (w, h) = (small.cols(), small.rows());
        let mut gray = Mat::default();
        imgproc::cvt_color_def(&small, &mut gray, imgproc::COLOR_BGR2GRAY)?;
        let mut smooth = Mat::default();
        imgproc::gaussian_blur_def(&gray, &mut smooth, Size::new(5, 5), 0.)?;
        let mut edges = Mat::default();
        imgproc::canny_def(&smooth, &mut edges, 30., 90.)?;
        if let Some(old) = self.previous {
            if hint.is_none_or(|p| inside(old, p)) {
                if let Some(q) = tracked(old.map(|p| p * s), &smooth, &edges)? {
                    let q = q.map(|p| p * (1. / s));
                    self.previous = Some(q);
                    self.last = Some((q, now));
                    self.fresh = false;
                    return Ok(self.previous);
                }
            }
        }
        if now >= self.until {
            self.proposal = proposal(&mut self.net, &small)?;
            self.until = now + 0.4;
        }
        let mut paper = Mat::default();
        imgproc::threshold(
            &smooth,
            &mut paper,
            0.,
            255.,
            imgproc::THRESH_BINARY | imgproc::THRESH_OTSU,
        )?;
        let mut hsv = Mat::default();
        imgproc::cvt_color_def(&small, &mut hsv, imgproc::COLOR_BGR2HSV)?;
        let mut neutral = Mat::default();
        core::in_range(
            &hsv,
            &Scalar::new(0., 0., 58., 0.),
            &Scalar::new(179., 76., 255., 0.),
            &mut neutral,
        )?;
        let kernel = imgproc::get_structuring_element_def(imgproc::MORPH_RECT, Size::new(5, 5))?;
        let mut best = None;
        let mut top = 0.;
        for mask in [&paper, &neutral, &edges] {
            let mut closed = Mat::default();
            imgproc::morphology_ex_def(mask, &mut closed, imgproc::MORPH_CLOSE, &kernel)?;
            let mut contours = Vector::<Vector<Point>>::new();
            imgproc::find_contours_def(
                &closed,
                &mut contours,
                imgproc::RETR_LIST,
                imgproc::CHAIN_APPROX_SIMPLE,
            )?;
            for c in contours {
                let a = imgproc::contour_area_def(&c)? as f32;
                let canvas = (w * h) as f32;
                if a < 0.045 * canvas {
                    continue;
                }
                let mut hull = Vector::<Point>::new();
                imgproc::convex_hull_def(&c, &mut hull)?;
                if hull.len() < 4 {
                    continue;
                }
                let mut fit = Vector::<Point>::new();
                imgproc::approx_poly_n_def(&hull, &mut fit, 4)?;
                if fit.len() != 4 {
                    continue;
                }
                let q = sort_quad(std::array::from_fn(|i| {
                    let p = fit.get(i).unwrap();
                    pt(p.x as f32, p.y as f32)
                }));
                let size = area(q);
                if size > 0.97 * canvas
                    || imgproc::contour_area_def(&hull)? as f32 / size < 0.87
                    || q.iter().any(|p| {
                        p.x < -2. || p.y < -2. || p.x > w as f32 + 1. || p.y > h as f32 + 1.
                    })
                {
                    continue;
                }
                let rect = imgproc::bounding_rect(&fit)?;
                let overlap = self.proposal.map_or(0., |b| {
                    let inter = (b & rect).area().max(0) as f32;
                    inter / (b.area() as f32 + rect.area() as f32 - inter).max(1.)
                });
                let mut fill = Mat::zeros(h, w, core::CV_8U)?.to_mat()?;
                imgproc::fill_convex_poly_def(&mut fill, &fit, Scalar::all(255.))?;
                let score = 1.5 * size / canvas
                    + 0.4 * (core::mean(&gray, &fill)?[0] / 255.) as f32
                    + 1.3 * overlap
                    + if hint.is_some_and(|p| inside(q, p * s)) {
                        0.75
                    } else {
                        0.
                    };
                if score > top {
                    best = Some(q.map(|p| p * (1. / s)));
                    top = score
                }
            }
        }
        if let Some(q) = &mut best {
            self.fresh = true;
            if let Some((old, _)) = self.last.filter(|(_, t)| now - t <= 1.) {
                let (aligned, moved) = align(*q, old);
                *q = aligned;
                self.fresh = moved > 0.3 * area(old).sqrt();
            }
            self.last = Some((*q, now));
        }
        self.previous = best;
        Ok(best)
    }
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
    pub page: String,
    pub roi: Option<String>,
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

fn snapshot(frame: &Mat, quad: Quad, tip: Option<Point2f>, lab: bool) -> Result<Snapshot> {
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
        roi = Some(jpeg(&crop, 800)?);
        if lab {
            mapped_point = Some(pos);
            full_crop = Some(crop);
        }
        mark(&mut page, pos, side)?;
    }
    Ok(Snapshot {
        page: jpeg(&page, 1400)?,
        lab: lab.then(|| LabPage {
            plain,
            crop: full_crop,
            marked: page,
            point: mapped_point,
            matrix,
            corners: quad,
        }),
        roi,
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
            paper: Paper {
                previous: None,
                last: None,
                fresh: true,
                net: hands::load("yolo_doc_v1.onnx")?,
                until: 0.,
                proposal: None,
            },
            hands: hands::Hands::new()?,
            lab: false,
            rotation: None,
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
        if self.rotation.is_none() {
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
        if let Some(degrees) = self.rotation {
            return snapshot(frame, turned(sort_quad(quad), degrees / 90), tip, self.lab);
        }
        let turn = self.decision.turn();
        let mut image = snapshot(frame, turned(quad, turn), tip, self.lab)?;
        image.turned = (turn + 4 - self.saved_turn.unwrap_or(turn)) % 4;
        self.saved_turn = Some(turn);
        Ok(image)
    }
    fn track(&mut self, frame: &Mat, now: f64) -> Result<(bool, Option<Quad>, Option<Point2f>)> {
        let (seen, hint) = self.hands.locate(frame, now)?;
        let q = self.paper.find(frame, now, hint)?;
        let raw = match (seen, q) {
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
