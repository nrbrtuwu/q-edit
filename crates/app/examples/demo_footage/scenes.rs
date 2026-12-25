//! The six landscapes and the two pictures.

use std::f32::consts::PI;

use resvg::tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};
use rustybuzz::ttf_parser::{Face, GlyphId, OutlineBuilder};

use crate::draw::{
    Clouds, Img, Layer, Rgb, Rng, Shapes, add, disc, fractal, glow, mix, noise1, ramp, rgb, smooth,
};

pub struct Info {
    pub name: &'static str,
    pub about: &'static str,
    pub w: usize,
    pub h: usize,
    pub fps: u32,
    pub secs: u32,
}

pub trait Scene: Sync {
    fn info(&self) -> Info;
    /// The picture at a time in seconds.
    fn frame(&self, t: f32) -> Img;
}

pub const ALL: [fn() -> Box<dyn Scene>; 6] = [
    || Box::new(Mountains::new()),
    || Box::new(Ocean::new()),
    || Box::new(Forest::new()),
    || Box::new(City::new()),
    || Box::new(Aurora::new()),
    || Box::new(Sky::new()),
];

const W: usize = 1920;
const H: usize = 1080;

fn lowest(line: &[f32]) -> i32 {
    line.iter().copied().fold(f32::MAX, f32::min) as i32
}

/// The colour of a ridge `d` points below its top, which fades into haze.
fn hazy(colour: u32, haze: u32, d: f32, depth: f32, strength: f32) -> Rgb {
    mix(rgb(colour), rgb(haze), smooth(0.0, depth, d) * strength)
}

/// Fog of one colour, `h` points high and soft at both edges.
fn mist(w: usize, top: i32, h: i32, colour: u32, alpha: impl Fn(i32, i32) -> f32) -> Layer {
    Layer::new(w, top, top + h, |x, y| {
        let middle = h as f32 / 2.0;
        let edge = (-(((y - top) as f32 - middle) / (middle / 2.0)).powi(2)).exp();
        (rgb(colour), alpha(x as i32, y - top) * edge)
    })
}

/// Ridges at dawn with a slow sideways camera.
struct Mountains {
    sky: Img,
    ridges: Vec<Layer>,
    mist: [Layer; 2],
    birds: Vec<[f32; 3]>,
}

impl Mountains {
    fn new() -> Self {
        let stops = [
            (0.0, 0x1d2352),
            (0.22, 0x4a4a86),
            (0.4, 0xb76e8f),
            (0.52, 0xf2a27f),
            (0.62, 0xffd29a),
            (1.0, 0xffe6bd),
        ];
        let mut sky = Img::gradient(W, H, &stops);
        sky.stars(500, 3, 330.0, 0.8);
        let (sx, sy) = (1330.0, 545.0);
        sky.paint(0xffd9a0, |x, y| glow(x, y, sx, sy, 210.0) * 0.75);
        sky.paint(0xfff3d6, |x, y| disc(x, y, sx, sy, 62.0));
        let clouds = Clouds::new(2048, 5, 1.7, 7.0);
        sky.paint(0xffb99a, |x, y| {
            let band = smooth(170.0, 430.0, y) * (1.0 - smooth(440.0, 570.0, y));
            smooth(0.55, 0.85, clouds.at(x as i32, y as i32)) * band * 0.5
        });
        let wide = W + 400;
        let rock = Clouds::new(2048, 9, 1.5, 1.0);
        let specs = [
            (0xb9829a, 0xf7b695, 590.0, 130.0),
            (0x8e6590, 0xeca592, 650.0, 140.0),
            (0x6c5084, 0xcf8d93, 715.0, 130.0),
            (0x4a3a70, 0xa8748d, 790.0, 120.0),
            (0x2e2854, 0x7a5a82, 880.0, 100.0),
            (0x171736, 0x4d3d68, 985.0, 80.0),
        ];
        let ridge = |(i, (colour, haze, base, amp)): (usize, (u32, u32, f32, f32))| {
            let shape = fractal(wide, 620.0 - i as f32 * 45.0, 20 + i as u64 * 7, 7, 0.52, true);
            let line: Vec<f32> = shape.iter().map(|v| base - v * amp).collect();
            if i < 4 {
                return Layer::new(wide, lowest(&line) - 2, H as i32, |x, y| {
                    let d = y as f32 - line[x];
                    let grain = 1.0 + (rock.at(x as i32, y) - 0.5) * 0.16;
                    (hazy(colour, haze, d, 210.0, 0.9).map(|v| v * grain), (d + 0.5).clamp(0.0, 1.0))
                });
            }
            let (mut r, woods) = (Rng::new(i as u64), noise1(wide, 190.0, i as u64));
            let mut s = Shapes::new();
            s.ground(&line, H as f32);
            for x in (0..wide).step_by(if i == 5 { 13 } else { 9 }).filter(|&x| woods[x] > -0.15) {
                let h = r.range(22.0, 55.0) * (i as f32 - 2.8);
                s.pine(x as f32, line[x] + 8.0, h, h * 0.2, &mut r);
            }
            let trees = s.mask(wide, H);
            Layer::new(wide, lowest(&line) - 140, H as i32, |x, y| {
                (hazy(colour, haze, y as f32 - line[x], 240.0, 0.55), trees(x, y))
            })
        };
        let ridges = specs.into_iter().enumerate().map(ridge).collect();
        let fog = Clouds::new(2048, 31, 1.9, 4.0);
        let band = |k: i32, top| {
            mist(W + 700, top, 260, 0xffd4bd, |x, y| smooth(0.35, 0.8, fog.at(x, y + k * 300)) * 0.55)
        };
        let mut r = Rng::new(8);
        let birds = (0..9).map(|_| [r.unit(), r.unit(), r.unit()]).collect();
        Self { sky, ridges, mist: [band(0, 610), band(1, 760)], birds }
    }
}

