//! Finds the page with a small segmentation network. The network draws the whole
//! sheet, including parts under a hand, a missing corner or past the picture's edge,
//! so desk patterns and weak contrast matter far less than they do for edge detection.
use super::{
    hands,
    vision::{area, dist, dot, inside, pt, sort_quad, Quad},
};
use crate::sensors::orientation::turned;
use anyhow::Result;
use opencv::{
    core::{self, Mat, Point, Point2f, Scalar, Size, Vector},
    imgproc,
    prelude::*,
};

const WIDTH: i32 = 320;
const HEIGHT: i32 = 192;
/// Share of the canvas the picture fills. The rest is room for a page that continues outside it.
const FILL: f32 = 0.825;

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
fn center(q: Quad) -> Point2f {
    (q[0] + q[1] + q[2] + q[3]) * 0.25
}

pub struct Paper {
    net: ort::session::Session,
    last: Option<(Quad, f64)>,
    /// A different page, waiting for a second frame to confirm it.
    rival: Option<(Quad, f64)>,
    /// The current page could not be followed from the previous one.
    pub fresh: bool,
}
impl Paper {
    pub fn new() -> Result<Self> {
        Ok(Self {
            net: hands::load("studypal_page_v1.onnx")?,
            last: None,
            rival: None,
            fresh: true,
        })
    }
    /// `tip` is the pointing finger. It decides which of several sheets is meant.
    pub fn find(&mut self, frame: &Mat, now: f64, tip: Option<Point2f>) -> Result<Option<Quad>> {
        let recent = self.last.filter(|(_, t)| now - t <= 1.);
        let hint = tip.or(recent.map(|(q, _)| center(q)));
        let found = self.detect(frame, hint)?;
        let Some((old, seen)) = recent else {
            self.fresh = true;
            self.rival = None;
            self.last = found.map(|q| (q, now));
            return Ok(found);
        };
        self.fresh = false;
        let Some(q) = found else {
            // A single missed frame should not blink the page away.
            return Ok((now - seen < 0.3).then_some(old));
        };
        let (q, moved) = align(q, old);
        let side = area(old).max(1.).sqrt();
        if moved > 0.3 * side {
            let confirmed = self
                .rival
                .is_some_and(|(r, t)| now - t <= 0.5 && align(q, r).1 < 0.15 * side);
            if !confirmed && now - seen < 0.3 {
                self.rival = Some((q, now));
                return Ok(Some(old));
            }
            self.fresh = true;
        }
        self.rival = None;
        // Hold a resting outline steady and follow a moving one at once.
        let follow = ((moved / side - 0.004) / 0.02).clamp(0.2, 1.);
        let q = std::array::from_fn(|i| old[i] + (q[i] - old[i]) * follow);
        self.last = Some((q, now));
        Ok(Some(q))
    }
    fn detect(&mut self, frame: &Mat, hint: Option<Point2f>) -> Result<Option<Quad>> {
        let (w, h) = (frame.cols() as f32, frame.rows() as f32);
        let scale = (WIDTH as f32 * FILL / w).min(HEIGHT as f32 * FILL / h);
        let left = (WIDTH as f32 - w * scale) / 2.;
        let top = (HEIGHT as f32 - h * scale) / 2.;
        // Shrink with area averaging first, then place at a subpixel offset.
        let mut small = Mat::default();
        let size = Size::new(
            (w * scale * 1.5).round() as i32,
            (h * scale * 1.5).round() as i32,
        );
        imgproc::resize(frame, &mut small, size, 0., 0., imgproc::INTER_AREA)?;
        let k = 1. / 1.5;
        let place = Mat::from_slice_2d(&[
            [k, 0., left as f64 + k / 2. - 0.5],
            [0., k, top as f64 + k / 2. - 0.5],
        ])?;
        let mut canvas = Mat::default();
        imgproc::warp_affine(
            &small,
            &mut canvas,
            &place,
            Size::new(WIDTH, HEIGHT),
            imgproc::INTER_LINEAR,
            core::BORDER_CONSTANT,
            Scalar::all(114.),
        )?;
        let bytes = canvas.data_bytes()?;
        let mut input = Vec::with_capacity(4 * (WIDTH * HEIGHT) as usize);
        for channel in [2, 1, 0] {
            input.extend(
                bytes
                    .iter()
                    .skip(channel)
                    .step_by(3)
                    .map(|&v| v as f32 / 255.),
            );
        }
        let hint = hint.map(|p| p * scale + pt(left, top));
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                input.push(hint.map_or(0., |p| {
                    let d = pt(x as f32, y as f32) - p;
                    (-dot(d, d) / 128.).exp()
                }));
            }
        }
        let tensor = ort::value::TensorRef::from_array_view((
            [1, 4, HEIGHT as usize, WIDTH as usize],
            input.as_slice(),
        ))?;
        let outputs = self.net.run(ort::inputs![tensor])?;
        let logits = outputs[0].try_extract_tensor::<f32>()?.1;
        let Some(q) = outline(logits)? else {
            return Ok(None);
        };
        let q = sort_quad(q.map(|p| ((p + pt(0.5, 0.5)) * 0.5 - pt(left, top)) * (1. / scale)));
        let room = 0.15 * w.max(h);
        let near = |p: Point2f| p.x > -room && p.y > -room && p.x < w + room && p.y < h + room;
        Ok(Some(q).filter(|q| q.iter().all(|&p| near(p)) && inside(*q, center(*q))))
    }
}

