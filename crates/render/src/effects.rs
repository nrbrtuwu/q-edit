//! Effects: which passes each is made of. What they look like is in shaders/effects.wgsl.
use crate::lut::LutTexture;
use crate::passes::{Canvas, Pipe};
use crate::renderer::{Area, Renderer, rgba};
use crate::scene::Fx;
use qedit_core::EffectKind;
use std::path::Path;
use std::time::{Duration, Instant};

/// The numbers of numbers.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Numbers {
    size: [f32; 2],
    at: [f32; 2],
    pic: [f32; 2],
    time: f32,
    unit: f32,
    pub p: [[f32; 4]; 13],
    open: [f32; 4],
}

impl Numbers {
    pub fn of(c: &Canvas) -> Numbers {
        Numbers {
            size: [c.w as f32, c.h as f32],
            at: [c.at.0 as f32, c.at.1 as f32],
            pic: [c.pic.0 as f32, c.pic.1 as f32],
            time: 0.0,
            unit: c.unit as f32,
            p: [[0.0; 4]; 13],
            open: [c.open as u32 as f32, 0.0, 0.0, 0.0],
        }
    }
}

/// The outline of a layer, for effects that go along it; in layer pixels from its centre.
pub(crate) struct Shape {
    pub edge: Area,
    pub round: f64,
    /// It isn't a rectangle: a text, a logo, something with its background keyed out.
    pub alpha: bool,
    /// How far the layer is turned: shadows fall the same way whatever that is.
    pub turn: f64,
}

/// Effects that go around the cropped picture, after all others.
pub(crate) fn is_outer(k: EffectKind) -> bool {
    matches!(k, EffectKind::Border | EffectKind::DropShadow)
}

/// How many pixels an effect looks around or spreads, and whether it needs the whole picture, also
/// what is outside of the frame.
pub(crate) fn reach(f: &Fx, unit: f64, size: (f64, f64)) -> (f64, bool) {
    let px = |i: usize| f.v[i].abs() * unit;
    let long = size.0.max(size.1);
    match f.kind {
        EffectKind::Blur => (px(0) * 1.5, false),
        EffectKind::MotionBlur => (px(0) * 0.5, false),
        EffectKind::ZoomBlur => (long * f.v[0] / 250.0, true),
        EffectKind::Pixelate | EffectKind::Halftone => (px(0) * 2.0, false),
        EffectKind::Glow => (px(1) * 1.5, false),
        EffectKind::RgbSplit | EffectKind::Border => (px(0), false),
        EffectKind::Edges => (3.0 * unit, false),
        EffectKind::Glitch => (long * 0.12, true),
        EffectKind::Shake => (long * 0.05, true),
        EffectKind::Scanlines | EffectKind::Mirror | EffectKind::Fisheye => (0.0, true),
        EffectKind::DropShadow => (px(0) + px(2) * 1.5, false),
        _ => (0.0, false),
    }
}

impl Renderer {
    /// A canvas of the same size and place.
    fn same(&mut self, c: &Canvas) -> Canvas {
        let mut n = self.work.canvas(c.w, c.h);
        (n.at, n.pic, n.unit, n.open) = (c.at, c.pic, c.unit, c.open);
        n
    }

    /// One pass over a whole canvas.
    fn step(&mut self, pipe: Pipe, c: Canvas, more: &[&Canvas], time: f64, p: &[[f64; 4]]) -> Canvas {
        let mut out = self.same(&c);
        let mut n = Numbers::of(&c);
        n.time = time as f32;
        for (to, v) in n.p.iter_mut().zip(p) {
            *to = v.map(|x| x as f32);
        }
        let views: Vec<_> = [&c].into_iter().chain(more.iter().copied()).map(Canvas::view).collect();
        self.work.pass(pipe, &mut out, &views.iter().collect::<Vec<_>>(), &n);
        self.work.give(c);
        out
    }

    /// Gaussian blur; `sigma` in texels.
    pub(crate) fn blur(&mut self, c: Canvas, sigma: f64) -> Canvas {
        if sigma < 0.15 {
            return c;
        }
        let out = self.blurred(&c, sigma);
        self.work.give(c);
        out
    }