impl Scene for Mountains {
    fn info(&self) -> Info {
        Info { name: "dawn_mountains", about: "ridges at dawn", w: W, h: H, fps: 30, secs: 12 }
    }

    fn frame(&self, t: f32) -> Img {
        let u = t / 12.0;
        let mut img = self.sky.clone();
        let mut wings = PathBuilder::new();
        for [a, b, c] in &self.birds {
            let (x, y) = (620.0 + a * 320.0 + t * 26.0, 290.0 + b * 130.0 + (t + c * 6.0).sin() * 6.0);
            let flap = (t * 7.0 + c * 6.0).sin() * 7.0;
            wings.move_to(x - 13.0, y - flap);
            wings.quad_to(x - 5.0, y - flap * 0.7, x, y);
            wings.quad_to(x + 5.0, y - flap * 0.7, x + 13.0, y - flap);
        }
        let pen =
            Stroke { width: 2.6, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        if let Some(p) = wings.finish().and_then(|p| p.stroke(&pen, 1.0)) {
            let mut m = Mask::new(W as u32, H as u32).expect("a size above zero");
            m.fill_path(&p, FillRule::Winding, true, Transform::identity());
            img.paint(0x3a2b55, |x, y| f32::from(m.data()[y as usize * W + x as usize]) / 255.0 * 0.75);
        }
        for (i, ridge) in self.ridges.iter().enumerate() {
            let k = i as f32;
            ridge.draw(&mut img, H, 20.0 + u * (18.0 + k * k * 13.0), (1.0 - u) * k * 5.0);
            match i {
                1 => self.mist[0].draw(&mut img, H, 40.0 + t * 22.0, 0.0),
                3 => self.mist[1].draw(&mut img, H, 600.0 - t * 30.0, 0.0),
                _ => {}
            }
        }
        img
    }
}

/// Sunset over the sea with a glittering path of light.
struct Ocean {
    sky: Img,
    clouds: Layer,
    island: Layer,
    waves: [Clouds; 2],
    water: Vec<Rgb>,
}

impl Ocean {
    const TOP: usize = 610;
    const SUN: f32 = 1150.0;

    fn new() -> Self {
        let top = Self::TOP;
        let hy = top as f32;
        let stops = [(0.0, 0x201a4a), (0.35, 0x5b2d6e), (0.62, 0xc24a6c), (0.82, 0xf58058), (1.0, 0xffc46b)];
        let mut sky = Img::gradient(W, top, &stops);
        sky.stars(220, 4, 240.0, 0.6);
        sky.paint(0xffb45e, |x, y| glow(x, y, Self::SUN, hy - 70.0, 230.0) * 0.7);
        for y in 0..top {
            let v = y as f32;
            let slit = 1.0 - smooth(0.55, 0.8, ((v - hy) * 0.33).sin()) * smooth(hy - 95.0, hy - 20.0, v);
            let sun = ramp(&[(0.0, 0xfff1b0), (0.68, 0xfff1b0), (1.0, 0xff7a4d)], v / (hy - 1.0));
            for x in 0..W {
                let p = sky.at(x, y);
                *p = mix(*p, sun, disc(x as f32, v, Self::SUN, hy - 70.0, 112.0) * slit);
            }
        }
        let wide = W + 260;
        let cl = Clouds::new(2048, 12, 1.75, 6.0);
        let clouds = Layer::new(wide, 0, top as i32, |x, y| {
            let v = y as f32;
            let band = smooth(60.0, 210.0, v) * (1.0 - smooth(470.0, 590.0, v));
            let a = smooth(0.52, 0.82, cl.at(x as i32, y)) * band;
            let rim = (a - smooth(0.52, 0.82, cl.at(x as i32, y + 14))).clamp(0.0, 1.0);
            let c = ramp(&[(0.0, 0x2c1c50), (0.6, 0x7d2f62), (1.0, 0xc05560)], v / (hy - 1.0));
            (add(c, rgb(0xffab6a), rim * 0.9).map(|v| v.min(255.0)), a * 0.88)
        });
        let hills = fractal(wide, 180.0, 41, 6, 0.5, false);
        let coast = |x: usize| {
            let far = x as f32 - 330.0;
            let up = hills[x] * 90.0 + 36.0 - (far / 300.0).powi(2) * 60.0;
            if far.abs() < 420.0 { hy + 2.0 - up.max(0.0) } else { hy + 4.0 }
        };
        let island = Layer::new(wide, top as i32 - 110, top as i32 + 3, |x, y| {
            (rgb(0x3b1c48), (y as f32 - coast(x) + 0.5).clamp(0.0, 1.0))
        });
        let deep = [(0.0, 0xd96a62), (0.12, 0x8c3f6c), (0.45, 0x3c2458), (1.0, 0x140f30)];
        let water = (0..H - top).map(|y| ramp(&deep, y as f32 / (H - top - 1) as f32)).collect();
        Self {
            sky,
            clouds,
            island,
            waves: [Clouds::new(1024, 50, 1.3, 3.0), Clouds::new(1024, 51, 1.2, 2.2)],
            water,
        }
    }
}

impl Scene for Ocean {
    fn info(&self) -> Info {
        Info { name: "sunset_ocean", about: "sunset over the sea", w: W, h: H, fps: 60, secs: 10 }
    }

