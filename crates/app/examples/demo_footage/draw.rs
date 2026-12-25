//! Pictures made of numbers: noise, gradients, masks, and layers that slide by parts of a pixel.

use std::f32::consts::TAU;

use resvg::tiny_skia::{FillRule, Mask, PathBuilder, Rect, Transform};

pub type Rgb = [f32; 3];

pub fn rgb(hex: u32) -> Rgb {
    [16, 8, 0].map(|s| (hex >> s & 255) as f32)
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn add(a: Rgb, b: Rgb, k: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + b[i] * k)
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The colour at `p` (0 to 1) of a gradient.
pub fn ramp(stops: &[(f32, u32)], p: f32) -> Rgb {
    for s in stops.windows(2) {
        if p <= s[1].0 {
            return mix(rgb(s[0].1), rgb(s[1].1), ((p - s[0].0) / (s[1].0 - s[0].0)).max(0.0));
        }
    }
    rgb(stops[stops.len() - 1].1)
}

pub fn glow(x: f32, y: f32, cx: f32, cy: f32, radius: f32) -> f32 {
    (-(x - cx).hypot(y - cy) / radius).exp()
}

pub fn disc(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    (r - (x - cx).hypot(y - cy) + 0.5).clamp(0.0, 1.0)
}

/// Random numbers that are the same every time (SplitMix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d)
    }

    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ z >> 31) >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    pub fn normal(&mut self) -> f32 {
        let r = (-2.0 * (1.0 - self.unit()).ln()).sqrt();
        r * (TAU * self.unit()).cos()
    }
}

/// Smooth noise along a line, -1 to 1.
pub fn noise1(n: usize, scale: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng::new(seed);
    let at: Vec<f32> = (0..(n as f32 / scale) as usize + 3).map(|_| r.range(-1.0, 1.0)).collect();
    let value = |x: usize| {
        let x = x as f32 / scale;
        let (i, f) = (x as usize, x.fract());
        let f = f * f * (3.0 - 2.0 * f);
        at[i] * (1.0 - f) + at[i + 1] * f
    };
    (0..n).map(value).collect()
}

/// Noise with ever finer detail, -1 to 1; `ridged` has sharp tops, like mountains.
pub fn fractal(n: usize, scale: f32, seed: u64, octaves: u32, gain: f32, ridged: bool) -> Vec<f32> {
    let (mut out, mut amp, mut total) = (vec![0.0; n], 1.0, 0.0);
    for o in 0..octaves {
        let v = noise1(n, (scale / f32::powi(2.0, o as i32)).max(1.0), seed + u64::from(o) * 17);
        for (to, v) in out.iter_mut().zip(v) {
            *to += amp * if ridged { 1.0 - 2.0 * v.abs() } else { v };
        }
        total += amp;
        amp *= gain;
    }
    out.iter_mut().for_each(|v| *v /= total);
    out
}

/// The Fourier transform in place; the length must be a power of two.
pub fn fft(a: &mut [[f32; 2]]) {
    let n = a.len();
    assert!(n.is_power_of_two());
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let turns: Vec<[f32; 2]> = (0..n / 2)
        .map(|k| {
            let (s, c) = (std::f64::consts::TAU * k as f64 / n as f64).sin_cos();
            [c as f32, s as f32]
        })
        .collect();
    let mut len = 2;
    while len <= n {
        for part in a.chunks_mut(len) {
            let (low, high) = part.split_at_mut(len / 2);
            for (k, (l, h)) in low.iter_mut().zip(high).enumerate() {
                let t = turns[k * (n / len)];
                let v = [h[0] * t[0] - h[1] * t[1], h[0] * t[1] + h[1] * t[0]];
                *h = [l[0] - v[0], l[1] - v[1]];
                *l = [l[0] + v[0], l[1] + v[1]];
            }
        }
        len *= 2;
    }
}

/// A square of cloudy noise, 0 to 1, that continues at its edges.
pub struct Clouds {
    n: usize,
    a: Vec<f32>,
}

