use super::{
    models,
    vision::{dist, dot, pt, resize, Quad},
};
use anyhow::Result;
use opencv::{
    core::{self, Mat, Point, Point2f as P, Rect, Scalar, Size, Vector},
    imgproc,
    prelude::*,
};

pub struct Hands {
    palm: ort::session::Session,
    pose: ort::session::Session,
    anchors: Vec<P>,
    pub skeletons: Vec<([P; 21], bool)>,
    tracks: Vec<JointTrack>,
}
struct JointTrack {
    joints: [P; 21],
    time: f64,
}
struct Palm {
    center: P,
    size: P,
    keys: [P; 7],
    score: f32,
}
fn iou(a: &Palm, b: &Palm) -> f32 {
    let extent = |a: f32, aw: f32, b: f32, bw: f32| {
        ((a + aw / 2.).min(b + bw / 2.) - (a - aw / 2.).max(b - bw / 2.)).max(0.)
    };
    let area = extent(a.center.x, a.size.x, b.center.x, b.size.x)
        * extent(a.center.y, a.size.y, b.center.y, b.size.y);
    area / (a.size.x * a.size.y + b.size.x * b.size.y - area).max(1.)
}
pub fn load(name: &str) -> Result<ort::session::Session> {
    #[cfg(target_os = "macos")]
    crate::native::init_ort()?;
    Ok(ort::session::Session::builder()?
        .with_intra_threads(3)?
        // Idle pool threads would otherwise busy-wait between frames.
        .with_intra_op_spinning(false)?
        // Without the arena, memory for each input size is returned after use instead of
        // being kept for every page size the reader has seen.
        .with_execution_providers([ort::execution_providers::CPUExecutionProvider::default()
            .with_arena_allocator(false)
            .build()])?
        .commit_from_file(models().join(name))?)
}
fn infer<'a>(
    net: &'a mut ort::session::Session,
    image: &Mat,
) -> Result<ort::session::SessionOutputs<'a>> {
    let mut rgb = Mat::default();
    imgproc::cvt_color_def(image, &mut rgb, imgproc::COLOR_BGR2RGB)?;
    let mut floats = Mat::default();
    rgb.convert_to(&mut floats, core::CV_32F, 1. / 255., 0.)?;
    let packed = floats.reshape(1, 1)?;
    let tensor = ort::value::TensorRef::from_array_view((
        [1, image.rows() as usize, image.cols() as usize, 3],
        packed.data_typed::<f32>()?,
    ))?;
    Ok(net.run(ort::inputs![tensor])?)
}
impl Hands {
    pub fn new() -> Result<Self> {
        let mut anchors = vec![];
        for (grid, repeats) in [(24, 2), (12, 6)] {
            for y in 0..grid {
                for x in 0..grid {
                    for _ in 0..repeats {
                        anchors.push(pt(
                            (x as f32 + 0.5) * 192. / grid as f32,
                            (y as f32 + 0.5) * 192. / grid as f32,
                        ));
                    }
                }
            }
        }
        Ok(Self {
            palm: load("palm_detection_mediapipe_2023feb.onnx")?,
            pose: load("handpose_estimation_mediapipe_2023feb.onnx")?,
            anchors,
            skeletons: Vec::new(),
            tracks: Vec::new(),
        })
    }
    pub fn locate(&mut self, frame: &Mat, now: f64) -> Result<(bool, Option<P>)> {
        self.skeletons.clear();
        self.tracks.retain(|t| now - t.time <= 0.2);
        let mut previous = std::mem::take(&mut self.tracks);
        let scale = 192. / frame.cols().max(frame.rows()) as f32;
        let mut resized = Mat::default();
        imgproc::resize(
            frame,
            &mut resized,
            Size::default(),
            scale as f64,
            scale as f64,
            imgproc::INTER_AREA,
        )?;
        let dx = (192 - resized.cols()) / 2;
        let dy = (192 - resized.rows()) / 2;
        let mut input = Mat::new_rows_cols_with_default(192, 192, core::CV_8UC3, Scalar::all(0.))?;
        resized.copy_to(&mut input.roi_mut(Rect::new(
            dx,
            dy,
            resized.cols(),
            resized.rows(),
        ))?)?;
        let out = infer(&mut self.palm, &input)?;
        let boxes = &out[0];
        let scores = &out[1];
        let mut detected = Vec::new();
        for ((v, &logit), anchor) in boxes
            .try_extract_tensor::<f32>()?
            .1
            .as_chunks::<18>()
            .0
            .iter()
            .zip(scores.try_extract_tensor::<f32>()?.1)
            .zip(&self.anchors)
        {
            if logit < 0. {
                continue;
            }
            let map = |i: usize| {
                pt(
                    (anchor.x + v[i] - dx as f32) / scale,
                    (anchor.y + v[i + 1] - dy as f32) / scale,
                )
            };
            detected.push(Palm {
                center: map(0),
                size: pt(v[2] / scale, v[3] / scale),
                keys: std::array::from_fn(|i| map(4 + i * 2)),
                score: logit,
            });
        }
        detected.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Palm> = Vec::new();
        for p in detected {
            if kept.iter().all(|b| iou(&p, b) < 0.3) {
                kept.push(p);
                if kept.len() == 2 {
                    break;
                }
            }
        }
        let mut seen = false;
        let mut tips = vec![];
        for palm in &kept {
            // Align the wrist-to-middle-finger axis to the top of the landmark crop.
            let finger = palm.keys[2] - palm.keys[0];
            let len = dist(finger, pt(0., 0.)).max(1.);
            let y = finger * (-1. / len);
            let x = pt(y.y, -y.x);
            let projected = palm.keys.map(|p| pt(dot(p, x), dot(p, y)));
            let mut lo = pt(f32::INFINITY, f32::INFINITY);
            let mut hi = pt(f32::NEG_INFINITY, f32::NEG_INFINITY);
            for p in projected {
                lo.x = lo.x.min(p.x);
                lo.y = lo.y.min(p.y);
                hi.x = hi.x.max(p.x);
                hi.y = hi.y.max(p.y);
            }
            let side = 3. * (hi.x - lo.x).max(hi.y - lo.y);
            if side < 8. {
                continue;
            }
            let c = (hi + lo) * 0.5 - pt(0., 0.4 * (hi.y - lo.y));
            let center = x * c.x + y * c.y;
            let map = |u: f32, v: f32| {
                center + x * ((u / 224. - 0.5) * side) + y * ((v / 224. - 0.5) * side)
            };
            let affine = imgproc::get_affine_transform_slice(
                [map(0., 0.), map(224., 0.), map(0., 224.)],
                [pt(0., 0.), pt(224., 0.), pt(0., 224.)],
            )?;
            let mut crop = Mat::default();
            imgproc::warp_affine_def(frame, &mut crop, &affine, Size::new(224, 224))?;
            let out = infer(&mut self.pose, &crop)?;
            if out[1].try_extract_tensor::<f32>()?.1[0] < 0.5 {
                continue;
            }
            seen = true;
            let image = &out[0];
            let loc = image.try_extract_tensor::<f32>()?.1;
            let world = &out[3];
            let xyz = world.try_extract_tensor::<f32>()?.1;
            let points: [P; 21] = std::array::from_fn(|i| map(loc[i * 3], loc[i * 3 + 1]));
            let d = |a: usize, b: usize| {
                (0..3)
                    .map(|k| (xyz[3 * a + k] - xyz[3 * b + k]).powi(2))
                    .sum::<f32>()
                    .sqrt()
            };
            let straight = |a: usize| {
                d(a, a + 3) / (d(a, a + 1) + d(a + 1, a + 2) + d(a + 2, a + 3)).max(1e-6)
            };
            let axis = points[8] - points[5];
            let length = dist(points[8], points[5]).max(1.);
            let folded = [9, 13, 17]
                .into_iter()
                .filter(|&i| straight(i) < 0.87)
                .count();
            let lead = [12, 16, 20]
                .into_iter()
                .map(|i| dot(points[8] - points[i], axis) / length)
                .fold(f32::INFINITY, f32::min);
            let length2 = (5..8).map(|i| dist(points[i], points[i + 1])).sum::<f32>();
            let pointing = (straight(5) >= 0.91 && folded >= 2)
                || (lead > 0.43 * dist(points[0], points[9]) && length > 0.95 * length2);
            let nearest = previous
                .iter()
                .enumerate()
                .map(|(i, t)| (i, dist(t.joints[0], points[0])))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, d)| *d < 0.095 * frame.cols() as f32);
            let points = if let Some((i, _)) = nearest {
                let old = previous.swap_remove(i);
                std::array::from_fn(|j| {
                    let delta = dist(points[j], old.joints[j]) / frame.cols() as f32;
                    let tau = 0.112 - 0.1 * ((delta - 0.0015) / 0.0135).clamp(0., 1.);
                    old.joints[j]
                        + (points[j] - old.joints[j])
                            * (1. - (-((now - old.time) as f32) / tau).exp())
                })
            } else {
                points
            };
            self.tracks.push(JointTrack {
                joints: points,
                time: now,
            });
            self.skeletons.push((points, pointing));
            if pointing {
                tips.push(points[8]);
            }
        }
        self.tracks.extend(previous);
        Ok((seen, if tips.len() == 1 { tips.pop() } else { None }))
    }
}

