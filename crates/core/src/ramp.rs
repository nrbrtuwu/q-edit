//! Speed that changes within a clip (time remapping). Points on the source say how fast it goes there; between two of them
//! the speed changes evenly, as in a car that accelerates. That makes both directions, from the timeline to the source and
//! back, plain formulas: exact, and quick enough to be asked for every sample.
use crate::Time;
use serde::{Deserialize, Serialize};

/// The way from one speed to the next; belongs to the first of the two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Glide {
    /// Slowly at first and at the end.
    #[default]
    Smooth,
    Linear,
    /// Stays, and jumps at the next point.
    Hold,
}

impl Glide {
    pub const ALL: [(Glide, &str); 3] =
        [(Glide::Smooth, "Smooth"), (Glide::Linear, "Even"), (Glide::Hold, "Jump")];
}

/// `at` is a time in the clip's source, as with keyframes: the point stays with the content when the clip is moved,
/// trimmed or split.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeedPoint {
    pub at: Time,
    /// 1.0 = normal; Clip::speed comes on top.
    pub speed: f64,
    #[serde(default)]
    pub to: Glide,
}

impl SpeedPoint {
    pub fn new(at: Time, speed: f64) -> SpeedPoint {
        SpeedPoint { at, speed, to: Glide::Smooth }
    }
}

/// Straight pieces that a smooth change is made of.
const PARTS: usize = 8;

/// From here on the speed is `v` and grows by `a` with every tick of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// Where it begins: tick of the source, tick of the timeline.
    pub s: f64,
    pub t: f64,
    pub v: f64,
    pub a: f64,
}

/// The way between the times of a source and those of the timeline. Timeline times count from the first point; before it
/// and after the last one the speed stays.
#[derive(Clone, Debug, PartialEq)]
pub struct Warp {
    pieces: Vec<Piece>,
}

impl Warp {
    /// `speed` is the factor for all of it. The points have to be sorted.
    pub fn new(points: &[SpeedPoint], speed: f64) -> Warp {
        let first = points.first().map_or((0.0, speed), |p| (p.at.0 as f64, p.speed * speed));
        let mut pieces = Vec::with_capacity(points.len() * PARTS + 1);
        pieces.push(Piece { s: first.0, t: 0.0, v: first.1, a: 0.0 });
        let mut t = 0.0;
        for w in points.windows(2) {
            let (s, way) = (w[0].at.0 as f64, (w[1].at - w[0].at).0 as f64);
            let (v0, v1) = (w[0].speed * speed, w[1].speed * speed);
            if way <= 0.0 {
                continue;
            }
            if w[0].to == Glide::Hold || v0 == v1 {
                pieces.push(Piece { s, t, v: v0, a: 0.0 });
                t += way / v0;
                continue;
            }
            let dur = 2.0 * way / (v0 + v1);
            let n = if w[0].to == Glide::Smooth { PARTS } else { 1 };
            let speed = |i: usize| {
                let x = i as f64 / n as f64;
                v0 + (v1 - v0) * if n == 1 { x } else { x * x * (3.0 - 2.0 * x) }
            };
            let (step, mut at) = (dur / n as f64, s);
            for i in 0..n {
                let (a, b) = (speed(i), speed(i + 1));
                pieces.push(Piece { s: at, t: t + step * i as f64, v: a, a: (b - a) / step });
                at += (a + b) / 2.0 * step;
            }
            t += dur;
        }
        if let Some(l) = points.last().filter(|_| points.len() > 1) {
            pieces.push(Piece { s: l.at.0 as f64, t, v: l.speed * speed, a: 0.0 });
        }
        Warp { pieces }
    }

    /// In order. The first one also stands for everything before it, the last one for everything after it.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }
    fn piece(&self, before: impl Fn(&Piece) -> bool) -> Piece {
        self.pieces[self.pieces.partition_point(before).saturating_sub(1)]
    }
    /// The tick of the timeline at which tick `s` of the source is reached.
    pub fn timeline(&self, s: f64) -> f64 {
        let p = self.piece(|p| p.s <= s);
        let way = s - p.s;
        p.t + 2.0 * way / (p.v + (p.v * p.v + 2.0 * p.a * way).max(0.0).sqrt())
    }
    /// The tick of the source shown at tick `t` of the timeline.
    pub fn source(&self, t: f64) -> f64 {
        let p = self.piece(|p| p.t <= t);
        let x = t - p.t;
        p.s + (p.v + p.a * x / 2.0) * x
    }
    /// How fast it goes at tick `s` of the source.
    pub fn speed(&self, s: f64) -> f64 {
        let p = self.piece(|p| p.s <= s);
        (p.v * p.v + 2.0 * p.a * (s - p.s)).max(0.0).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(all: &[(f64, f64, Glide)]) -> Vec<SpeedPoint> {
        all.iter().map(|&(at, speed, to)| SpeedPoint { at: Time::from_secs(at), speed, to }).collect()
    }
    const S: f64 = crate::TICKS as f64;

    #[test]
    fn there_and_back() {
        use Glide::*;
        for ramp in [
            points(&[]),
            points(&[(2.0, 0.5, Smooth)]),
            points(&[(1.0, 1.0, Linear), (3.0, 4.0, Linear), (4.0, 0.1, Linear)]),
            points(&[
                (1.0, 1.0, Smooth),
                (3.0, 0.1, Smooth),
                (4.0, 8.0, Hold),
                (6.0, 1.0, Smooth),
                (9.0, 1.0, Smooth),
            ]),
        ] {
            let w = Warp::new(&ramp, 1.5);
            let mut last = f64::MIN;
            for i in -20..150 {
                let s = i as f64 / 10.0 * S + 12345.0;
                let t = w.timeline(s);
                assert!(t > last, "{ramp:?} at {i}");
                last = t;
                assert!((w.source(t) - s).abs() < 0.1, "{ramp:?} at {i}: {} {s}", w.source(t));
                // the speed is what the way is made of
                let (d, v) = (S / 1e4, w.speed(s));
                let real = (w.source(t + d) - w.source(t - d)) / (2.0 * d);
                let jump = ramp.iter().any(|p| p.to == Hold);
                assert!((real - v).abs() < 0.02 * v.max(1.0) || jump, "{ramp:?} at {i}: {real} {v}");
            }
        }
    }

    #[test]
    fn a_change_takes_as_long_as_its_mean_speed_says() {
        for to in [Glide::Linear, Glide::Smooth] {
            let w = Warp::new(&points(&[(1.0, 1.0, to), (4.0, 0.5, to)]), 1.0);
            let took = (w.timeline(4.0 * S) - w.timeline(S)) / S;
            assert!((took - 4.0).abs() < 1e-9, "{took}");
            // half way in time it is half way between the speeds
            assert!((w.speed(w.source(2.0 * S)) - 0.75).abs() < 1e-9);
        }
        let w = Warp::new(&points(&[(1.0, 2.0, Glide::Hold), (3.0, 0.5, Glide::Hold)]), 1.0);
        assert_eq!((w.timeline(3.0 * S) / S, w.speed(2.9 * S), w.speed(3.0 * S)), (1.0, 2.0, 0.5));
        assert_eq!((w.source(-S) / S, w.source(2.0 * S) / S), (-1.0, 3.5));
    }
}