    fn frame(&self, t: f32) -> Img {
        let top = Self::TOP;
        let mut img = Img { w: W, h: H, px: self.sky.px.clone() };
        img.px.resize(W * H, [0.0; 3]);
        self.clouds.draw(&mut img, top, 10.0 + t * 14.0, 0.0);
        self.island.draw(&mut img, H, 40.0 + t * 8.0, 0.0);
        let (above, sea) = img.px.split_at_mut(W * top);
        for (row, line) in sea.chunks_mut(W).enumerate() {
            let r = row as f32 + 1.0;
            let z = 120_000.0 / (r + 14.0);
            let (fade, k) = (smooth(0.0, 26.0, r), 0.55 * (-(r - 1.0) / 210.0).exp());
            for (x, p) in line.iter_mut().enumerate() {
                let wx = (x as f32 - W as f32 / 2.0) * z / 1200.0;
                let wave = |n: usize, k: f32, a: f32, b: f32| {
                    self.waves[n].at((wx * k + t * a) as i32, (z * k + t * b) as i32) - 0.5
                };
                let w = wave(0, 1.6, 9.0, 22.0) * 2.6 + wave(1, 3.7, -14.0, 12.0) * 1.7;
                let path = (-((x as f32 - Self::SUN) / (40.0 + r * 0.75)).powi(2)).exp();
                let from = top as i32 - 1 - ((r - 1.0) * 0.9 + w * 46.0 * fade) as i32;
                let mirror = above[from.clamp(0, top as i32 - 1) as usize * W + x];
                let c = mix(add(self.water[row], rgb(0xc6608a), w * fade / 3.0), mirror, k);
                let light = smooth(0.25, 0.75, w) * path * 1.2 + path * (0.14 + w * 0.34) * fade;
                let c = mix(c, rgb(0xffcf7a), light.clamp(0.0, 1.0));
                *p = mix(c, rgb(0xfff6d0), smooth(0.52, 0.8, w) * path);
            }
        }
        for d in -6..7i32 {
            let a = (-(d as f32 / 2.4).powi(2)).exp() * 0.55;
            let y = (top as i32 + d) as usize;
            img.px[y * W..][..W].iter_mut().for_each(|p| *p = mix(*p, rgb(0xffb877), a));
        }
        img
    }
}

/// Pines in morning fog, upright, the camera slowly rising.
struct Forest {
    sky: Img,
    trees: Vec<Layer>,
    mist: Vec<Layer>,
    rays: Vec<f32>,
    motes: Vec<[f32; 4]>,
}

impl Forest {
    const W: usize = 1080;
    const H: usize = 1920;

    fn new() -> Self {
        let (w, h) = (Self::W, Self::H);
        let stops = [(0.0, 0x6f9d9b), (0.3, 0xc3dbc8), (0.45, 0xf2ecd0), (0.7, 0xa9c6b6), (1.0, 0x5d877f)];
        let mut sky = Img::gradient(w, h, &stops);
        sky.paint(0xfff6d8, |x, y| glow(x, y, 720.0, 560.0, 240.0) * 0.9);
        sky.paint(0xfffbea, |x, y| disc(x, y, 720.0, 560.0, 74.0) * 0.95);
        let specs = [
            (0x8fb3a7, 0xdbe7d4, 860.0, 120.0),
            (0x6b978d, 0xc4d9c9, 1010.0, 180.0),
            (0x4a7a74, 0xa3c4b8, 1180.0, 260.0),
            (0x2f5d5c, 0x7ca69d, 1370.0, 370.0),
            (0x1b4146, 0x4f7d79, 1610.0, 520.0),
            (0x0b242b, 0x24494a, 1900.0, 800.0),
        ];
        let row = |(i, (colour, fog, base, tall)): (usize, (u32, u32, f32, f32))| {
            let full = h + 320;
            let mut r = Rng::new(70 + i as u64);
            let shape = fractal(w + 1, 300.0, 60 + i as u64, 4, 0.5, false);
            let line: Vec<f32> = shape.iter().map(|v| base + v * (40.0 + i as f32 * 8.0)).collect();
            let mut s = Shapes::new();
            s.ground(&line, full as f32);
            let mut x = -40.0;
            while x < w as f32 + 40.0 {
                let side = (x - w as f32 / 2.0).abs() / (w as f32 / 2.0);
                let near = if i == 5 { 0.25 + 1.1 * side * side } else { 1.0 };
                let height = tall * r.range(0.55, 1.25) * near;
                s.pine(x, line[x.clamp(0.0, w as f32) as usize] + 30.0, height, height * 0.17, &mut r);
                x += tall * r.range(0.12, 0.3);
            }
            let mask = s.mask(w + 1, full);
            let mean = line.iter().sum::<f32>() / line.len() as f32;
            let strength = if i < 5 { 0.95 } else { 0.5 };
            Layer::new(w + 1, (lowest(&line) - (tall * 1.5) as i32).max(0), full as i32, |x, y| {
                let d = smooth(-tall * 0.5, tall * 0.75 + 130.0, y as f32 - mean);
                (mix(rgb(colour), rgb(fog), d * strength), mask(x, y))
            })
        };
        let trees = specs.into_iter().enumerate().map(row).collect();
        let fog = Clouds::new(2048, 81, 2.0, 3.0);
        let band = |(k, (top, a)): (i32, (i32, f32))| {
            mist(w + 600, top, 420, 0xe4eedc, |x, y| smooth(0.3, 0.78, fog.at(x, y + k * 500)) * a)
        };
        let mist = (0..).zip([(760, 0.8), (1090, 0.7), (1430, 0.55)]).map(band).collect();
        let beams = noise1(4000, 90.0, 5);
        let ray = |i: usize| {
            let (x, y) = ((i % w) as f32 - 720.0, (i / w) as f32 - 560.0);
            let (angle, far) = (y.atan2(x), x.hypot(y));
            let beam = smooth(0.05, 0.8, beams[((angle + 3.2) * 620.0) as usize]);
            beam * (-far / 900.0).exp() * smooth(60.0, 260.0, far) * smooth(-0.1, 0.5, angle)
        };
        let rays = (0..w * h).map(ray).collect();
        let mut r = Rng::new(2);
        let motes = (0..70).map(|_| std::array::from_fn(|_| r.unit())).collect();
        Self { sky, trees, mist, rays, motes }
    }
}

impl Scene for Forest {
    fn info(&self) -> Info {
        Info { name: "forest_fog", about: "pines in fog, upright", w: Self::W, h: Self::H, fps: 30, secs: 10 }
    }

