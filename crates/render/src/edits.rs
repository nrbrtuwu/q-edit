//! The effects that edits to music are made with: which passes each is made of. What they look like is in
//! shaders/edits.wgsl.
use crate::effects::{Numbers, Shape};
use crate::passes::{Canvas, Pipe};
use crate::renderer::{Area, Renderer, rgba};
use crate::scene::Fx;
use qedit_core::EffectKind;

/// As `effects::reach`, for the effects in here.
pub(crate) fn reach(f: &Fx, unit: f64, size: (f64, f64)) -> (f64, bool) {
    let px = |i: usize| f.v[i].abs() * unit;
    let long = size.0.max(size.1);
    match f.kind {
        EffectKind::SpinBlur | EffectKind::Swirl | EffectKind::Kaleidoscope => (0.0, true),
        EffectKind::DeepGlow => (px(1) * 1.8, false),
        EffectKind::LightStreaks => (px(1), false),
        EffectKind::NeonEdges => (px(1) * 24.0, false),
        EffectKind::ImpactFrame => (60.0 * unit, false),
        EffectKind::Vhs => (long * 0.06, true),
        EffectKind::Wave => (px(0), true),
        EffectKind::Warp => (px(0) * 0.6, true),
        EffectKind::StickerOutline => (px(0) + px(3) + 2.0, false),
        _ => (0.0, false),
    }
}

/// Mirrored copies change nothing as long as the picture alone fills what is seen.
fn plain(f: &Fx) -> bool {
    f.v[0] == 100.0 && f.v[1] == 0.0 && f.v[2] == 0.0
}

/// Which of the effects has to fill the frame with copies of the picture, if any.
pub(crate) fn tile(effects: &[Fx], shown: Area, seen: Area) -> Option<usize> {
    let i = effects.iter().position(|f| f.kind == EffectKind::MotionTile)?;
    let fills = shown.l <= seen.l && shown.t <= seen.t && shown.r >= seen.r && shown.b >= seen.b;
    (!fills || !plain(&effects[i])).then_some(i)
}

/// Where a shaking picture is at a moment: cos and sin of its turn, divided by its zoom, and its offset.
fn pose(f: &Fx, time: f64, side: f64) -> [f64; 4] {
    let part = |i: usize| f.v[i] / 100.0;
    let amount = part(0);
    // a hand: slow swaying with some faster trembling on it
    let t = time * (0.3 + 2.2 * part(1));
    let jerky = part(6);
    let sway = |a: f64, b: f64| {
        let smooth = 0.55 * (t * 2.1 + a).sin() + 0.3 * (t * 5.3 + b).sin() + 0.15 * (t * 12.7 + a * b).sin();
        if jerky == 0.0 {
            return smooth;
        }
        // from one random place to the next, quicker the jerkier
        let one = |i: f64| ((i * 91.7 + a * 37.3 + b * 11.9).sin() * 24634.634).rem_euclid(1.0) * 2.0 - 1.0;
        let (n, x) = ((t * 5.0).floor(), (t * 5.0).fract());
        let x = (x / (1.0 - 0.8 * jerky)).min(1.0);
        let hit = one(n) + (one(n + 1.0) - one(n)) * x * x * (3.0 - 2.0 * x);
        smooth + (hit - smooth) * jerky
    };
    let most = amount * 0.05 * side;
    let (x, y) = (sway(0.3, 1.9) * most * part(2), sway(4.1, 0.7) * most * part(3));
    let turn = (sway(2.2, 5.0) * amount * 1.2 * part(4)).to_radians();
    let mut zoom = 1.0 + sway(3.3, 2.6) * 0.12 * amount * part(5);
    if f.v[8] < 0.5 {
        // closer, so that the edges stay outside
        let near = 1.0 + 0.12 * amount * part(5);
        zoom *= near + 0.1 * amount * part(2).max(part(3)) + 2.0 * turn.abs();
    }
    let (s, k) = turn.sin_cos();
    [k / zoom, s / zoom, x, y]
}

