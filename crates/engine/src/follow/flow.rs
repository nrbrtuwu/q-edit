//! Finding small pieces of one picture again in another one: the method of Lucas and Kanade on pictures of falling size.

pub type Pt = (f64, f64);

/// Half the side of the square around a point that is compared.
const REACH: i32 = 7;
const SIDE: usize = (2 * REACH + 1) as usize;
const CELLS: usize = SIDE * SIDE;

/// Brightness, 0..255.
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<f32>,
}

impl Gray {
    fn at(&self, x: i32, y: i32) -> f32 {
        let x = x.clamp(0, self.w as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        self.px[y * self.w + x]
    }
    /// Between the pixels.
    fn get(&self, x: f64, y: f64) -> f32 {
        let (fx, fy) = (x.floor(), y.floor());
        let (ax, ay) = ((x - fx) as f32, (y - fy) as f32);
        let (x, y) = (fx as i32, fy as i32);
        if x >= 0 && y >= 0 && x + 1 < self.w as i32 && y + 1 < self.h as i32 {
            let i = y as usize * self.w + x as usize;
            let (a, b) = (&self.px[i..i + 2], &self.px[i + self.w..i + self.w + 2]);
            let (top, low) = (a[0] + (a[1] - a[0]) * ax, b[0] + (b[1] - b[0]) * ax);
            return top + (low - top) * ay;
        }
        let row = |y| self.at(x, y) + (self.at(x + 1, y) - self.at(x, y)) * ax;
        row(y) + (row(y + 1) - row(y)) * ay
    }
    /// Half as large; every pixel from the 4 x 4 around it, so that nothing flickers.
    fn half(&self) -> Gray {
        let (w, h) = (self.w / 2, self.h / 2);
        const K: [f32; 4] = [0.125, 0.375, 0.375, 0.125];
        let mut rows = vec![0f32; w * self.h];
        for y in 0..self.h {
            for x in 0..w {
                let sum = |(i, k): (usize, &f32)| self.at(2 * x as i32 + i as i32 - 1, y as i32) * k;
                rows[y * w + x] = K.iter().enumerate().map(sum).sum();
            }
        }
        let mut px = vec![0f32; w * h];
        for y in 0..h {
            for (i, k) in K.iter().enumerate() {
                let from = (2 * y + i).saturating_sub(1).min(self.h - 1);
                for x in 0..w {
                    px[y * w + x] += rows[from * w + x] * k;
                }
            }
        }
        Gray { w, h, px }
    }
}

/// A picture and smaller ones of it.
pub struct Levels(pub Vec<Gray>);

impl Levels {
    pub fn new(g: Gray) -> Levels {
        let mut all = vec![g];
        while all.len() < 5 && all[all.len() - 1].w.min(all[all.len() - 1].h) >= 48 {
            all.push(all[all.len() - 1].half());
        }
        Levels(all)
    }
    pub fn size(&self) -> Pt {
        (self.0[0].w as f64, self.0[0].h as f64)
    }
}

/// Where the piece of `a` around `p` is in `b`, looking around `guess` first, and how alike the two are (1 = the same). `m`:
/// how the picture was turned and grown in between. Starts `levels` steps down, where far ways are short.
pub fn find(a: &Levels, b: &Levels, p: Pt, guess: Pt, m: [f64; 4], levels: usize) -> Option<(Pt, f64)> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.is_nan() || det.abs() <= 1e-3 {
        return None;
    }
    // from an offset in b to the one in a
    let back = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
    let top = levels.min(a.0.len().min(b.0.len()) - 1);
    let mut at = guess;
    let mut alike = 0.0;
    for level in (0..=top).rev() {
        let k = 0.5f64.powi(level as i32);
        let (ga, gb) = (&a.0[level], &b.0[level]);
        // the middle of the first pixel is 0, 0 at every size
        let down = |p: Pt| ((p.0 + 0.5) * k - 0.5, (p.1 + 0.5) * k - 0.5);
        let (pa, mut q) = (down(p), down(at));
        let (mut t, mut gx, mut gy) = ([0f32; CELLS], [0f32; CELLS], [0f32; CELLS]);
        let (mut xx, mut xy, mut yy, mut mean) = (0f32, 0f32, 0f32, 0f32);
        let mut i = 0;
        for y in -REACH..=REACH {
            for x in -REACH..=REACH {
                let (x, y) = (x as f64, y as f64);
                let from = |x: f64, y: f64| {
                    ga.get(pa.0 + back[0] * x + back[1] * y, pa.1 + back[2] * x + back[3] * y)
                };
                t[i] = from(x, y);
                gx[i] = (from(x + 1.0, y) - from(x - 1.0, y)) * 0.5;
                gy[i] = (from(x, y + 1.0) - from(x, y - 1.0)) * 0.5;
                xx += gx[i] * gx[i];
                xy += gx[i] * gy[i];
                yy += gy[i] * gy[i];
                mean += t[i];
                i += 1;
            }
        }
        mean /= CELLS as f32;
        t.iter_mut().for_each(|v| *v -= mean);
        let d = xx * yy - xy * xy;
        // too plain at this size: the next one may show more
        if d < 1e-2 * CELLS as f32 {
            if level == 0 {
                return None;
            }
            continue;
        }
        let mut now = [0f32; CELLS];
        for _ in 0..12 {
            let mut i = 0;
            for y in -REACH..=REACH {
                for x in -REACH..=REACH {
                    now[i] = gb.get(q.0 + x as f64, q.1 + y as f64);
                    i += 1;
                }
            }
            // another light doesn't matter
            let mid = now.iter().sum::<f32>() / CELLS as f32;
            let (mut ex, mut ey) = (0f32, 0f32);
            for i in 0..CELLS {
                let off = now[i] - mid - t[i];
                ex += off * gx[i];
                ey += off * gy[i];
            }
            let step = ((yy * ex - xy * ey) / d, (xx * ey - xy * ex) / d);
            q = (q.0 - step.0 as f64, q.1 - step.1 as f64);
            let far = (q.0 - down(guess).0).hypot(q.1 - down(guess).1);
            if !far.is_finite() || far > gb.w.max(gb.h) as f64 / 3.0 {
                return None;
            }
            if step.0.hypot(step.1) < 0.01 {
                break;
            }
        }
        at = ((q.0 + 0.5) / k - 0.5, (q.1 + 0.5) / k - 0.5);
        if level == 0 {
            let mid = now.iter().sum::<f32>() / CELLS as f32;
            let (mut ab, mut aa, mut bb) = (0f32, 0f32, 0f32);
            for i in 0..CELLS {
                let v = now[i] - mid;
                ab += v * t[i];
                aa += t[i] * t[i];
                bb += v * v;
            }
            alike = (ab / (aa * bb).sqrt().max(1e-3)) as f64;
        }
    }
    let (w, h) = b.size();
    let edge = REACH as f64 / 2.0;
    (at.0 > edge && at.1 > edge && at.0 < w - edge && at.1 < h - edge).then_some((at, alike))
}