    fn frame(&self, t: f32) -> Img {
        let (w, h) = (Self::W as f32, Self::H as f32);
        let u = t / 10.0;
        let rise = u * u * (3.0 - 2.0 * u) * 0.5 + u * 0.5;
        let mut img = self.sky.clone();
        for (i, row) in self.trees.iter().enumerate() {
            let k = i as f32;
            row.draw(&mut img, Self::H, 0.0, -rise * (20.0 + k * k * 9.5) + k * 6.0);
            if (1..4).contains(&i) {
                let x = 300.0 + if i == 2 { -t * 26.0 } else { t * (18.0 + k * 6.0) };
                self.mist[i - 1].draw(&mut img, Self::H, x, -rise * (25.0 + k * k * 8.0));
            }
        }
        let light = 0.26 + 0.05 * (t * 1.3).sin();
        img.paint(0xfff3cc, |x, y| self.rays[y as usize * Self::W + x as usize] * light);
        for [a, b, c, d] in &self.motes {
            let x = a * w + (t * 0.7 + d * 6.0).sin() * 30.0;
            let y = (b * h * 0.8 + 260.0 - t * (14.0 + c * 26.0)).rem_euclid(h);
            let k = 0.3 + 0.4 * (0.5 + 0.5 * (t * 2.0 + d * 20.0).sin());
            img.spot(x, y, 8, |p, px, py| mix(p, rgb(0xfff4c4), disc(px, py, x, y, 2.0 + c * 4.0) * k));
        }
        img
    }
}

/// Still water: every point shows one from above, a bit to the side.
fn reflect(img: &mut Img, top: usize, dark: u32, from: impl Fn(usize, usize) -> (i32, i32, f32)) {
    let (above, water) = img.px.split_at_mut(W * top);
    for (i, p) in water.iter_mut().enumerate() {
        let (x, y, bright) = from(i % W, i / W);
        let (x, y) = (x.clamp(0, W as i32 - 1) as usize, y.clamp(0, top as i32 - 1) as usize);
        *p = mix(rgb(dark), above[y * W + x], bright);
    }
}

/// A skyline at night over water, with lit windows and drifting lights.
struct City {
    sky: Img,
    stars: Vec<(usize, usize, f32)>,
    rows: Vec<Layer>,
    /// Lamps on the masts: which row, and where.
    lamps: Vec<(usize, f32, f32)>,
    lights: Vec<[f32; 5]>,
    ripples: Clouds,
}

impl City {
    const TOP: usize = 790;

