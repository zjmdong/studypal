//! Finds the top of a flattened page. Flattening removes any tilt, which leaves
//! four possible quarter turns.
use super::{
    hands,
    vision::{dist, pt, Quad},
};
use anyhow::Result;
use opencv::{
    core::{self, Mat, Point2f, Rect, Size},
    imgproc,
    prelude::*,
};

const TILE: i32 = 224;

/// Reorders the corners so the flattened page comes out `turn` quarter turns clockwise.
pub fn turned(mut quad: Quad, turn: usize) -> Quad {
    quad.rotate_right(turn % 4);
    quad
}
/// Direction from the bottom of the page to its top, in camera coordinates.
pub fn up(quad: Quad) -> Point2f {
    let v = quad[0] + quad[1] - quad[2] - quad[3];
    v * (1. / dist(v, pt(0., 0.)).max(1e-3))
}
fn cosine(a: Point2f, b: Point2f) -> f32 {
    a.x * b.x + a.y * b.y
}
/// The best turn and its lead over the runner-up.
fn best(scores: [f32; 4]) -> (usize, f32) {
    let top = (0..4)
        .max_by(|&a, &b| scores[a].total_cmp(&scores[b]))
        .unwrap();
    let second = (0..4)
        .filter(|&i| i != top)
        .map(|i| scores[i])
        .fold(f32::NEG_INFINITY, f32::max);
    (top, scores[top] - second)
}

/// Keeps one decision per page. Text decides. With little text, the previous page's
/// direction decides, then the direction the hand reaches in from.
#[derive(Default)]
pub struct Decision {
    turn: Option<usize>,
    votes: [f32; 4],
    pub sure: bool,
    against: (usize, u8),
    next: f64,
    last_up: Option<Point2f>,
}
impl Decision {
    /// Starts over for a page whose corners can no longer be followed.
    pub fn restart(&mut self) {
        *self = Self {
            last_up: self.last_up,
            ..Default::default()
        };
    }
    pub fn due(&self, now: f64) -> bool {
        now >= self.next
    }
    pub fn turn(&self) -> usize {
        self.turn.unwrap_or(0)
    }
    pub fn observe(&mut self, text: [f32; 4], quad: Quad, hand: Option<Point2f>, now: f64) {
        let ups: [Point2f; 4] = std::array::from_fn(|t| up(turned(quad, t)));
        let (likely, lead) = best(text);
        if let Some(current) = self.turn.filter(|_| self.sure) {
            // A settled page only turns after three clear readings in a row agree, within about a second.
            self.against = if likely == current || lead < 2.5 {
                (current, 0)
            } else if self.against.0 == likely {
                (likely, self.against.1 + 1)
            } else {
                (likely, 1)
            };
            if self.against.1 >= 3 {
                self.turn = Some(likely);
                self.against = (likely, 0);
            }
        } else {
            let (reference, weight) = match (self.last_up, hand) {
                (Some(v), _) => (v, 1.),
                (None, Some(v)) => (v, 0.6),
                _ => (pt(0., -1.), 0.2),
            };
            let first = self.turn.is_none();
            let scores = std::array::from_fn(|t| {
                self.votes[t] = if first {
                    text[t]
                } else {
                    0.6 * self.votes[t] + 0.4 * text[t]
                };
                self.votes[t] + weight * cosine(ups[t], reference)
            });
            let (top, _) = best(scores);
            if self.turn.is_none_or(|t| scores[top] - scores[t] > 1.5) {
                self.turn = Some(top);
            }
            self.sure = lead > 3. && self.turn == Some(likely);
        }
        if self.sure {
            self.last_up = Some(ups[self.turn()]);
        }
        self.next = now
            + if self.sure && self.against.1 == 0 {
                0.8
            } else {
                0.2
            };
    }
}