/// Four fitted edges around the mask, on a canvas twice the network's input size.
fn outline(logits: &[f32]) -> Result<Option<Quad>> {
    let half = Mat::from_slice(logits)?;
    let half = half.reshape(1, HEIGHT / 2)?;
    let mut soft = Mat::default();
    imgproc::resize(
        &half,
        &mut soft,
        Size::new(WIDTH * 2, HEIGHT * 2),
        0.,
        0.,
        imgproc::INTER_LINEAR,
    )?;
    let mut mask = Mat::default();
    core::compare(&soft, &0., &mut mask, core::CMP_GT)?;
    let mut contours = Vector::<Vector<Point>>::new();
    imgproc::find_contours_def(
        &mask,
        &mut contours,
        imgproc::RETR_EXTERNAL,
        imgproc::CHAIN_APPROX_NONE,
    )?;
    let mut best = None;
    let mut size = 0.02 * (WIDTH * HEIGHT * 4) as f64;
    for c in contours {
        let a = imgproc::contour_area_def(&c)?;
        if a > size {
            size = a;
            best = Some(c);
        }
    }
    let Some(contour) = best else {
        return Ok(None);
    };
    let mut hull = Vector::<Point>::new();
    imgproc::convex_hull_def(&contour, &mut hull)?;
    let mut rough = Vector::<Point>::new();
    if hull.len() < 4 {
        return Ok(None);
    }
    imgproc::approx_poly_n_def(&hull, &mut rough, 4)?;
    if rough.len() != 4 || size / imgproc::contour_area_def(&rough)?.max(1.) < 0.8 {
        return Ok(None);
    }
    let float = |p: Point| pt(p.x as f32, p.y as f32);
    let corners: Vec<Point2f> = rough.iter().map(float).collect();
    let points: Vec<Point2f> = contour.iter().map(float).collect();
    let mut lines = Vec::new();
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let length = dist(a, b).max(1.);
        let along = (b - a) * (1. / length);
        let across = pt(-along.y, along.x);
        // Corners round off, so fit the middle of each edge.
        let edge: Vector<Point2f> = points
            .iter()
            .copied()
            .filter(|&p| {
                let t = dot(p - a, along) / length;
                t > 0.1 && t < 0.9 && dot(p - a, across).abs() < 0.06 * length + 4.
            })
            .collect();
        if edge.len() < 10 {
            lines.push((a, along));
            continue;
        }
        let mut line = core::Vec4f::default();
        imgproc::fit_line(&edge, &mut line, imgproc::DIST_HUBER, 0., 0.01, 0.01)?;
        lines.push((pt(line[2], line[3]), pt(line[0], line[1])));
    }
    let mut q = [pt(0., 0.); 4];
    for i in 0..4 {
        let ((a, u), (b, v)) = (lines[(i + 3) % 4], lines[i]);
        let cross = u.x * v.y - u.y * v.x;
        if cross.abs() < 0.1 {
            return Ok(None);
        }
        let d = b - a;
        q[i] = a + u * ((d.x * v.y - d.y * v.x) / cross);
    }
    Ok(Some(q))
}
