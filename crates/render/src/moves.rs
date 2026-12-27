//! Transitions for cuts on the beat: fast, blurred by their own movement. What they look like is in shaders/moves.wgsl.
use crate::effects::Numbers;
use crate::passes::{Canvas, Pipe};
use crate::renderer::Renderer;
use qedit_core::TransitionKind;
use std::f64::consts::PI;

/// Slow, very fast in the middle, slow: the way, and how fast it is there.
fn rush(p: f64) -> (f64, f64) {
    if p < 0.5 {
        (8.0 * p.powi(4), 32.0 * p.powi(3))
    } else {
        let q = 1.0 - p;
        (1.0 - 8.0 * q.powi(4), 32.0 * q.powi(3))
    }
}

/// Arrives early, goes too far and swings back.
fn spring(p: f64) -> f64 {
    let left = (1.0 - p).max(0.0);
    1.0 - left.powf(1.3) * (-3.2 * p).exp() * ((9.5 * p).cos() + 0.25 * (9.5 * p).sin())
}

/// How a shaking camera stands at a moment of the cut: turn, share of the size it is moved by, closer.
fn jolt(p: f64) -> [f64; 4] {
    // most at the cut, nothing at both ends
    let strong = (-((p - 0.5) / 0.2).powi(2)).exp() * (PI * p).sin();
    let sway = |a: f64, f: f64| (0.65 * (p * f + a).sin() + 0.35 * (p * f * 2.3 + a * 3.0).sin()) * strong;
    [0.09 * sway(0.4, 29.0), 0.13 * sway(1.7, 37.0), 0.10 * sway(4.0, 43.0), 0.16 * strong]
}

/// What sharpens the blur of a movement sampled at 16 places: a second, short one between two of these.
enum Fine {
    None,
    Line(f64, f64),
    Zoom(f64),
    Turn(f64),
}