/// A clipped fingertip has no detectable palm. Locate a slender, chromatic
/// contour entering the paper from one edge; reject ties between two candidates.
pub fn partial(frame: &Mat, quad: Quad) -> Result<Option<P>> {
    let (small, scale) = resize(frame, 640)?;
    let q = quad.map(|p| p * scale);
    let mut paper = Mat::zeros(small.rows(), small.cols(), core::CV_8UC1)?.to_mat()?;
    let poly =
        Vector::<Point>::from_iter(q.map(|p| Point::new(p.x.round() as i32, p.y.round() as i32)));
    imgproc::fill_convex_poly_def(&mut paper, &poly, Scalar::all(255.))?;
    let kernel = imgproc::get_structuring_element_def(imgproc::MORPH_RECT, Size::new(7, 7))?;
    let mut interior = Mat::default();
    imgproc::erode_def(&paper, &mut interior, &kernel)?;
    let mut ycc = Mat::default();
    imgproc::cvt_color_def(&small, &mut ycc, imgproc::COLOR_BGR2YCrCb)?;
    let mut skin = Mat::default();
    core::in_range(
        &ycc,
        &Scalar::new(22., 136., 70., 0.),
        &Scalar::new(255., 189., 126., 0.),
        &mut skin,
    )?;
    let mut mask = Mat::default();
    core::bitwise_and_def(&skin, &interior, &mut mask)?;
    let mut opened = Mat::default();
    imgproc::morphology_ex_def(&mask, &mut opened, imgproc::MORPH_OPEN, &Mat::default())?;
    let mut contours = Vector::<Vector<Point>>::new();
    imgproc::find_contours_def(
        &opened,
        &mut contours,
        imgproc::RETR_EXTERNAL,
        imgproc::CHAIN_APPROX_NONE,
    )?;
    let area = imgproc::contour_area_def(&poly)? as f32;
    let mut hits = Vec::new();
    for contour in contours {
        let size = imgproc::contour_area_def(&contour)? as f32;
        if size < 0.0008 * area || size > 0.21 * area {
            continue;
        }
        let points: Vec<_> = contour.iter().map(|p| pt(p.x as f32, p.y as f32)).collect();
        for i in 0..4 {
            let a = q[i];
            let b = q[(i + 1) % 4];
            let axis = (b - a) * (1. / dist(a, b).max(1.));
            let n = pt(-axis.y, axis.x);
            let depth = |p: P| dot(p - a, n);
            if points.iter().filter(|&&p| depth(p) < 8.).count() < 5 {
                continue;
            }
            let reach = points.iter().map(|&p| depth(p)).fold(0., f32::max);
            if reach < 13f32.max(0.055 * area.sqrt()) || reach > 0.72 * area.sqrt() {
                continue;
            }
            let mean = |list: &[P]| {
                list.iter().copied().fold(pt(0., 0.), |acc, p| acc + p) * (1. / list.len() as f32)
            };
            let cap = mean(
                &points
                    .iter()
                    .copied()
                    .filter(|&p| depth(p) >= reach - 1.7)
                    .collect::<Vec<_>>(),
            );
            if imgproc::point_polygon_test(&poly, cap, true)? < 8f64.max(0.04 * area.sqrt() as f64)
            {
                continue;
            }
            let shaft: Vec<_> = points
                .iter()
                .copied()
                .filter(|&p| depth(p) > 0.60 * reach && depth(p) < 0.73 * reach)
                .collect();
            if shaft.len() < 2 {
                continue;
            }
            let bounds = shaft
                .iter()
                .map(|&p| dot(p - cap, axis))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                });
            let width = bounds.1 - bounds.0;
            if width <= 4.
                || width >= 0.78 * reach
                || dot(mean(&shaft) - cap, axis).abs() > 0.44 * reach
            {
                continue;
            }
            let center = cap * 0.55 + mean(&shaft) * 0.45;
            let r = (0.14 * reach).round().clamp(4., 13.) as i32;
            let (mut total, mut valid) = (0, 0);
            for y in (center.y as i32 - r).max(0)..=(center.y as i32 + r).min(small.rows() - 1) {
                for x in (center.x as i32 - r).max(0)..=(center.x as i32 + r).min(small.cols() - 1)
                {
                    total += 1;
                    if *opened.at_2d::<u8>(y, x)? > 0 && ycc.at_2d::<core::Vec3b>(y, x)?[1] >= 141 {
                        valid += 1
                    }
                }
            }
            if valid as f32 > 0.22 * total as f32 {
                hits.push((reach / (1. + width / 50.), cap * (1. / scale)));
            }
        }
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(hits
        .first()
        .filter(|(score, _)| hits.get(1).is_none_or(|v| v.0 <= 0.9 * score))
        .map(|v| v.1))
}
