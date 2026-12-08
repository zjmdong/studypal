//! Corrects cameras whose automatic exposure washes out the page. They meter the
//! whole picture, so a dark desk makes white paper too bright.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Manual exposure, as a power of two in seconds.
    Manual(i32),
    Auto,
}
/// Brightness of the paper (0–255) and the share of it that is pure white.
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub time: f64,
    pub white: f32,
    pub clipped: f32,
}
const START: i32 = -6;
const SHORTEST: i32 = -11;
/// 1/16 s. Anything longer halves the frame rate again.
const LONGEST: i32 = -4;

#[derive(Default)]
pub struct Exposure {
    manual: Option<i32>,
    /// Readings before this time may still show the previous setting.
    settle: f64,
    off: u8,
    before: Option<(f32, f32)>,
    unchanged: u8,
    direction: i32,
    paused: f64,
}
impl Exposure {
    pub fn manual(&self) -> bool {
        self.manual.is_some()
    }
    pub fn update(&mut self, m: Meter) -> Option<Change> {
        if m.time < self.settle || m.time < self.paused {
            return None;
        }
        self.settle = m.time + 0.3;
        let wanted = if m.clipped > 0.04 || m.white > 248. {
            -1
        } else if m.white < if self.manual() { 150. } else { 90. } {
            1
        } else {
            0
        };
        // One stop at a time can step over the target. The darker side keeps the ink.
        if wanted == 0 || (wanted == 1 && self.direction == -1 && m.white > 110.) {
            self.off = 0;
            self.before = None;
            return None;
        }
        self.off += 1;
        if self.off < if self.before.is_some() { 1 } else { 3 } {
            return None;
        }
        if let Some((white, clipped)) = self.before {
            let same = (white - m.white).abs() < 3. && (clipped - m.clipped).abs() < 0.01;
            self.unchanged = if same { self.unchanged + 1 } else { 0 };
        }
        let next = self.manual.map_or(START, |e| e + wanted);
        if self.unchanged >= 4 || !(SHORTEST..=LONGEST).contains(&next) {
            // The camera ignores the setting, or the room is beyond its range.
            let pause = if self.unchanged >= 4 {
                f64::INFINITY
            } else {
                30.
            };
            *self = Self {
                paused: m.time + pause,
                ..Default::default()
            };
            return Some(Change::Auto);
        }
        self.direction = wanted;
        self.manual = Some(next);
        self.before = Some((m.white, m.clipped));
        self.settle = m.time + 0.7;
        Some(Change::Manual(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A camera pointed at paper that looks right at 2^ideal seconds.
    fn run(auto: f32, ideal: f32, obeys: bool) -> (Exposure, Vec<Change>, f32) {
        let (mut e, mut changes, mut stops) = (Exposure::default(), vec![], auto);
        let mut white = 0.;
        for i in 0..400 {
            let raw = 205. * 2f32.powf(stops / 2.2);
            white = raw.min(255.);
            let clipped = ((raw - 245.) / 60.).clamp(0., 1.);
            let time = 0.2 * i as f64;
            if let Some(c) = e.update(Meter {
                time,
                white,
                clipped,
            }) {
                changes.push(c);
                stops = match c {
                    Change::Manual(v) if obeys => v as f32 - ideal,
                    _ => auto,
                };
            }
        }
        (e, changes, white)
    }
    #[test]
    fn washed_out_page_settles_and_stays() {
        for ideal in [-8.6, -8., -7.4, -6.2, -5.] {
            let (e, changes, white) = run(1.5, ideal, true);
            assert!(e.manual() && changes.len() <= 5, "{ideal}: {changes:?}");
            assert!((110. ..249.).contains(&white), "{ideal}: {white}");
        }
    }
    #[test]
    fn good_automatic_exposure_is_left_alone() {
        assert!(run(0., -6., true).1.is_empty());
    }
    #[test]
    fn unsupported_camera_returns_to_automatic() {
        let (e, changes, _) = run(1.5, -6., false);
        assert!(!e.manual() && changes.last() == Some(&Change::Auto));
        assert!(changes.len() < 8, "{changes:?}");
    }
}
