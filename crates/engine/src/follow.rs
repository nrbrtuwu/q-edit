//! Following something through a video: where it moves, how it grows and turns, for masks and for texts that are to stay on it.
//!
//! Small pieces of the picture are found again from frame to frame, and then once more with the picture in which following
//! began, so that small mistakes don't add up. What most of the pieces agree on is how the thing moved.
mod flow;

use anyhow::{Result, bail};
use flow::{Gray, Levels, corners, find};
use qedit_core::{Fps, Media, Time, bounds, inside};
use qedit_media::{Frame, FrameSpec, FrameStream, Layout};

pub type Pt = (f64, f64);

/// What to follow. Places are shares of the picture's size, counted from its middle, y down.
#[derive(Clone, Debug)]
pub struct Follow {
    pub media: Media,
    /// Times in the file. The end may be before the start: then it is followed backwards.
    pub from: Time,
    pub to: Time,
    /// The polygon that has the thing in it at `from`.
    pub area: Vec<Pt>,
    /// The point whose way is wanted.
    pub center: Pt,
    /// Points that shall each move with what is near them.
    pub points: Vec<Pt>,
}

/// Where the thing is in one picture of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Followed {
    /// Time in the file.
    pub t: Time,
    pub center: Pt,
    /// How much larger than at the beginning.
    pub zoom: f64,
    /// Degrees it turned since then, clockwise.
    pub turn: f64,
    pub points: Vec<Pt>,
}

/// Why it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    Stopped,
    /// It can't be recognised any more: something is in front of it, or another scene begins.
    Lost,
    /// It went out of the picture.
    Left,
}

/// Turned and grown by (a, b), then moved: x' = a x - b y + dx.
#[derive(Clone, Copy, Debug)]
struct Way {
    a: f64,
    b: f64,
    x: f64,
    y: f64,
}

impl Way {
    const NONE: Way = Way { a: 1.0, b: 0.0, x: 0.0, y: 0.0 };
    fn go(&self, p: Pt) -> Pt {
        (self.a * p.0 - self.b * p.1 + self.x, self.b * p.0 + self.a * p.1 + self.y)
    }
    fn then(&self, o: &Way) -> Way {
        let (x, y) = o.go((self.x, self.y));
        Way { a: o.a * self.a - o.b * self.b, b: o.a * self.b + o.b * self.a, x, y }
    }
    fn zoom(&self) -> f64 {
        self.a.hypot(self.b)
    }
    fn turn(&self) -> f64 {
        self.b.atan2(self.a).to_degrees()
    }
    fn matrix(&self) -> [f64; 4] {
        [self.a, -self.b, self.b, self.a]
    }
    /// The one that fits these pairs best.
    fn fit(pairs: &[(Pt, Pt)]) -> Option<Way> {
        let n = pairs.len() as f64;
        let sum = pairs.iter().fold([0.0; 4], |s, (p, q)| [s[0] + p.0, s[1] + p.1, s[2] + q.0, s[3] + q.1]);
        let (mp, mq) = ((sum[0] / n, sum[1] / n), (sum[2] / n, sum[3] / n));
        let (mut a, mut b, mut d) = (0.0, 0.0, 0.0);
        for (p, q) in pairs {
            let (p, q) = ((p.0 - mp.0, p.1 - mp.1), (q.0 - mq.0, q.1 - mq.1));
            a += p.0 * q.0 + p.1 * q.1;
            b += p.0 * q.1 - p.1 * q.0;
            d += p.0 * p.0 + p.1 * p.1;
        }
        if pairs.is_empty() || d < 1e-6 {
            return None;
        }
        let w = Way { a: a / d, b: b / d, x: 0.0, y: 0.0 };
        let m = w.go(mp);
        Some(Way { x: mq.0 - m.0, y: mq.1 - m.1, ..w })
    }
    /// The one most pairs agree on within `near` pixels, and which do.
    fn agreed(pairs: &[(Pt, Pt)], near: f64) -> Option<(Way, Vec<bool>)> {
        let off = |w: &Way, (p, q): &(Pt, Pt)| {
            let g = w.go(*p);
            (g.0 - q.0).hypot(g.1 - q.1)
        };
        let cost = |w: &Way| pairs.iter().map(|x| off(w, x).min(near)).sum::<f64>();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut pick = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut best: Option<(f64, Way)> = None;
        for _ in 0..120 {
            let (i, j) = (pick(pairs.len().max(1)), pick(pairs.len().max(1)));
            if i == j {
                continue;
            }
            let Some(w) = Way::fit(&[pairs[i], pairs[j]]) else { continue };
            let c = cost(&w);
            if best.is_none_or(|b| c < b.0) {
                best = Some((c, w));
            }
        }
        let mut w = best?.1;
        let mut good = vec![];
        for _ in 0..3 {
            good = pairs.iter().map(|x| off(&w, x) < near).collect();
            let kept: Vec<_> = pairs.iter().zip(&good).filter(|x| *x.1).map(|x| *x.0).collect();
            w = Way::fit(&kept)?;
        }
        Some((w, good))
    }
}