impl Clouds {
    /// A higher `beta` is softer; `stretch` makes the clouds wide (over 1) or tall (under 1).
    pub fn new(n: usize, seed: u64, beta: f32, stretch: f32) -> Self {
        let mut r = Rng::new(seed);
        let freq = |k: usize| (if k < n / 2 { k as f32 } else { k as f32 - n as f32 }) / n as f32;
        let mut a = vec![[0.0; 2]; n * n];
        for y in 0..n {
            for x in 0..n {
                let f = (freq(x) * stretch).hypot(freq(y)).max(1e-9).powf(beta);
                a[y * n + x] = [r.normal() / f, r.normal() / f];
            }
        }
        a[0] = [0.0; 2];
        for _ in 0..2 {
            a.chunks_mut(n).for_each(fft);
            for y in 0..n {
                for x in 0..y {
                    a.swap(y * n + x, x * n + y);
                }
            }
        }
        let (low, high) = a.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v[0]), h.max(v[0])));
        Self { n, a: a.iter().map(|v| (v[0] - low) / (high - low)).collect() }
    }

    pub fn at(&self, x: i32, y: i32) -> f32 {
        let m = self.n as i32 - 1;
        self.a[(y & m) as usize * self.n + (x & m) as usize]
    }

    /// Between the points as well.
    pub fn between(&self, x: f32, y: f32) -> f32 {
        let (xi, yi) = (x.floor(), y.floor());
        let (fx, fy, xi, yi) = (x - xi, y - yi, xi as i32, yi as i32);
        let row = |y| self.at(xi, y) * (1.0 - fx) + self.at(xi + 1, y) * fx;
        row(yi) * (1.0 - fy) + row(yi + 1) * fy
    }
}

#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Rgb>,
}

impl Img {
    pub fn new(w: usize, h: usize, f: impl Fn(usize, usize) -> Rgb) -> Self {
        Self { w, h, px: (0..w * h).map(|i| f(i % w, i / w)).collect() }
    }

    /// From top to bottom.
    pub fn gradient(w: usize, h: usize, stops: &[(f32, u32)]) -> Self {
        let rows: Vec<Rgb> = (0..h).map(|y| ramp(stops, y as f32 / (h - 1) as f32)).collect();
        Self::new(w, h, |_, y| rows[y])
    }

    pub fn at(&mut self, x: usize, y: usize) -> &mut Rgb {
        &mut self.px[y * self.w + x]
    }

    /// Paints a colour over the picture, as strongly as `alpha` says for each point.
    pub fn paint(&mut self, colour: u32, alpha: impl Fn(f32, f32) -> f32) {
        let (w, c) = (self.w, rgb(colour));
        for (i, p) in self.px.iter_mut().enumerate() {
            *p = mix(*p, c, alpha((i % w) as f32, (i / w) as f32));
        }
    }

    /// The same for the `r` points around (cx, cy) only; nothing is drawn if they aren't all in the picture.
    pub fn spot(&mut self, cx: f32, cy: f32, r: i32, f: impl Fn(Rgb, f32, f32) -> Rgb) {
        let (x0, y0) = (cx.floor() as i32 - r, cy.floor() as i32 - r);
        if x0 < 0 || y0 < 0 || x0 + 2 * r >= self.w as i32 || y0 + 2 * r >= self.h as i32 {
            return;
        }
        for y in y0..=y0 + 2 * r {
            for x in x0..=x0 + 2 * r {
                let p = self.at(x as usize, y as usize);
                *p = f(*p, x as f32, y as f32);
            }
        }
    }

    /// Adds stars above the row `bottom`; the answer is where they are, and a number to twinkle by.
    pub fn stars(&mut self, count: usize, seed: u64, bottom: f32, strength: f32) -> Vec<(usize, usize, f32)> {
        let mut r = Rng::new(seed);
        let mut out = vec![];
        for _ in 0..count {
            let x = r.range(1.0, self.w as f32 - 2.0) as usize;
            let y = (r.unit().powf(1.4) * (bottom - 3.0)) as usize + 1;
            let b = r.unit().powi(3) * 200.0 * strength * (1.0 - y as f32 / bottom * 0.7);
            for (x, y, k) in
                [(x, y, 1.0), (x + 1, y, 0.45), (x, y + 1, 0.45), (x - 1, y, 0.2), (x, y - 1, 0.2)]
            {
                let p = self.at(x, y);
                *p = p.map(|v| v + b * k);
            }
            out.push((x, y, r.unit() * TAU));
        }
        out
    }
}