/// Places in a part of the picture that are easy to find again: corners and spots, spread evenly.
pub fn corners(g: &Gray, [l, t, r, b]: [f64; 4], most: usize, inside: impl Fn(Pt) -> bool) -> Vec<Pt> {
    let edge = REACH as usize / 2 + 2;
    let lim = |v: f64, n: usize| (v.max(0.0) as usize).clamp(edge, n.saturating_sub(edge + 1).max(edge));
    let (l, r, t, b) = (lim(l, g.w), lim(r, g.w), lim(t, g.h), lim(b, g.h));
    if r <= l || b <= t {
        return vec![];
    }
    let cell = (((r - l) * (b - t)) as f64 / most as f64).sqrt().max(4.0) as usize;
    let strength = |x: usize, y: usize| {
        let (mut xx, mut xy, mut yy) = (0f32, 0f32, 0f32);
        for j in -3i32..=3 {
            for i in -3i32..=3 {
                let (x, y) = (x as i32 + i, y as i32 + j);
                let gx = (g.at(x + 1, y) - g.at(x - 1, y)) * 0.5;
                let gy = (g.at(x, y + 1) - g.at(x, y - 1)) * 0.5;
                xx += gx * gx;
                xy += gx * gy;
                yy += gy * gy;
            }
        }
        // how much it changes in the direction in which it changes least
        ((xx + yy) - ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt()) / 2.0
    };
    let mut all: Vec<(f32, Pt)> = vec![];
    for y0 in (t..=b).step_by(cell) {
        for x0 in (l..=r).step_by(cell) {
            let mut best = (0f32, (0.0, 0.0));
            for y in (y0..(y0 + cell).min(b + 1)).step_by(2) {
                for x in (x0..(x0 + cell).min(r + 1)).step_by(2) {
                    let p = (x as f64, y as f64);
                    let s = if inside(p) { strength(x, y) } else { 0.0 };
                    if s > best.0 {
                        best = (s, p);
                    }
                }
            }
            all.push(best);
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let least = (all.first().map_or(0.0, |a| a.0) * 0.005).max(30.0);
    all.into_iter().filter(|a| a.0 > least).map(|a| a.1).collect()
}