    fn new() -> Self {
        let top = Self::TOP;
        let stops = [(0.0, 0x070a22), (0.45, 0x171a4a), (0.75, 0x4a2b6e), (0.9, 0xa03f7a), (1.0, 0xe8707a)];
        let mut sky = Img::gradient(W, top, &stops);
        let stars = sky.stars(700, 14, 470.0, 1.0);
        sky.paint(0xc9d4ff, |x, y| glow(x, y, 420.0, 190.0, 80.0) * 0.45);
        sky.paint(0xf4f1ff, |x, y| disc(x, y, 420.0, 190.0, 54.0) * (1.0 - disc(x, y, 444.0, 174.0, 50.0)));
        let mut r = Rng::new(6);
        let (wide, h) = (W + 300, 560usize);
        let mut lamps = vec![];
        let specs = [
            (0x3b2a68, 0x5b3b7c, 120.0, 330.0, 0.30),
            (0x221c4d, 0x3c2a62, 170.0, 450.0, 0.42),
            (0x0d0f2c, 0x181741, 110.0, 330.0, 0.34),
        ];
        let mut rows = vec![];
        for (k, (colour, foot, low, high, lit)) in specs.into_iter().enumerate() {
            let mut paint = Img::gradient(wide, h, &[(0.0, colour), (0.6, colour), (1.0, foot)]);
            let mut solid = vec![false; wide * h];
            let mut fill = |x0: i32, x1: i32, y0: usize, y1: usize| {
                for y in y0..y1 {
                    for x in x0.clamp(0, wide as i32)..x1.clamp(0, wide as i32) {
                        solid[y * wide + x as usize] = true;
                    }
                }
            };
            let mut x = -20;
            while x < wide as i32 {
                let bw = r.range(60.0, 150.0) as i32;
                let centre = (-((x as f32 - wide as f32 * 0.6) / 520.0).powi(2)).exp();
                let y0 = h - r.range(low, low + (high - low) * (0.35 + 0.65 * centre)) as usize;
                fill(x, x + bw, y0, h);
                if r.unit() < 0.4 {
                    fill(x + bw / 4, x + 3 * bw / 4, y0 - 26, y0);
                }
                if r.unit() < 0.3 {
                    let mast = x + bw / 2;
                    fill(mast - 1, mast + 2, y0 - 75, y0);
                    lamps.push((k, mast as f32, (top - h + y0 - 76) as f32));
                }
                let (sx, sy) = if k < 2 { (13, 17) } else { (19, 24) };
                let tint = [0xffd58a, 0xffe9bd, 0x9fe4ff, 0xffb56b][(r.unit() * 4.0) as usize];
                for wy in (y0 + 10..h - 12).step_by(sy) {
                    let floor = r.unit() < 0.12;
                    for wx in (x + 8..x + bw - 10).step_by(sx) {
                        let on = r.unit() < lit || (floor && r.unit() < 0.8);
                        if !on || wx < 0 || wx >= wide as i32 - 10 {
                            continue;
                        }
                        let v = r.range(0.55, 1.0) * if k == 0 { 0.75 } else { 1.0 };
                        for y in wy..wy + sy / 2 {
                            for x in wx as usize..wx as usize + sx / 2 {
                                let p = paint.at(x, y);
                                *p = mix(*p, rgb(tint), v);
                            }
                        }
                    }
                }
                x += bw + r.range(-8.0, 26.0) as i32;
            }
            let first = (top - h) as i32;
            rows.push(Layer::new(wide, first, top as i32, |x, y| {
                let i = (y - first) as usize * wide + x;
                (paint.px[i], if solid[i] { 1.0 } else { 0.0 })
            }));
        }
        let lights = (0..46).map(|_| std::array::from_fn(|_| r.unit())).collect();
        Self { sky, stars, rows, lamps, lights, ripples: Clouds::new(1024, 90, 1.5, 0.25) }
    }
}

impl Scene for City {
    fn info(&self) -> Info {
        Info { name: "city_night", about: "a skyline over water", w: W, h: H, fps: 30, secs: 9 }
    }

    fn frame(&self, t: f32) -> Img {
        let (top, u) = (Self::TOP, t / 9.0);
        let mut img = Img { w: W, h: H, px: self.sky.px.clone() };
        img.px.resize(W * H, [0.0; 3]);
        for &(x, y, phase) in self.stars.iter().step_by(4) {
            let p = img.at(x, y);
            *p = p.map(|v| v + (t * 3.0 + phase).sin() * 40.0);
        }
        let moved = [20.0 + u * 40.0, 30.0 + u * 90.0, 40.0 + u * 170.0];
        for (row, x) in self.rows.iter().zip(moved) {
            row.draw(&mut img, top, x, 0.0);
        }
        for &(k, x, y) in &self.lamps {
            if (t * 1.4 + x * 0.13) as i32 % 2 == 0 {
                let x = x - moved[k];
                img.spot(x, y, 6, |p, px, py| mix(p, rgb(0xff4a5e), disc(px, py, x, y, 4.0)));
            }
        }
        let deep = (H - top) as f32;
        reflect(&mut img, top, 0x06081e, |x, y| {
            let v = y as f32;
            let n = self.ripples.at(x as i32 / 2 + (t * 9.0) as i32, y as i32 * 3 + (t * 46.0) as i32);
            let wob = (n - 0.5) * (10.0 + v * 0.5);
            let up = top as i32 - 1 - (v * 1.7) as i32 + (wob * 0.7) as i32;
            (x as i32 + wob as i32, up, 0.62 - 0.4 * v / deep)
        });
        img.px[W * top..W * (top + 3)].iter_mut().for_each(|p| *p = p.map(|v| v * 0.5));
        for (i, [a, b, c, d, e]) in self.lights.iter().enumerate() {
            let r = 4.0 + c.powi(3) * 34.0;
            let x = (a * 2120.0 + t * (12.0 + d * 46.0)).rem_euclid(2120.0) - 100.0;
            let y = 620.0 + b * 450.0 - t * (6.0 + e * 14.0) + (t + e * 6.0).sin() * 8.0;
            let colour = rgb([0xffd27a, 0xff7aa8, 0x7ad4ff, 0xffffff][i % 4]);
            img.spot(x, y, r as i32 + 3, |p, px, py| {
                add(p, colour, disc(px, py, x, y, r) * (0.5 - 0.34 * c))
            });
        }
        img
    }
}

/// Northern lights over a still lake.
struct Aurora {
    sky: Img,
    stars: Vec<(usize, usize, f32)>,
    ridges: [Layer; 2],
    rays: [Vec<f32>; 3],
    ripples: Clouds,
}

/// One curtain of light.
struct Curtain {
    base: f32,
    amp: f32,
    wave: f32,
    height: f32,
    colour: u32,
    high: u32,
    speed: f32,
    rays: usize,
    strength: f32,
}

impl Aurora {
    const TOP: usize = 735;