impl Renderer {
    pub(crate) fn shake(&mut self, c: Canvas, f: &Fx, time: f64) -> Canvas {
        let side = c.pic.0.min(c.pic.1);
        let now = pose(f, time, side);
        let blur = f.v[7] / 100.0;
        if blur == 0.0 {
            return self.step(Pipe::Shake, c, &[], time, &[now]);
        }
        // a shutter that is open for a thirtieth of a second at 100 %
        let before = pose(f, time - blur / 30.0, side);
        self.step(Pipe::ShakeBlur, c, &[], time, &[before, now])
    }

    /// Copies of the picture next to each other, over the part `want` of the layer. It may be larger than the picture.
    pub(crate) fn tiled(&mut self, c: Canvas, f: &Fx, shape: &Shape, want: Area, k: f64) -> Canvas {
        // texel on texel, so that the picture itself stays as sharp as it is
        let first = |at: f64, want: f64| at + (want * k - at).floor();
        let (x, y) = (first(c.at.0, want.l), first(c.at.1, want.t));
        let long = |from: f64, to: f64| (to * k - from).ceil().clamp(1.0, self.work.max() as f64) as u32;
        let (w, h) = (long(x, want.r), long(y, want.b));
        let mut out = self.work.canvas(w, h);
        // what comes after it finds no edge to mirror
        (out.at, out.pic, out.unit, out.open) = ((x, y), c.pic, c.unit, true);
        self.tile_into(c, out, f, shape, k)
    }

    fn tile_into(&mut self, c: Canvas, mut out: Canvas, f: &Fx, shape: &Shape, k: f64) -> Canvas {
        let e = shape.edge;
        let mut n = Numbers::of(&out);
        n.size = [c.w as f32, c.h as f32];
        n.p[0] = [e.l * k, e.t * k, e.r * k, e.b * k].map(|v| v as f32);
        let (w, h) = ((e.r - e.l) * k, (e.b - e.t) * k);
        let shift = [f.v[1] / 100.0 * w, -f.v[2] / 100.0 * h];
        n.p[1] = [100.0 / f.v[0].max(1.0), shift[0], shift[1], f.v[3]].map(|v| v as f32);
        n.p[2] = [c.at.0 as f32, c.at.1 as f32, 0.0, 0.0];
        self.work.pass(Pipe::Tile, &mut out, &[&c.view()], &n);
        self.work.give(c);
        out
    }

    /// Smaller and smaller copies, added up again on the way back: every step of distance gets as much light as the one
    /// before, so it falls off with the square of the distance, as light does. The result has half the size.
    fn spread(&mut self, bright: Canvas, radius: f64) -> Canvas {
        let bright_unit = bright.unit;
        let steps = (radius / 2.0).max(2.0).log2().clamp(1.0, 9.0);
        let mut levels: Vec<Canvas> = vec![];
        for _ in 0..steps.ceil() as usize {
            let of = levels.last().unwrap_or(&bright);
            let (view, n) = (of.view(), Numbers::of(of));
            let mut half = self.work.canvas(of.w.div_ceil(2), of.h.div_ceil(2));
            self.work.pass(Pipe::Half, &mut half, &[&view], &n);
            levels.push(half);
        }
        self.work.give(bright);
        // a radius between two steps: the last one counts in part
        let mut part = 1.0 - (steps.ceil() - steps);
        // in a smaller preview the first step stands for those too fine for it, in a larger picture finer ones are
        // left out: the light is the same at any size
        let fine = bright_unit.log2();
        let weight =
            |i: usize| if i == 1 { (1.0 - fine).max(0.0) } else { (i as f64 - fine).clamp(0.0, 1.0) };
        part *= weight(levels.len());
        let mut sum = levels.pop().unwrap();
        while let Some(level) = levels.pop() {
            let mut n = Numbers::of(&sum);
            n.p[0] = [part, level.w as f64, level.h as f64, weight(levels.len() + 1)].map(|v| v as f32);
            let mut next = self.work.canvas(level.w, level.h);
            self.work.pass(Pipe::Gather, &mut next, &[&sum.view(), &level.view()], &n);
            self.work.give(level);
            self.work.give(std::mem::replace(&mut sum, next));
            part = 1.0;
        }
        sum
    }