pub struct Reader(ort::session::Session);
impl Reader {
    pub fn new() -> Result<Self> {
        Ok(Self(hands::load("pp_lcnet_x1_0_doc_ori.onnx")?))
    }
    /// Evidence for each turn. Three square tiles keep small text legible to the
    /// classifier. Reading every tile in all four rotations cancels its bias, so
    /// blank paper scores close to zero.
    pub fn read(&mut self, frame: &Mat, quad: Quad) -> Result<[f32; 4]> {
        let w = dist(quad[0], quad[1]).max(dist(quad[2], quad[3]));
        let h = dist(quad[1], quad[2]).max(dist(quad[3], quad[0]));
        let scale = (900. / w.max(h)).min(1.);
        let w = (w * scale).round().max(8.);
        let h = (h * scale).round().max(8.);
        let matrix = imgproc::get_perspective_transform_slice_def(
            quad,
            [pt(0., 0.), pt(w, 0.), pt(w, h), pt(0., h)],
        )?;
        let (w, h) = (w as i32, h as i32);
        let mut page = Mat::default();
        imgproc::warp_perspective_def(frame, &mut page, &matrix, Size::new(w, h))?;
        let side = w.min(h);
        let spare = w.max(h) - side;
        let mut input = Vec::with_capacity(12 * 3 * (TILE * TILE) as usize);
        for offset in [0, spare / 2, spare] {
            let (x, y) = if w > h { (offset, 0) } else { (0, offset) };
            let mut tile = Mat::default();
            imgproc::resize(
                &page.roi(Rect::new(x, y, side, side))?,
                &mut tile,
                Size::new(TILE, TILE),
                0.,
                0.,
                imgproc::INTER_AREA,
            )?;
            for _ in 0..4 {
                let bytes = tile.data_bytes()?;
                for (channel, mean, deviation) in
                    [(2, 0.485, 0.229), (1, 0.456, 0.224), (0, 0.406, 0.225)]
                {
                    input.extend(
                        bytes
                            .iter()
                            .skip(channel)
                            .step_by(3)
                            .map(|&v| (v as f32 / 255. - mean) / deviation),
                    );
                }
                let mut next = Mat::default();
                core::rotate(&tile, &mut next, core::ROTATE_90_CLOCKWISE)?;
                tile = next;
            }
        }
        let size = TILE as usize;
        let tensor =
            ort::value::TensorRef::from_array_view(([12, 3, size, size], input.as_slice()))?;
        let outputs = self.0.run(ort::inputs![tensor])?;
        Ok(combine(outputs[0].try_extract_tensor::<f32>()?.1))
    }
}
/// Class `q` means the image is upright text turned `q` quarters clockwise.
fn combine(probabilities: &[f32]) -> [f32; 4] {
    let mut evidence = [0.; 4];
    for tile in probabilities.chunks(16) {
        let logs: [f32; 4] = std::array::from_fn(|q| {
            (0..4)
                .map(|k| tile[4 * k + (q + k) % 4].max(1e-6).ln() / 4.)
                .sum()
        });
        let mean = logs.iter().sum::<f32>() / 4.;
        for (q, v) in logs.into_iter().enumerate() {
            evidence[(4 - q) % 4] += v - mean;
        }
    }
    evidence
}

#[cfg(test)]
mod tests {
    use super::*;
    const SHEET: Quad = [
        Point2f { x: 0., y: 0. },
        Point2f { x: 100., y: 0. },
        Point2f { x: 100., y: 140. },
        Point2f { x: 0., y: 140. },
    ];
    fn text(turn: usize, strength: f32) -> [f32; 4] {
        std::array::from_fn(|t| if t == turn { strength } else { 0. })
    }
    #[test]
    fn text_wins_and_one_bad_reading_is_ignored() {
        let mut d = Decision::default();
        d.observe(text(2, 9.), SHEET, None, 0.);
        assert!(d.sure && d.turn() == 2 && !d.due(0.7));
        d.observe(text(1, 9.), SHEET, None, 2.);
        d.observe(text(2, 9.), SHEET, None, 2.4);
        d.observe(text(1, 9.), SHEET, None, 4.4);
        d.observe(text(1, 9.), SHEET, None, 4.8);
        assert_eq!(d.turn(), 2);
        d.observe(text(1, 9.), SHEET, None, 5.2);
        assert_eq!(d.turn(), 1);
    }
    #[test]
    fn blank_page_follows_the_last_page_then_the_hand() {
        let mut d = Decision::default();
        d.observe([0.; 4], SHEET, Some(pt(1., 0.)), 0.);
        assert!(dist(up(turned(SHEET, d.turn())), pt(1., 0.)) < 0.01);
        assert!(!d.sure);
        d.restart();
        d.observe(text(2, 9.), SHEET, None, 1.);
        d.restart();
        d.observe([0.; 4], SHEET, Some(pt(1., 0.)), 3.);
        assert_eq!(d.turn(), 2);
    }
    #[test]
    fn rotated_readings_agree() {
        // A page turned one quarter clockwise needs three more to be upright.
        let tile: Vec<f32> = (0..4)
            .flat_map(|k| (0..4).map(move |c| if c == (1 + k) % 4 { 0.91 } else { 0.03 }))
            .collect();
        assert_eq!(best(combine(&tile.repeat(3))).0, 3);
    }
}