    fn new() -> Self {
        let top = Self::TOP;
        let mut sky =
            Img::gradient(W, top, &[(0.0, 0x040817), (0.55, 0x0a1c3a), (0.85, 0x12405a), (1.0, 0x2a6a78)]);
        let stars = sky.stars(1400, 21, top as f32 - 90.0, 1.0);
        let wide = W + 300;
        let dip = |x: usize| 0.35 + 0.65 * smooth(0.0, 700.0, (x as f32 - 1100.0).abs());
        let ridge = |base: f32, amp: f32, seed| -> Vec<f32> {
            let shape = fractal(wide, 560.0, seed, 7, 0.55, true);
            shape.iter().enumerate().map(|(x, v)| base - (v * 0.5 + 0.5) * amp * dip(x)).collect()
        };
        let far = ridge(650.0, 170.0, 23);
        let snow = Clouds::new(1024, 33, 1.3, 2.5);
        let first = lowest(&far) - 2;
        let mountains = Layer::new(wide, first, top as i32, |x, y| {
            let d = y as f32 - far[x];
            let edge = d + snow.at(x as i32, y - first) * 90.0 - 40.0;
            let white =
                smooth(0.0, 3.0, d) * (1.0 - smooth(14.0, 90.0, edge)) * smooth(0.0, 60.0, 590.0 - far[x]);
            let c = hazy(0x143049, 0x2b5d70, d, 130.0, 0.8);
            (add(c, add(rgb(0x7fb6c4), rgb(0x143049), -1.0), white * 0.8), (d + 0.5).clamp(0.0, 1.0))
        });
        let near = ridge(718.0, 120.0, 27);
        let mut r = Rng::new(4);
        let mut s = Shapes::new();
        s.ground(&near, top as f32);
        for x in (0..wide).step_by(11) {
            let h = r.range(16.0, 58.0) * (0.4 + dip(x));
            s.pine(x as f32, near[x] + 6.0, h, h * 0.2, &mut r);
        }
        let trees = s.mask(wide, top);
        let shore = Layer::new(wide, lowest(&near) - 90, top as i32, |x, y| (rgb(0x061322), trees(x, y)));
        let rays = [noise1(8192, 9.0, 100), noise1(8192, 31.0, 101), noise1(8192, 17.0, 102)];
        Self { sky, stars, ridges: [mountains, shore], rays, ripples: Clouds::new(1024, 95, 1.6, 0.2) }
    }

    /// Adds the light of a curtain to `out`.
    fn hang(&self, c: &Curtain, t: f32, out: &mut [Rgb]) {
        let (low, high) = (rgb(c.colour), rgb(c.high));
        for x in 0..W {
            let v = x as f32;
            let line = c.base
                + (v / c.wave + t * c.speed).sin() * c.amp
                + (v / (c.wave * 0.37) - t * c.speed * 1.7).sin() * c.amp * 0.35;
            let i = (v + (v / 140.0 + t * 0.6).sin() * 28.0 + t * 26.0 * c.speed) as i32;
            let at = |i: i32| i.rem_euclid(8192) as usize;
            let ray =
                0.7 + 0.3 * self.rays[c.rays][at(i)] + 0.16 * self.rays[1][at(i * 2 + (t * 40.0) as i32)];
            let swell = 0.55 + 0.6 * (v / (c.wave * 0.8) + c.rays as f32 * 2.0 + t * 0.35).sin();
            let (long, strong) = (c.height * (0.6 + 0.5 * ray), ray * swell.clamp(0.05, 1.0) * c.strength);
            for y in 0..Self::TOP {
                let d = line - y as f32;
                if d < -26.0 {
                    break;
                }
                let a = smooth(-26.0, 14.0, d) * (-d.max(0.0) / long).exp() * strong;
                let p = &mut out[y * W + x];
                *p = add(*p, mix(low, high, smooth(20.0, c.height * 1.5, d)), a);
            }
        }
    }
}

impl Scene for Aurora {
    fn info(&self) -> Info {
        Info { name: "northern_lights", about: "northern lights over a lake", w: W, h: H, fps: 30, secs: 11 }
    }

    fn frame(&self, t: f32) -> Img {
        let (top, u) = (Self::TOP, t / 11.0);
        let mut img = Img { w: W, h: H, px: self.sky.px.clone() };
        img.px.resize(W * H, [0.0; 3]);
        for &(x, y, phase) in self.stars.iter().step_by(3) {
            let p = img.at(x, y);
            *p = p.map(|v| v + (t * 2.5 + phase).sin() * 35.0);
        }
        let mut light = vec![[0.0; 3]; W * top];
        let curtains = [
            (430.0, 80.0, 260.0, 170.0, 0x35f0a0, 0x7b45d8, 0.5, 0, 0.85),
            (300.0, 60.0, 190.0, 130.0, 0x2fd6c0, 0xa04fd0, -0.35, 2, 0.55),
            (540.0, 40.0, 330.0, 90.0, 0x6bffb0, 0x2a8fb0, 0.3, 1, 0.45),
        ];
        for (base, amp, wave, height, colour, high, speed, rays, strength) in curtains {
            self.hang(
                &Curtain { base, amp, wave, height, colour, high, speed, rays, strength },
                t,
                &mut light,
            );
        }
        for (p, l) in img.px.iter_mut().zip(light) {
            *p = std::array::from_fn(|c| p[c] + l[c] * (1.0 - (p[c] / 600.0).clamp(0.0, 1.0)));
        }
        self.ridges[0].draw(&mut img, top, 30.0 + u * 30.0, 0.0);
        self.ridges[1].draw(&mut img, top, 30.0 + u * 90.0, 0.0);
        let deep = (H - top) as f32;
        reflect(&mut img, top, 0x03101e, |x, y| {
            let v = y as f32;
            let n = self.ripples.at(x as i32 / 3 + (t * 6.0) as i32, y as i32 * 4 - (t * 30.0) as i32);
            let wob = (n - 0.5) * (4.0 + v * 0.16);
            (x as i32 + wob as i32, top as i32 - 1 - (v * 1.5 + wob * 2.0) as i32, 0.72 - 0.42 * v / deep)
        });
        img.px[W * top..W * (top + 2)].iter_mut().for_each(|p| *p = p.map(|v| v * 0.4));
        img
    }
}

/// Flying above a sea of clouds.
struct Sky {
    sky: Img,
    big: Clouds,
    fine: Clouds,
}

impl Sky {
    const TOP: usize = 450;