    /// What is brighter than `least` of a picture, squared: light adds up like that.
    fn shining(&mut self, c: &Canvas, least: f64, tint: [f64; 4]) -> Canvas {
        let mut n = Numbers::of(c);
        n.p[0][0] = least as f32;
        n.p[1] = tint.map(|v| v as f32);
        let mut bright = self.same(c);
        self.work.pass(Pipe::Shining, &mut bright, &[&c.view()], &n);
        bright
    }

    /// Long lines of light through everything bright: their direction, and their length in pixels of the sequence.
    /// Also says how much smaller the result is.
    fn streaks(&mut self, bright: Canvas, (x, y): (f64, f64), length: f64) -> (Canvas, f64) {
        // a quarter of the size is enough: they are soft
        let halvings = (2.0 + bright.unit.log2()).round().clamp(0.0, 5.0) as i32;
        let scale = 2f64.powi(halvings);
        let long = length * bright.unit;
        let mut small = bright;
        for _ in 0..halvings {
            let mut half = self.work.canvas(small.w.div_ceil(2), small.h.div_ceil(2));
            self.work.pass(Pipe::Half, &mut half, &[&small.view()], &Numbers::of(&small));
            self.work.give(std::mem::replace(&mut small, half));
        }
        let long = (long / scale).max(2.0);
        // what is left after one texel, so that a fiftieth is at the end
        let left = 0.02f64.powf(1.0 / long);
        let passes = (long.log(4.0).ceil() as i32).clamp(1, 6);
        let [a, b] = [1.0, -1.0].map(|way| {
            let mut c: Option<Canvas> = None;
            for i in 0..passes {
                let of = c.as_ref().unwrap_or(&small);
                let step = 4f64.powi(i);
                let mut n = Numbers::of(of);
                n.p[0] = [x * way * step, y * way * step, left.powf(step), 0.0].map(|v| v as f32);
                let (view, w, h) = (of.view(), of.w, of.h);
                let mut next = self.work.canvas(w, h);
                self.work.pass(Pipe::Streak, &mut next, &[&view], &n);
                if let Some(old) = c.replace(next) {
                    self.work.give(old);
                }
            }
            c.unwrap()
        });
        self.work.give(small);
        // both sides together; long ones spread more light, but each place gets less of it
        let mut n = Numbers::of(&a);
        n.p[0] = [((1.0 - left) * (0.065 * length).powf(0.45)) as f32, 0.0, 0.0, 0.0];
        n.p[1] = [1.0; 4];
        let mut both = self.work.canvas(a.w, a.h);
        self.work.pass(Pipe::Streak, &mut both, &[&a.view(), &b.view()], &n);
        self.work.give(a);
        self.work.give(b);
        (both, scale)
    }

    /// Adds light to a picture; `scale` = how much smaller the light is.
    fn shine_on(&mut self, c: Canvas, light: Canvas, scale: f64, amount: f64, color: [f64; 4]) -> Canvas {
        let size = [light.w as f64, light.h as f64];
        let p = [[amount, 1.0 / scale, size[0], size[1]], color];
        let out = self.step(Pipe::Shine, c, &[&light], 0.0, &p);
        self.work.give(light);
        out
    }

    /// The nearest part of the picture for every texel up to `far` around it, as the way there.
    fn nearest(&mut self, c: &Canvas, far: f64) -> Canvas {
        let mut seeds = self.same(c);
        self.work.pass(Pipe::Seed, &mut seeds, &[&c.view()], &Numbers::of(c));
        let first = (far.max(1.0).log2().ceil() as i32 - 1).max(0);
        for step in (0..=first).rev().map(|i| 2f64.powi(i)).chain([1.0]) {
            seeds = self.step(Pipe::Flood, seeds, &[], 0.0, &[[step, 0.0, 0.0, 0.0]]);
        }
        seeds
    }