    /// A blurred copy. Large blurs are made on a smaller picture: much quicker, and since what
    /// making it smaller already blurs is counted, the result is the same.
    pub(crate) fn blurred(&mut self, c: &Canvas, sigma: f64) -> Canvas {
        let sigma = sigma.max(0.05);
        let mut halvings = 0;
        while sigma / 2f64.powi(halvings) >= 5.0 {
            halvings += 1;
        }
        let area = 4f64.powi(halvings);
        let low = ((sigma * sigma - (area - 1.0) / 12.0) / area).max(0.0025).sqrt();
        let mut small: Option<Canvas> = None;
        for _ in 0..halvings {
            let of = small.as_ref().unwrap_or(c);
            let (view, n) = (of.view(), Numbers::of(of));
            let mut half = self.work.canvas(of.w.div_ceil(2), of.h.div_ceil(2));
            self.work.pass(Pipe::Half, &mut half, &[&view], &n);
            if let Some(old) = small.replace(half) {
                self.work.give(old);
            }
        }
        for (x, y) in [(1.0, 0.0), (0.0, 1.0)] {
            let of = small.as_ref().unwrap_or(c);
            let (view, mut n) = (of.view(), Numbers::of(of));
            n.p[0] = [x, y, low as f32, 0.0];
            let (w, h) = (of.w, of.h);
            let mut next = self.work.canvas(w, h);
            self.work.pass(Pipe::Gauss, &mut next, &[&view], &n);
            if let Some(old) = small.replace(next) {
                self.work.give(old);
            }
        }
        let mut done = small.unwrap();
        if halvings > 0 {
            let mut n = Numbers::of(&done);
            n.p[0][0] = 0.5f32.powi(halvings);
            let mut full = self.work.canvas(c.w, c.h);
            self.work.pass(Pipe::Up, &mut full, &[&done.view()], &n);
            self.work.give(std::mem::replace(&mut done, full));
        }
        (done.at, done.pic, done.unit, done.open) = (c.at, c.pic, c.unit, c.open);
        done
    }

    /// Squares of `size` texels, counted from the top left corner of the picture.
    pub(crate) fn squares(&mut self, c: Canvas, size: f64) -> Canvas {
        let size = size.max(1.0);
        let first = |at: f64, pic: f64| ((at + pic / 2.0) / size).floor();
        let (x, y) = (first(c.at.0, c.pic.0), first(c.at.1, c.pic.1));
        let count = |n: u32| (n as f64 / size).ceil() as u32 + 1;
        let mut cells = self.work.canvas(count(c.w), count(c.h));
        let mut n = Numbers::of(&c);
        n.p[0] = [size as f32, x as f32, y as f32, 0.0];
        self.work.pass(Pipe::Cells, &mut cells, &[&c.view()], &n);
        let out = self.step(Pipe::Squares, c, &[&cells], 0.0, &[[size, x, y, 0.0]]);
        self.work.give(cells);
        out
    }

    pub(crate) fn sharpen(&mut self, c: Canvas, amount: f64) -> Canvas {
        if amount <= 0.0 { c } else { self.step(Pipe::Sharpen, c, &[], 0.0, &[[amount, 0.0, 0.0, 0.0]]) }
    }