/// Follows an area from picture to picture. Everything in pixels of these pictures.
struct Tracker {
    /// The picture that pieces are compared with, and the way from the first picture to it.
    first: Levels,
    to_first: Way,
    before: Levels,
    /// Places in `first` and where they were in the last picture.
    spots: Vec<(Pt, Pt)>,
    began_with: usize,
    /// The area and the points in `first`.
    area: Vec<Pt>,
    points: Vec<Pt>,
    /// The way from `first` to the last picture.
    way: Way,
    /// The thing may bend, so its pieces needn't agree as well.
    loose: bool,
}

/// Places that are followed at the same time.
const SPOTS: usize = 160;

impl Tracker {
    fn new(first: Gray, area: Vec<Pt>, points: Vec<Pt>) -> Option<Tracker> {
        let first = Levels::new(first);
        let spots = Tracker::spots(&first, &area);
        (spots.len() >= 4).then(|| Tracker {
            before: Levels(vec![]),
            to_first: Way::NONE,
            began_with: spots.len(),
            loose: !points.is_empty(),
            first,
            spots,
            area,
            points,
            way: Way::NONE,
        })
    }
    fn spots(g: &Levels, area: &[Pt]) -> Vec<(Pt, Pt)> {
        corners(&g.0[0], bounds(area), SPOTS, |p| inside(area, p)).into_iter().map(|p| (p, p)).collect()
    }
    /// The next picture. The way from the first picture to it, and where the points are now.
    fn next(&mut self, g: Gray) -> Result<(Way, Vec<Pt>), End> {
        let now = Levels::new(g);
        let before = if self.before.0.is_empty() { &self.first } else { &self.before };
        let long = now.size().0.max(now.size().1);
        let one = Way::NONE.matrix();
        let mut found: Vec<(Pt, Pt)> = vec![];
        let mut steps: Vec<(Pt, Pt)> = vec![];
        for (from, last) in &self.spots {
            let Some((q, alike)) = find(before, &now, *last, *last, one, 4) else { continue };
            // the same way back has to end where it began
            let back = find(&now, before, q, q, one, 4);
            if alike > 0.6 && back.is_some_and(|(p, _)| (p.0 - last.0).hypot(p.1 - last.1) < 0.7) {
                found.push((*from, q));
                steps.push((*last, q));
            }
        }
        let tight = 1.5 * (long / 900.0).max(0.6);
        // what bends may be far from the common way after a while, but not from one picture to the next
        let near = if self.loose { (wide(&self.area) * 0.15).max(2.0 * tight) } else { tight };
        let enough = |n: usize, of: usize| n >= 4 && n * 5 >= of;
        if !enough(found.len(), self.spots.len()) {
            return Err(self.why(&now));
        }
        let Some((rough, mut good)) = Way::agreed(&found, near) else { return Err(self.why(&now)) };
        if self.loose {
            let Some((_, even)) = Way::agreed(&steps, 2.0 * tight) else { return Err(self.why(&now)) };
            good.iter_mut().zip(even).for_each(|(a, b)| *a &= b);
        }
        let mut kept: Vec<_> = found.iter().zip(&good).filter(|x| *x.1).map(|x| *x.0).collect();
        if !enough(kept.len(), self.spots.len()) {
            return Err(self.why(&now));
        }
        // once more against the first picture, so that nothing drifts away
        let mut exact = 0;
        for (from, q) in &mut kept {
            let guess = if self.loose { *q } else { rough.go(*from) };
            if let Some((p, alike)) = find(&self.first, &now, *from, guess, rough.matrix(), 0)
                && alike > 0.75
                && (p.0 - guess.0).hypot(p.1 - guess.1) < 2.0 * tight
            {
                *q = p;
                exact += 1;
            }
        }
        let Some((way, _)) = Way::agreed(&kept, near) else { return Err(self.why(&now)) };
        let change = way.zoom() / self.way.zoom();
        let turned = (way.turn() - self.way.turn() + 540.0).rem_euclid(360.0) - 180.0;
        if !(0.75..1.33).contains(&change) || turned.abs() > 35.0 {
            return Err(self.why(&now));
        }
        self.way = way;
        // points bend with what is around them
        let points: Vec<Pt> = self.points.iter().map(|p| bent(*p, &kept, &way, &self.area)).collect();
        let out = (self.to_first.then(&way), points.clone());
        self.spots = kept;
        let worn = self.spots.len() * 2 < self.began_with || exact * 2 < self.spots.len();
        if worn || !(0.7..1.4).contains(&way.zoom()) {
            // from here on it is compared with this picture
            let area: Vec<Pt> = self.area.iter().map(|p| way.go(*p)).collect();
            let fresh = Tracker::spots(&now, &area);
            if fresh.len() >= self.spots.len().max(4) {
                self.to_first = out.0;
                (self.area, self.points, self.way) = (area, points, Way::NONE);
                (self.began_with, self.spots) = (fresh.len(), fresh);
                self.first = now;
                self.before = Levels(vec![]);
                return Ok(out);
            }
        }
        self.before = now;
        Ok(out)
    }
    /// Out of the picture, or gone within it?
    fn why(&self, now: &Levels) -> End {
        let (w, h) = now.size();
        let [l, t, r, b] = bounds(&self.area.iter().map(|p| self.way.go(*p)).collect::<Vec<_>>());
        let seen = (r.min(w) - l.max(0.0)).max(0.0) * (b.min(h) - t.max(0.0)).max(0.0);
        if seen < 0.35 * (r - l) * (b - t) { End::Left } else { End::Lost }
    }
}