    /// One effect, see `Renderer::effect`.
    pub(crate) fn edit(&mut self, c: Canvas, f: &Fx, shape: &Shape, time: f64, k: f64) -> Canvas {
        let (v, u) = (f.v, c.unit);
        let part = v.map(|x| x / 100.0);
        let color = rgba(f.color).map(f64::from);
        let white = [1.0; 4];
        // what is seen of a picture that is larger than the frame, like a wide one in an upright video
        let wide = c.pic.0.min(self.frame.0 * u);
        let high = c.pic.1.min(self.frame.1 * u);
        // a point given in % of the picture from its middle, y up
        let point = |i: usize| (part[i] * c.pic.0 - c.at.0, -part[i + 1] * c.pic.1 - c.at.1);
        match f.kind {
            EffectKind::SpinBlur => {
                let (x, y) = point(1);
                let all = v[0].to_radians();
                let mut c = c;
                for step in [all / 256.0, all / 16.0] {
                    c = self.step(Pipe::Turn, c, &[], time, &[[x, y, step, 16.0]]);
                }
                c
            }
            EffectKind::DeepGlow => {
                let tint = [color[0], color[1], color[2], part[3]];
                let bright = self.shining(&c, part[2], tint);
                let light = self.spread(bright, v[1] * u);
                self.shine_on(c, light, 2.0, 0.55 * part[0], white)
            }
            EffectKind::LightStreaks => {
                let bright = self.shining(&c, part[2], [1.0, 1.0, 1.0, 0.0]);
                let (s, x) = v[3].to_radians().sin_cos();
                let (light, scale) = self.streaks(bright, (x, s), v[1]);
                self.shine_on(c, light, scale, 1.6 * part[0], color)
            }
            EffectKind::NeonEdges => {
                let wide = (v[1] * u).max(0.8);
                let soft = self.blurred(&c, wide * 0.45);
                let mut lines = self.same(&c);
                let mut n = Numbers::of(&c);
                n.p[0] = [wide as f32 * 0.6, part[2] as f32, 0.0, 0.0];
                self.work.pass(Pipe::Neon, &mut lines, &[&soft.view()], &n);
                self.work.give(soft);
                let near = self.blurred(&lines, wide * 1.6);
                let far = self.blurred(&lines, wide * 8.0);
                // the lines go into the red of one of the lights: a pass reads three pictures
                let p = [[part[0], part[3], 0.0, 0.0], color];
                let mut lit = self.same(&c);
                let mut m = Numbers::of(&c);
                m.p[0] = [1.0, 0.0, 1.0, 0.0];
                self.work.pass(Pipe::NeonMix, &mut lit, &[&lines.view(), &near.view(), &far.view()], &m);
                let out = self.step(Pipe::NeonMix, c, &[&lit], time, &p);
                for c in [lines, near, far, lit] {
                    self.work.give(c);
                }
                out
            }
            EffectKind::Flash => self.step(Pipe::Light, c, &[], time, &[[part[0], 1.0, 0.0, 0.0], color]),
            EffectKind::Flicker => {
                self.step(Pipe::Light, c, &[], time, &[[0.0, (2.2 * part[0]).exp2(), 0.0, 0.0], color])
            }
            EffectKind::FilmBurn => {
                self.step(Pipe::Burn, c, &[], time, &[[part[0], part[1], wide, high], color])
            }
            EffectKind::Vhs => self.step(
                Pipe::Vhs,
                c,
                &[],
                time,
                &[[part[0], part[1], part[2], part[3]], [part[4], wide.min(high), 0.0, 0.0]],
            ),
            EffectKind::FilmDust => self.step(Pipe::Dust, c, &[], time, &[[part[0], part[1], part[2], wide]]),
            EffectKind::SpeedLines => {
                let (x, y) = point(4);
                let p = [[x, y, part[0], part[1]], [part[2], part[3], wide.hypot(high) / 2.0, 0.0], color];
                self.step(Pipe::Rush, c, &[], time, &p)
            }
            EffectKind::ImpactFrame => {
                let even = self.blurred(&c, 20.0 * u);
                let p = [[part[0], part[2], 0.02 + 0.35 * part[3], v[4]]];
                let out = self.step(Pipe::Impact, c, &[&even], time, &p);
                self.work.give(even);
                out
            }
            EffectKind::MotionTile if plain(f) => c,
            EffectKind::MotionTile => {
                let out = self.same(&c);
                self.tile_into(c, out, f, shape, k)
            }
            EffectKind::Wave => {
                let (s, x) = v[3].to_radians().sin_cos();
                let run = time * part[2] * 8.0;
                let p = [[0.0, v[0] * u, std::f64::consts::TAU / (v[1] * u), run], [x, s, 0.0, 0.0]];
                self.step(Pipe::Bend, c, &[], time, &p)
            }
            EffectKind::Swirl => {
                let (x, y) = point(2);
                let far = part[1] * 0.5 * c.pic.0.min(c.pic.1) * 1.2;
                let p = [[1.0, v[0].to_radians(), far, 0.0], [x, y, 0.0, 0.0]];
                self.step(Pipe::Bend, c, &[], time, &p)
            }
            EffectKind::Warp => {
                let p = [[2.0, v[0] * u, 1.0 / (v[1] * u), time * part[2] * 1.2], [0.0; 4]];
                self.step(Pipe::Bend, c, &[], time, &p)
            }
            EffectKind::Kaleidoscope => {
                let (x, y) = point(3);
                let wedge = std::f64::consts::PI / v[0].round().max(2.0);
                let p = [[x, y, wedge, v[1].to_radians()], [100.0 / v[2].max(1.0), 0.0, 0.0, 0.0]];
                self.step(Pipe::Kaleido, c, &[], time, &p)
            }
            EffectKind::StickerOutline => {
                let (wide, glow) = (v[0] * u, v[3] * u);
                let far = self.nearest(&c, wide + if part[2] > 0.0 { glow } else { 0.0 } + 2.0);
                let p = [[wide, part[1], part[2], glow], color];
                let out = self.step(Pipe::Sticker, c, &[&far], time, &p);
                self.work.give(far);
                out
            }
            _ => c,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::{Effect, MOST_PARAMS};

    #[test]
    fn a_shake_of_an_older_project_moves_as_it_did() {
        for (time, amount, speed) in [(0.0, 30.0, 50.0), (0.77, 30.0, 50.0), (3.1, 90.0, 180.0)] {
            let mut v = [0.0; MOST_PARAMS];
            let new = Effect::new(EffectKind::Shake);
            new.params.iter().zip(&mut v).for_each(|(p, v)| *v = p.value);
            (v[0], v[1]) = (amount, speed);
            let f = Fx { kind: EffectKind::Shake, v, color: qedit_core::Color::WHITE, file: None };
            // as version 3.0.0 had it
            let part = [amount / 100.0, speed / 100.0];
            let t = time * (0.3 + 2.2 * part[1]);
            let sway = |a: f64, b: f64| {
                0.55 * (t * 2.1 + a).sin() + 0.3 * (t * 5.3 + b).sin() + 0.15 * (t * 12.7 + a * b).sin()
            };
            let most = part[0] * 0.05 * 1080.0;
            let turn = (sway(2.2, 5.0) * part[0] * 1.2f64).to_radians();
            let zoom = 1.0 + 0.1 * part[0] + 2.0 * turn.abs();
            let old = [turn.cos() / zoom, turn.sin() / zoom, sway(0.3, 1.9) * most, sway(4.1, 0.7) * most];
            for (a, b) in pose(&f, time, 1080.0).iter().zip(old) {
                assert!((a - b).abs() < 1e-9, "{a} {b}");
            }
        }
    }
}