/// A picture wider or taller than the frame that slides over it.
pub struct Layer {
    w: usize,
    h: usize,
    top: i32,
    /// Colours already multiplied by the opacity, which comes last.
    px: Vec<[f32; 4]>,
}

impl Layer {
    /// `f` gives the colour and the opacity for a column and a row of the frame.
    pub fn new(w: usize, top: i32, bottom: i32, f: impl Fn(usize, i32) -> (Rgb, f32)) -> Self {
        let h = (bottom - top) as usize;
        let point = |i: usize| {
            let (c, a) = f(i % w, (i / w) as i32 + top);
            [c[0] * a, c[1] * a, c[2] * a, a]
        };
        Self { w, h, top, px: (0..w * h).map(point).collect() }
    }

    /// Draws the layer moved by `x` to the left and `y` down, above the row `bottom`.
    pub fn draw(&self, to: &mut Img, bottom: usize, x: f32, y: f32) {
        let x = x.min((self.w - to.w) as f32 - 1.001).max(0.0);
        let (xi, fx) = (x as usize, x.fract());
        let y = self.top as f32 + y;
        let (yi, fy) = (y.floor() as i32, y - y.floor());
        let weights = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
        let empty = vec![[0.0; 4]; to.w + 1];
        let row = |r: i32| {
            if (0..self.h as i32).contains(&r) {
                &self.px[r as usize * self.w + xi..][..=to.w]
            } else {
                &empty[..]
            }
        };
        for at in yi.max(0)..(yi + self.h as i32 + 1).min(bottom as i32) {
            let (a, b) = (row(at - yi), row(at - yi - 1));
            let line = &mut to.px[at as usize * to.w..][..to.w];
            for (i, p) in line.iter_mut().enumerate() {
                let four = [a[i], a[i + 1], b[i], b[i + 1]];
                let v = |c: usize| (0..4).map(|k| four[k][c] * weights[k]).sum::<f32>();
                let keep = 1.0 - v(3);
                *p = std::array::from_fn(|c| p[c] * keep + v(c));
            }
        }
    }
}

/// The ground below a line and what stands on it.
pub struct Shapes(PathBuilder);

impl Shapes {
    pub fn new() -> Self {
        Self(PathBuilder::new())
    }

    pub fn polygon(&mut self, points: impl IntoIterator<Item = (f32, f32)>) {
        for (i, (x, y)) in points.into_iter().enumerate() {
            if i == 0 { self.0.move_to(x, y) } else { self.0.line_to(x, y) }
        }
        self.0.close();
    }

    /// Everything from the line down to `bottom`.
    pub fn ground(&mut self, line: &[f32], bottom: f32) {
        let last = line.len() - 1;
        let top = (0..last).step_by(2).chain([last]).map(|x| (x as f32, line[x]));
        self.polygon(
            [(0.0, bottom)]
                .into_iter()
                .chain(top)
                .chain([(last as f32 + 1.0, line[last]), (last as f32 + 1.0, bottom)]),
        );
    }

    /// A conifer made of jagged tiers.
    pub fn pine(&mut self, x: f32, base: f32, height: f32, width: f32, r: &mut Rng) {
        if let Some(trunk) =
            Rect::from_ltrb(x - height * 0.012, base - height * 0.2, x + height * 0.012, base)
        {
            self.0.push_rect(trunk);
        }
        for i in 0..11 {
            let f = i as f32 / 11.0;
            let y = base - height * (0.08 + 0.92 * f);
            let half = width * (1.0 - f).powf(0.85) * r.range(0.8, 1.15) + 0.5;
            let rise = height * 0.14 * (1.0 - f * 0.5);
            self.polygon([
                (x, y - rise),
                (x + half, y + rise * 0.25),
                (x + half * 0.3, y),
                (x - half * 0.3, y + rise * 0.1),
                (x - half, y + rise * 0.3),
            ]);
        }
    }

    /// How much of every point is covered.
    pub fn mask(self, w: usize, h: usize) -> impl Fn(usize, i32) -> f32 {
        let mut m = Mask::new(w as u32, h as u32).expect("a size above zero");
        if let Some(path) = self.0.finish() {
            m.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
        move |x, y| f32::from(m.data()[y as usize * w + x]) / 255.0
    }
}