/// The longer side of an area.
fn wide(area: &[Pt]) -> f64 {
    let [l, t, r, b] = bounds(area);
    (r - l).max(b - t)
}

/// Where a point goes: the way of everything, and what the places near it did besides.
fn bent(p: Pt, spots: &[(Pt, Pt)], way: &Way, area: &[Pt]) -> Pt {
    let wide = (wide(area) * 0.12).max(4.0);
    let (mut sum, mut x, mut y) = (0.05, 0.0, 0.0);
    for (from, q) in spots {
        let d = ((from.0 - p.0).powi(2) + (from.1 - p.1).powi(2)) / (2.0 * wide * wide);
        let k = (-d).exp();
        let g = way.go(*from);
        sum += k;
        x += k * (q.0 - g.0);
        y += k * (q.1 - g.1);
    }
    let g = way.go(p);
    (g.0 + x / sum, g.1 + y / sum)
}

fn gray(f: &Frame) -> Gray {
    let (w, h) = (f.width as usize, f.height as usize);
    let px = match f.layout {
        Layout::Yuv420 => f.data[..w * h].iter().map(|v| *v as f32).collect(),
        _ => f
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 0.21 * p[0] as f32 + 0.72 * p[1] as f32 + 0.07 * p[2] as f32)
            .collect(),
    };
    Gray { w, h, px }
}