impl Renderer {
    /// Draws the transitions of this file. `full` says which side fills the frame: it goes on mirrored beyond its edges.
    pub(crate) fn moved(
        &mut self,
        sides: &[Canvas; 2],
        full: [f32; 2],
        kind: TransitionKind,
        p: f64,
        to: &mut Canvas,
    ) {
        use TransitionKind as K;
        let (w, h) = (to.w as f64, to.h as f64);
        let (left, right, up, down) = ((-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0));
        let (e, speed) = rush(p);
        let mut n = Numbers::of(&sides[0]);
        // p[0] = progress, which, direction; p[2], p[3] = what the kind needs
        let mut set = |mode: f64, way: (f64, f64), a: [f64; 4], b: [f64; 4]| {
            n.p[0] = [p, mode, way.0, way.1].map(|v| v as f32);
            n.p[1] = [full[0], full[1], 0.0, 0.0];
            n.p[2] = a.map(|v| v as f32);
            n.p[3] = b.map(|v| v as f32);
        };
        let zero = [0.0; 4];
        let fine = match kind {
            K::WhipLeft | K::WhipRight | K::WhipUp | K::WhipDown => {
                let way = match kind {
                    K::WhipLeft => left,
                    K::WhipRight => right,
                    K::WhipUp => up,
                    _ => down,
                };
                // two sizes of the frame, so that the mirrored edges come out even
                let blur = speed * 0.085 * 2.0;
                set(0.0, way, [e * 2.0, blur, 0.0, 0.0], zero);
                Fine::Line(way.0 * blur * w / 16.0, way.1 * blur * h / 16.0)
            }
            K::ThroughIn | K::ThroughOut => {
                let way = if kind == K::ThroughIn { 1.0 } else { -1.0 };
                let blur = speed * 0.075 * 2.0;
                set(1.0, right, [way * 2.3 * e, -way * 1.7 * (1.0 - e), blur, 0.0], zero);
                Fine::Zoom(blur / 16.0)
            }
            K::Whirl => {
                let blur = speed * 0.07 * PI;
                set(2.0, right, [e * PI, blur, 1.0 + 0.35 * (PI * p).sin(), 0.0], zero);
                Fine::Turn(blur / 16.0)
            }
            K::ShakeCut => {
                set(3.0, right, jolt((p - 0.03).max(0.0)), jolt(p));
                Fine::None
            }
            K::Stretch => {
                let blur = speed * 0.08 * 2.0;
                set(4.0, left, [2.6 * e, 2.6 * (1.0 - e), blur, 0.0], zero);
                Fine::Line(blur / 16.0 * w * 0.35, 0.0)
            }
            K::Elastic => {
                let (at, before) = (spring(p), spring((p - 0.02).max(0.0)));
                set(5.0, left, [at, at - before, 0.0, 0.0], zero);
                Fine::Line((at - before) * w / 16.0, 0.0)
            }
            K::Flip => {
                set(6.0, right, [e * PI, speed * 0.05 * PI, 1.6 * w.max(h * 0.75), (PI * p).sin()], zero);
                Fine::None
            }
            K::Cube => {
                // half as sharp a start as the others: the corner should be seen
                let e = p * p * (3.0 - 2.0 * p);
                let turn = 6.0 * p * (1.0 - p) * 0.045 * PI / 2.0;
                // closer meanwhile, so that nothing is seen beside the cube
                let s = (PI * p).sin();
                set(7.0, left, [e * PI / 2.0, turn, 1.5 * w, s], [1.0 + 0.36 * s * (2.0 - s), 0.0, 0.0, 0.0]);
                Fine::None
            }
            K::Shutter => {
                set(8.0, right, zero, zero);
                Fine::None
            }
            K::Flash => {
                set(9.0, right, zero, zero);
                Fine::None
            }
            K::RgbSplit => {
                set(10.0, right, zero, zero);
                Fine::None
            }
            K::LumaFade => {
                set(11.0, right, zero, zero);
                Fine::None
            }
            K::Ink => {
                set(12.0, right, zero, zero);
                // where the drops fall, and how late
                let drops = [
                    [-0.28, 0.06, 0.0],
                    [0.24, 0.20, 0.05],
                    [0.05, -0.33, 0.10],
                    [0.36, -0.24, 0.16],
                    [-0.38, -0.30, 0.20],
                    [-0.16, 0.38, 0.24],
                ];
                for (p, d) in n.p[4..].iter_mut().zip(drops) {
                    *p = [d[0], d[1], d[2], 0.0];
                }
                Fine::None
            }
            K::FilmBurn => {
                set(13.0, right, zero, zero);
                Fine::None
            }
            _ => {
                log::error!("{kind:?} is drawn elsewhere");
                Fine::None
            }
        };
        let of = match kind {
            K::ShakeCut | K::Stretch | K::Elastic => Pipe::Pull,
            K::Flip => Pipe::Card,
            K::Cube => Pipe::Cube,
            K::Shutter | K::Flash | K::RgbSplit => Pipe::Cover,
            K::LumaFade => Pipe::Melt,
            K::Ink => Pipe::Ink,
            K::FilmBurn => Pipe::Burnt,
            _ => Pipe::Move,
        };
        let views = [sides[0].view(), sides[1].view()];
        let views = [&views[0], &views[1]];
        let least = 0.75;
        let (pipe, v) = match fine {
            Fine::Line(x, y) if x.hypot(y) > least => (Pipe::Line, [x / 16.0, y / 16.0, 16.0, 0.0]),
            Fine::Zoom(k) if k * w.max(h) > least => {
                (Pipe::Zoom, [w / 2.0, h / 2.0, (-k / 16.0).exp2(), 16.0])
            }
            Fine::Turn(a) if a * w.max(h) > least => (Pipe::Turn, [w / 2.0, h / 2.0, a / 16.0, 16.0]),
            _ => return self.work.pass(of, to, &views, &n),
        };
        let mut c = self.work.canvas(to.w, to.h);
        self.work.pass(of, &mut c, &views, &n);
        let c = self.step(pipe, c, &[], 0.0, &[v]);
        self.over(&c, 1.0, to);
        self.work.give(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movements_begin_and_end_at_rest() {
        assert_eq!((rush(0.0), rush(1.0)), ((0.0, 0.0), (1.0, 0.0)));
        assert!((rush(0.5).0 - 0.5).abs() < 1e-9);
        assert!(spring(0.0).abs() < 1e-9 && (spring(1.0) - 1.0).abs() < 1e-9);
        assert!((0..100).any(|i| spring(i as f64 / 100.0) > 1.03), "it should swing");
        assert!(jolt(0.0).iter().chain(&jolt(1.0)).all(|v| v.abs() < 1e-9));
    }
}