    /// One effect. `k`: texels of the canvas per layer pixel.
    pub(crate) fn effect(&mut self, mut c: Canvas, f: &Fx, shape: &Shape, time: f64, k: f64) -> Canvas {
        let (v, u) = (f.v, c.unit);
        let part = v.map(|x| x / 100.0);
        let color = rgba(f.color).map(f64::from);
        let way = |degrees: f64, long: f64| {
            let (s, c) = degrees.to_radians().sin_cos();
            (c * long, s * long)
        };
        match f.kind {
            EffectKind::Blur => self.blur(c, v[0] * u * 0.5),
            EffectKind::MotionBlur => {
                // 16 samples close together, then 16 of those far apart: as smooth as 256
                for long in [v[0] * u / 256.0, v[0] * u / 16.0] {
                    let (x, y) = way(v[1], long);
                    c = self.step(Pipe::Line, c, &[], time, &[[x, y, 16.0, 0.0]]);
                }
                c
            }
            EffectKind::ZoomBlur => {
                let (x, y) = (part[1] * c.pic.0 - c.at.0, -part[2] * c.pic.1 - c.at.1);
                let step = (1.0 - 0.5 * part[0]).powf(1.0 / 256.0);
                for k in [step, step.powi(16)] {
                    c = self.step(Pipe::Zoom, c, &[], time, &[[x, y, k, 16.0]]);
                }
                c
            }
            EffectKind::Pixelate => self.squares(c, v[0] * u),
            EffectKind::Glow => {
                let mut n = Numbers::of(&c);
                n.p[0][0] = part[2] as f32;
                let mut bright = self.same(&c);
                self.work.pass(Pipe::Bright, &mut bright, &[&c.view()], &n);
                let near = self.blurred(&bright, v[1] * u * 0.14);
                let wide = self.blur(bright, v[1] * u * 0.5);
                let out = self.step(Pipe::Glow, c, &[&near, &wide], time, &[[part[0], part[2], 0.0, 0.0]]);
                self.work.give(near);
                self.work.give(wide);
                out
            }
            EffectKind::LightLeak => {
                self.step(Pipe::Leak, c, &[], time, &[[part[0], part[1], 0.0, 0.0], color])
            }
            EffectKind::BlackWhite => self.step(Pipe::Colour, c, &[], time, &[[0.0, part[0], 0.0, 0.0]]),
            EffectKind::Sepia => self.step(Pipe::Colour, c, &[], time, &[[1.0, part[0], 0.0, 0.0]]),
            EffectKind::Invert => self.step(Pipe::Colour, c, &[], time, &[[2.0, part[0], 0.0, 0.0]]),
            EffectKind::Duotone => self.step(Pipe::Colour, c, &[], time, &[[3.0, part[0], 0.0, 0.0], color]),
            EffectKind::Posterize => {
                self.step(Pipe::Colour, c, &[], time, &[[4.0, 1.0, v[0].round().max(2.0), 0.0]])
            }
            EffectKind::Lut => match f.file.as_deref().and_then(|p| self.lut(p)) {
                Some(lut) => {
                    let mut out = self.same(&c);
                    let mut n = Numbers::of(&c);
                    n.p[..5].copy_from_slice(&lut.numbers);
                    n.p[0][2] = part[0] as f32;
                    self.work.pass(Pipe::Lut, &mut out, &[&c.view(), &lut.view], &n);
                    self.work.give(c);
                    out
                }
                None => c,
            },
            EffectKind::ChromaKey => {
                self.step(Pipe::Chroma, c, &[], time, &[[part[0], part[1], part[2], 0.0], color])
            }
            EffectKind::LumaKey => self.step(Pipe::Luma, c, &[], time, &[[part[0], part[1], part[2], 0.0]]),
            EffectKind::RgbSplit => {
                let (x, y) = way(v[1], v[0] * u);
                self.step(Pipe::Split, c, &[], time, &[[x, y, 0.0, 0.0]])
            }
            EffectKind::Glitch => self.step(Pipe::Glitch, c, &[], time, &[[part[0], part[1], 0.0, 0.0]]),
            EffectKind::Scanlines => self.step(Pipe::Tube, c, &[], time, &[[part[0], part[1], 0.0, 0.0]]),
            EffectKind::Halftone => {
                let cell = (v[0] * u).max(3.0);
                let even = self.blurred(&c, cell * 0.3);
                let out = self.step(Pipe::Dots, c, &[&even], time, &[[cell, part[1], 0.0, 0.0]]);
                self.work.give(even);
                out
            }
            EffectKind::Edges => self.step(Pipe::Edges, c, &[], time, &[[part[0], 0.0, 0.0, 0.0]]),
            EffectKind::Mirror => {
                let (x, y) = way(v[0], 1.0);
                let at = part[1] * (x.abs() * c.pic.0 + y.abs() * c.pic.1);
                self.step(Pipe::Mirror, c, &[], time, &[[x, y, at, 0.0]])
            }
            EffectKind::Fisheye => self.step(Pipe::Lens, c, &[], time, &[[part[0], 0.0, 0.0, 0.0]]),
            EffectKind::Shake => {
                // a hand: slow swaying with some faster trembling on it
                let t = time * (0.3 + 2.2 * part[1]);
                let sway = |a: f64, b: f64| {
                    0.55 * (t * 2.1 + a).sin() + 0.3 * (t * 5.3 + b).sin() + 0.15 * (t * 12.7 + a * b).sin()
                };
                let most = part[0] * 0.05 * c.pic.0.min(c.pic.1);
                let (x, y) = (sway(0.3, 1.9) * most, sway(4.1, 0.7) * most);
                let turn = (sway(2.2, 5.0) * part[0] * 1.2f64).to_radians();
                // closer, so that the edges stay outside
                let zoom = 1.0 + 0.1 * part[0] + 2.0 * turn.abs();
                let (s, k) = turn.sin_cos();
                self.step(Pipe::Shake, c, &[], time, &[[k / zoom, s / zoom, x, y]])
            }
            EffectKind::Border => {
                let e = shape.edge;
                let edge = [e.l * k, e.t * k, e.r * k, e.b * k];
                let pipe = if shape.alpha { Pipe::Outline } else { Pipe::Border };
                self.step(pipe, c, &[], time, &[edge, [shape.round * k, v[0] * u, 0.0, 0.0], color])
            }
            EffectKind::DropShadow => {
                // 0 degrees is up, then clockwise
                let (x, y) = way(v[1] - shape.turn - 90.0, v[0] * u);
                let soft = self.blurred(&c, v[2] * u * 0.5);
                let p = [[x, y, part[3] * color[3], 0.0], color];
                let out = self.step(Pipe::Shadow, c, &[&soft], time, &p);
                self.work.give(soft);
                out
            }
        }
    }

    /// The table of a .cube file, read once. One that can't be read is tried again now and then.
    fn lut(&mut self, path: &Path) -> Option<LutTexture> {
        if let Some((when, lut)) = self.luts.get(path)
            && (lut.is_some() || when.elapsed() < Duration::from_secs(5))
        {
            return lut.clone();
        }
        let lut = crate::Lut::load(path)
            .inspect_err(|e| log::warn!("{}: {e:#}", path.display()))
            .ok()
            .map(|l| LutTexture::new(&self.work.gpu, &l));
        self.luts.insert(path.to_path_buf(), (Instant::now(), lut.clone()));
        lut
    }
}