    fn new() -> Self {
        let mut sky = Img::gradient(
            W,
            Self::TOP,
            &[(0.0, 0x123a86), (0.45, 0x3f7cc4), (0.8, 0xa8cbe8), (1.0, 0xffe2c4)],
        );
        sky.paint(0xffe6bb, |x, y| glow(x, y, 520.0, 310.0, 190.0) * 0.8);
        sky.paint(0xfffaf0, |x, y| disc(x, y, 520.0, 310.0, 46.0));
        let wisps = Clouds::new(2048, 61, 1.7, 9.0);
        sky.paint(0xffffff, |x, y| {
            let band = smooth(20.0, 90.0, y) * (1.0 - smooth(150.0, 260.0, y));
            smooth(0.55, 0.9, wisps.at(x as i32, y as i32)) * band * 0.5
        });
        Self { sky, big: Clouds::new(1024, 62, 1.9, 1.0), fine: Clouds::new(1024, 63, 1.4, 1.0) }
    }
}

impl Scene for Sky {
    fn info(&self) -> Info {
        Info { name: "above_clouds", about: "flying above the clouds", w: W, h: H, fps: 30, secs: 8 }
    }

    fn frame(&self, t: f32) -> Img {
        let mut img = Img { w: W, h: H, px: self.sky.px.clone() };
        let rows = H - Self::TOP;
        for row in 0..rows {
            let r = row as f32 + 1.0;
            let far = 504_000.0 / (r + 34.0);
            let deep =
                ramp(&[(0.0, 0xb9a9c6), (0.4, 0x6f86b8), (1.0, 0x3c5690)], row as f32 / (rows - 1) as f32);
            let haze = (-r / 110.0).exp();
            for x in 0..W {
                let x = (x as f32 - W as f32 / 2.0) * far / 1200.0 + 300.0 + t * 6.0;
                let z = far + t * 46.0;
                let density = |x: f32, z: f32| {
                    self.big.between(x * 0.8, z * 0.8) + (self.fine.between(x * 2.9, z * 2.9) - 0.5) * 0.14
                };
                let d = density(x, z);
                let lit = (0.5 + (d - density(x - 9.0, z + 14.0)) * 4.2).clamp(0.0, 1.0);
                let white =
                    mix(rgb(0x8fa3cc), rgb(0xfff1e2), lit).map(|v| v + smooth(0.55, 0.85, d) * lit * 14.0);
                img.px.push(mix(mix(deep, white, smooth(0.34, 0.66, d)), rgb(0xffe0c6), haze));
            }
        }
        img
    }
}

/// Sand dunes in the evening, almost like a photo.
pub fn dunes() -> Img {
    let (w, h) = (1920, 1280);
    let stops = [(0.0, 0x2b3a74), (0.28, 0x8a6c9c), (0.45, 0xf0a27c), (0.55, 0xffd9a2), (1.0, 0xffd9a2)];
    let mut img = Img::gradient(w, h, &stops);
    img.stars(200, 40, 300.0, 0.5);
    img.paint(0xffe4b0, |x, y| glow(x, y, 480.0, 560.0, 170.0) * 0.8);
    img.paint(0xfff4d8, |x, y| disc(x, y, 480.0, 560.0, 60.0));
    let mut r = Rng::new(9);
    let grain: Vec<f32> = (0..w * h).map(|_| r.normal()).collect();
    let mut r = Rng::new(11);
    let specs = [
        (690.0, 60.0, 0xc9877c, 0x9c6172),
        (790.0, 110.0, 0xd98d68, 0x8a4a5e),
        (930.0, 170.0, 0xe89a60, 0x6e3450),
        (1150.0, 220.0, 0xc9713f, 0x421f3c),
    ];
    for (i, (base, amp, sun, shade)) in specs.into_iter().enumerate() {
        let k = i as f32;
        // the crest goes up to a top and down again, over and over
        let (mut knots, mut at) = (vec![], -200.0 - k * 90.0);
        while at < w as f32 + 400.0 {
            knots.push((at, base + r.range(-15.0, 15.0)));
            let top = at + r.range(260.0, 420.0) + k * 50.0;
            knots.push((top, base - amp * r.range(0.6, 1.1)));
            at = top + r.range(200.0, 340.0) + k * 40.0;
        }
        knots.push((at, base));
        let mut crest = vec![base; w];
        for n in knots.windows(2) {
            let ((x0, y0), (x1, y1)) = (n[0], n[1]);
            for (x, c) in crest.iter_mut().enumerate().filter(|(x, _)| (x0..x1).contains(&(*x as f32))) {
                let u = (x as f32 - x0) / (x1 - x0);
                *c =
                    if y1 < y0 { y0 + (y1 - y0) * u.powf(1.7) } else { y1 + (y0 - y1) * (1.0 - u).powf(1.7) };
            }
        }
        // the side that the sun doesn't reach
        let mut s = Shapes::new();
        for n in (1..knots.len() - 1).step_by(2) {
            let ((px, py), (tx, _)) = (knots[n], knots[n + 1]);
            let mut edge: Vec<(f32, f32)> = (px.max(0.0) as usize..(tx.max(0.0) as usize).min(w))
                .step_by(3)
                .map(|x| (x as f32, crest[x]))
                .collect();
            if edge.len() < 2 || px < 0.0 || px >= w as f32 {
                continue;
            }
            let part =
                |q: f32| (px + (tx - px) * (0.12 * q - 0.2 * (q * PI * 1.7).sin()), py + amp * 2.4 * q);
            let (end, from) = (part(1.0), edge[edge.len() - 1].1);
            edge.extend((0..30).map(|q| {
                let q = q as f32 / 29.0;
                (tx + (end.0 - tx) * q.powf(1.6), from + (end.1 - from) * q.powf(0.7))
            }));
            edge.extend((0..40).rev().map(|q| part(q as f32 / 39.0)));
            s.polygon(edge);
        }
        let shadow = s.mask(w, h);
        let ripple = fractal(w, 140.0, 7 + i as u64, 6, 0.5, false);
        for y in 0..h {
            for x in 0..w {
                let d = y as f32 - crest[x];
                if d < -0.5 {
                    continue;
                }
                let deep = smooth(0.0, amp * 2.4, d);
                let c = mix(rgb(sun), rgb(shade), deep * 0.35);
                let c = mix(c, rgb(shade), shadow(x, y as i32) * (1.0 - 0.55 * deep));
                let waves = ((y as f32 - crest[x] * 0.6) * 0.2 + ripple[x] * 6.0).sin() * 1.3 * k;
                let more = waves * smooth(8.0, 60.0, d) + grain[y * w + x] * (1.5 + k * 1.2);
                let p = img.at(x, y);
                *p = mix(*p, c.map(|v| v + more), (d + 0.5).min(1.0));
            }
        }
    }
    img
}

/// A line of text as one shape, with its middle at (x, y).
fn text(face: &Face, words: &str, size: f32, x: f32, y: f32) -> Option<Path> {
    struct Pen(PathBuilder, f32, f32, f32);
    impl OutlineBuilder for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.move_to(self.1 + x * self.3, self.2 - y * self.3);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.line_to(self.1 + x * self.3, self.2 - y * self.3);
        }
        fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
            let (s, u, v) = (self.3, self.1, self.2);
            self.0.quad_to(u + a * s, v - b * s, u + x * s, v - y * s);
        }
        fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
            let (s, u, v) = (self.3, self.1, self.2);
            self.0.cubic_to(u + a * s, v - b * s, u + c * s, v - d * s, u + x * s, v - y * s);
        }
        fn close(&mut self) {
            self.0.close();
        }
    }
    let scale = size / f32::from(face.units_per_em());
    let glyphs: Vec<GlyphId> = words.chars().filter_map(|c| face.glyph_index(c)).collect();
    let wide = |g: GlyphId| f32::from(face.glyph_hor_advance(g).unwrap_or(0)) * scale;
    let start = x - glyphs.iter().map(|&g| wide(g)).sum::<f32>() / 2.0;
    let capital = f32::from(face.capital_height().unwrap_or(700)) * scale;
    let mut pen = Pen(PathBuilder::new(), start, y + capital / 2.0, scale);
    for g in glyphs {
        face.outline_glyph(g, &mut pen);
        pen.1 += wide(g);
    }
    pen.0.finish()
}

