use opencv::core::Point;

#[derive(Default)]
pub(super) struct Dwell {
    anchor: Option<Point>,
    since: f64,
    last: f64,
    paused: bool,
    fired: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesture_requires_fifteen_tenths_at_the_same_point() {
        let mut dwell = Dwell::default();
        for i in 0..30 {
            let point = Point::new(200 + i % 4, 150 - i % 3);
            assert!(!dwell.update(Some(point), i as f64 / 20., 1.5));
        }
        let p = Some(Point::new(200, 150));
        assert!(dwell.update(p, 1.5, 1.5));
        assert!(!dwell.update(p, 1.6, 1.5));
        let moved = Some(Point::new(260, 150));
        for i in 0..30 {
            assert!(!dwell.update(moved, 2. + i as f64 / 20., 1.5));
        }
        assert!(dwell.update(moved, 3.5, 1.5));
        dwell.update(None, 3.8, 1.5);
        assert_eq!(dwell.elapsed(3.8), None);
        assert!(!dwell.update(moved, 4., 1.5));
    }
}

impl Dwell {
    pub fn elapsed(&self, now: f64) -> Option<f64> {
        self.anchor
            .map(|_| (if self.paused { self.last } else { now } - self.since).max(0.))
    }

    pub fn update(&mut self, point: Option<Point>, now: f64, duration: f64) -> bool {
        let gap = now - self.last;
        let Some(p) = point else {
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
            self.since = now;
            self.fired = false;
        } else if self.paused {
            self.since += gap;
        }
        self.last = now;
        self.paused = false;
        if !self.fired && now - self.since >= duration {
            self.fired = true;
            return true;
        }
        false
    }
}