/// How large the pictures have to be: small, but so that the thing has some detail.
fn picture_size(f: &Follow) -> (u32, u32) {
    let (w, h) = (f.media.info.width.max(16) as f64, f.media.info.height.max(16) as f64);
    let [l, t, r, b] = bounds(&f.area);
    let thing = ((r - l) * w * (b - t) * h).max(1.0).sqrt();
    let k = (410_000.0 / (w * h)).sqrt().max(150.0 / thing).min((2_100_000.0 / (w * h)).sqrt()).min(1.0);
    let even = |v: f64| ((v * k / 2.0).round() as u32 * 2).max(16);
    (even(w), even(h))
}

/// Follows until the end, until it is lost or until `go_on` says no; that gets the share that is done and the newest place.
/// The first place is where it began. An error if the file can't be read or there is nothing to hold on to.
pub fn follow(f: &Follow, mut go_on: impl FnMut(f32, &Followed) -> bool) -> Result<(Vec<Followed>, End)> {
    let usual = f.media.info.fps.unwrap_or(Fps::new(30, 1));
    let fps = if usual.as_f64() > 61.0 { Fps::new(60, 1) } else { usual };
    let (w, h) = picture_size(f);
    let mut spec = FrameSpec::of(&f.media, false, f.from, fps, (w, h));
    spec.reversed = f.to < f.from;
    let long = (f.to - f.from).abs();
    let count = long.0 / fps.frame_dur().0.max(1);
    let mut stream = FrameStream::open(&spec)?;
    let mut read = || match stream.next() {
        Some(p) => Ok(p),
        None => bail!("{}", stream.error().unwrap_or("the video can't be read")),
    };
    let first = read()?;
    let (fw, fh) = (first.width as f64, first.height as f64);
    let px = |p: Pt| ((p.0 + 0.5) * fw - 0.5, (p.1 + 0.5) * fh - 0.5);
    let share = |p: Pt| ((p.0 + 0.5) / fw - 0.5, (p.1 + 0.5) / fh - 0.5);
    let all = |v: &[Pt]| v.iter().map(|p| px(*p)).collect::<Vec<_>>();
    let mut out =
        vec![Followed { t: f.from, center: f.center, zoom: 1.0, turn: 0.0, points: f.points.clone() }];
    let Some(mut tracker) = Tracker::new(gray(&first), all(&f.area), all(&f.points)) else {
        bail!(
            "There is too little to hold on to in there. Make the mask larger, or begin at another picture."
        )
    };
    let mut last = first;
    for n in 1..=count {
        let picture = read()?;
        let t = spec.time(n);
        let mut now = Followed { t, ..out[out.len() - 1].clone() };
        // the same picture again moved nothing
        if !std::sync::Arc::ptr_eq(&picture, &last) {
            match tracker.next(gray(&picture)) {
                Ok((way, points)) => {
                    let turn = way.turn();
                    now.center = share(way.go(px(f.center)));
                    now.zoom = way.zoom();
                    // past half a turn it goes on
                    now.turn = turn + ((now.turn - turn) / 360.0).round() * 360.0;
                    now.points = points.into_iter().map(share).collect();
                }
                Err(why) => return Ok((out, why)),
            }
            last = picture;
        }
        out.push(now);
        if !go_on(n as f32 / count as f32, &out[out.len() - 1]) {
            return Ok((out, End::Stopped));
        }
    }
    Ok((out, End::Done))
}

#[cfg(test)]
mod tests;