/// A round sticker, transparent around it.
pub fn logo() -> Pixmap {
    let mut to = Pixmap::new(800, 800).expect("a size above zero");
    let mut inside = Mask::new(800, 800).expect("a size above zero");
    let circle = |x, y, r| PathBuilder::from_circle(x, y, r).expect("a circle");
    inside.fill_path(&circle(400.0, 400.0, 330.0), FillRule::Winding, true, Transform::identity());
    let mut fill = |path: &Path, colour: u32, clip: bool| {
        let [r, g, b] = rgb(colour).map(|v| v as u8);
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        paint.set_color(Color::from_rgba8(r, g, b, 255));
        to.fill_path(path, &paint, FillRule::Winding, Transform::identity(), clip.then_some(&inside));
    };
    let polygon = |points: &[(f32, f32)]| {
        let mut b = PathBuilder::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
        }
        b.close();
        b.finish().expect("a shape")
    };
    let band = |y0, y1| PathBuilder::from_rect(Rect::from_ltrb(0.0, y0, 800.0, y1).expect("a rectangle"));
    fill(&circle(400.0, 400.0, 390.0), 0xffffff, false);
    fill(&circle(400.0, 400.0, 366.0), 0x20244f, false);
    fill(&band(0.0, 471.0), 0xf58a6b, true);
    fill(&circle(500.0, 240.0, 70.0), 0xffe3a3, true);
    fill(&polygon(&[(40.0, 520.0), (290.0, 220.0), (540.0, 520.0)]), 0x6c5084, true);
    let snow =
        [(248.0, 270.0), (290.0, 220.0), (334.0, 273.0), (306.0, 262.0), (288.0, 286.0), (270.0, 262.0)];
    fill(&polygon(&snow), 0xfff1e2, true);
    fill(&polygon(&[(260.0, 520.0), (520.0, 300.0), (800.0, 520.0)]), 0x3c3170, true);
    fill(&band(470.0, 800.0), 0x20244f, true);
    let font = include_bytes!("../../../../assets/fonts/Montserrat-SemiBold.ttf");
    let face = Face::parse(font, 0).expect("the font of the captions");
    for (words, size, y, colour) in
        [("WANDER", 100.0, 560.0, 0xffffff), ("TRAVEL DIARY", 36.0, 646.0, 0xffd29a)]
    {
        if let Some(p) = text(&face, words, size, 400.0, y) {
            fill(&p, colour, false);
        }
    }
    to
}
