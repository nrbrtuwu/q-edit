//! Sound of clips whose speed changes on the way: played faster and slower with the pitch kept, or like a tape.
use crate::RATE;
use qedit_core::{Clip, TICKS, Time, Warp};
use qedit_media::Sound;
use std::f64::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

type Frame = [f32; 2];

/// Ticks in a sample.
const TICK: f64 = TICKS as f64 / RATE as f64;
/// Half a grain, and how far a grain may move to fit onto the one before it.
const HOP: i64 = 1024;
const SEEK: i64 = 600;
const GRAIN: usize = 2 * HOP as usize;
/// Every so many samples are compared at first.
const COARSE: usize = 8;

/// Which sample of its source a clip plays when.
#[derive(Clone, PartialEq)]
pub(crate) struct Path {
    base: f64,
    step: f64,
    curve: Option<Curve>,
}

#[derive(Clone, PartialEq)]
struct Curve {
    warp: Warp,
    /// Tick of the curve at the clip's start.
    from: f64,
    back: bool,
    /// Counted from the source's end, which is here.
    end: Option<f64>,
}

impl Path {
    /// With `end` the sound is one that already runs backwards, from there on.
    pub fn new(clip: &Clip, end: Option<Time>) -> Path {
        let speed = if clip.speed > 0.0 { clip.speed } else { 1.0 };
        let curve = (!clip.ramp.is_empty()).then(|| {
            let warp = Warp::new(&clip.ramp, speed);
            let from =
                warp.timeline(clip.offset.0 as f64) + if clip.reversed { clip.dur.0 as f64 } else { 0.0 };
            Curve { warp, from, back: clip.reversed, end: end.map(|t| t.0 as f64) }
        });
        Path {
            base: clip.source_time(clip.start).secs() * RATE as f64,
            step: if clip.reversed { -speed } else { speed },
            curve,
        }
    }
    /// The sample of the source `i` samples after the clip's start.
    pub fn at(&self, i: f64) -> f64 {
        let Some(c) = &self.curve else { return self.base + i * self.step };
        let s = c.warp.source(c.from + if c.back { -i * TICK } else { i * TICK });
        c.end.map_or(s, |end| end - s) / TICK
    }
    pub fn forwards(&self) -> bool {
        self.step > 0.0
    }
    /// The most samples it goes on per sample.
    pub fn fastest(&self) -> f64 {
        let ramp = self.curve.iter().flat_map(|c| c.warp.pieces()).map(|p| p.v).fold(0.0, f64::max);
        if self.curve.is_some() { ramp } else { self.step.abs() }
    }
}

/// The sound of a file along a curve. Fills in what it is asked for in order; after a jump it finds its way again within a
/// few grains.
#[derive(Clone)]
pub(crate) struct Stretch {
    sound: Arc<dyn Sound>,
    pub path: Path,
    keep_pitch: bool,
    /// The grains that are heard now: number, first sample in the source, and the grain itself.
    grains: [(i64, i64, Vec<Frame>); 2],
    /// What is searched for a grain, and what it should go on like.
    field: Vec<Frame>,
    like: Vec<Frame>,
}

impl Stretch {
    pub fn new(sound: Arc<dyn Sound>, path: Path, keep_pitch: bool, chunk: usize) -> Stretch {
        let grain = || (i64::MIN, 0, vec![[0.0; 2]; GRAIN]);
        let tape = (chunk as f64 * path.fastest()) as usize + 4 * TAPS as usize * WIDEST as usize;
        let field = if keep_pitch { (HOP + 2 * SEEK) as usize } else { tape };
        Stretch {
            sound,
            path,
            keep_pitch,
            grains: [grain(), grain()],
            field: vec![[0.0; 2]; field],
            like: vec![[0.0; 2]; HOP as usize],
        }
    }

    /// Takes over the grains from before an edit, if they still fit.
    pub fn inherit(&mut self, old: &Stretch) {
        if self.path == old.path && self.keep_pitch == old.keep_pitch {
            self.grains = old.grains.clone();
        }
    }

    /// Waits until what is heard until `to` samples after the clip's start is decoded.
    pub fn wait(&self, to: i64) {
        self.sound.wait(self.path.at(to as f64 + GRAIN as f64) as i64 + SEEK + HOP);
    }

    /// The samples from `into` after the clip's start on. False if something wasn't decoded yet.
    pub fn read(&mut self, into: i64, out: &mut [Frame]) -> bool {
        if !self.keep_pitch {
            return self.tape(into, out);
        }
        let mut ready = true;
        for (i, o) in out.iter_mut().enumerate() {
            let n = into + i as i64;
            // grain g is coming in, the one before is going out
            let g = n.div_euclid(HOP);
            if self.grains[slot(g)].0 != g {
                if self.grains[slot(g - 1)].0 != g - 1 {
                    ready &= self.cut(g - 1, None);
                }
                let last = self.grains[slot(g - 1)].1;
                ready &= self.cut(g, Some(last + HOP));
            }
            let x = n - g * HOP;
            let (a, b) =
                (&self.grains[slot(g - 1)].2[(x + HOP) as usize], &self.grains[slot(g)].2[x as usize]);
            let w = (0.5 - 0.5 * (PI * (x as f64 + 0.5) / HOP as f64).cos()) as f32;
            *o = [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w];
        }
        ready
    }

    /// Cuts grain g out of the source so that its middle is on time, moved a little to where it goes on like the source
    /// from `like` on does.
    fn cut(&mut self, g: i64, like: Option<i64>) -> bool {
        let on_time = self.path.at(((g + 1) * HOP) as f64).round() as i64 - HOP;
        let mut ready = true;
        let mut from = on_time;
        if let Some(l) = like.filter(|l| *l != on_time) {
            let way = self.path.at(((g + 1) * HOP) as f64) - self.path.at((g * HOP) as f64);
            if (l - on_time).abs() <= SEEK && (way - HOP as f64).abs() < 0.5 {
                // at normal speed it simply goes on
                from = l;
            } else {
                ready &= self.sound.read(l, &mut self.like);
                ready &= self.sound.read(on_time - SEEK, &mut self.field);
                from = on_time - SEEK + best(&self.like, &self.field) as i64;
            }
        }
        let grain = &mut self.grains[slot(g)];
        (grain.0, grain.1) = (g, from);
        self.sound.read(from, &mut grain.2) && ready
    }

    /// Faster is higher: the source is read between its samples, and what would be too high to hear is left out first.
    fn tape(&mut self, into: i64, out: &mut [Frame]) -> bool {
        let table = sinc();
        let edge = (TAPS * WIDEST) as i64 + 1;
        let (a, b) = (self.path.at(into as f64), self.path.at((into + out.len() as i64) as f64));
        let from = a.floor() as i64 - edge;
        let len = ((b.ceil() as i64 + edge - from) as usize).min(self.field.len());
        let ready = self.sound.read(from, &mut self.field[..len]);
        let mut pos = a;
        for (i, o) in out.iter_mut().enumerate() {
            let next = self.path.at((into + i as i64 + 1) as f64);
            // so much narrower is the band that can be heard, and wider the filter
            let k = (next - pos).clamp(1.0, WIDEST as f64);
            let p = pos - from as f64;
            let (lo, hi) =
                ((p - TAPS as f64 * k).ceil().max(0.0) as usize, (p + TAPS as f64 * k).floor() as usize);
            let (mut sum, mut all) = ([0.0f32; 2], 0.0f32);
            for (j, s) in self.field[..len].iter().enumerate().take(hi + 1).skip(lo) {
                let w = table[((j as f64 - p).abs() / k * FINE as f64) as usize];
                sum = [sum[0] + s[0] * w, sum[1] + s[1] * w];
                all += w;
            }
            *o = if all.abs() > 1e-3 { sum.map(|s| s / all) } else { [0.0; 2] };
            pos = next;
        }
        ready
    }
}

fn slot(g: i64) -> usize {
    g.rem_euclid(2) as usize
}

/// Zero crossings of the filter to each side, how much wider it gets at most, and steps of its table between two of them.
const TAPS: i64 = 12;
const WIDEST: i64 = 8;
const FINE: usize = 256;

fn sinc() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let n = TAPS as usize * FINE;
        let at = |i: usize| {
            let x = i as f64 / FINE as f64;
            let window = 0.42 + 0.5 * (PI * x / TAPS as f64).cos() + 0.08 * (TAU * x / TAPS as f64).cos();
            (if i == 0 { 1.0 } else { (PI * x).sin() / (PI * x) } * window) as f32
        };
        (0..n).map(at).chain([0.0; 2]).collect()
    })
}

/// Where in `field` the sound is most like `like`.
fn best(like: &[Frame], field: &[Frame]) -> usize {
    let score = |at: usize, step: usize| {
        let (mut dot, mut power) = (0.0f32, 1e-6f32);
        for (a, b) in like.iter().step_by(step).zip(field[at..].iter().step_by(step)) {
            let (x, y) = (a[0] + a[1], b[0] + b[1]);
            dot += x * y;
            power += y * y;
        }
        dot / power.sqrt()
    };
    let last = field.len() - like.len();
    let top = |all: &mut dyn Iterator<Item = usize>, step: usize| {
        // of equals the one in the middle: on time
        let far = |i: usize| i.abs_diff(last / 2);
        all.map(|i| (score(i, step), i))
            .reduce(|a, b| if b.0 > a.0 || b.0 == a.0 && far(b.1) < far(a.1) { b } else { a })
            .map_or(last / 2, |x| x.1)
    };
    let near = top(&mut (0..=last).step_by(COARSE), COARSE);
    top(&mut (near.saturating_sub(COARSE)..=(near + COARSE).min(last)), 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::{ClipId, Glide, MediaId, Source, SpeedPoint};

    /// A tone whose loudness says where in the source it is.
    struct Tone(f64);
    impl Sound for Tone {
        fn read(&self, at: i64, out: &mut [Frame]) -> bool {
            for (i, o) in out.iter_mut().enumerate() {
                let t = (at + i as i64) as f64 / RATE as f64;
                let v =
                    if (0.0..20.0).contains(&t) { (TAU * self.0 * t).sin() * (0.1 + t / 25.0) } else { 0.0 };
                *o = [v as f32; 2];
            }
            true
        }
        fn wait(&self, _: i64) {}
        fn len(&self) -> Option<i64> {
            Some(20 * RATE as i64)
        }
    }

    fn clip(points: &[(f64, f64)]) -> Clip {
        let s = Time::from_secs;
        let mut c = Clip::new(ClipId(1), Source::Media { id: MediaId(1), stream: 0 }, s(3.0), s(8.0));
        c.offset = s(1.0);
        c.ramp =
            points.iter().map(|p| SpeedPoint { to: Glide::Smooth, ..SpeedPoint::new(s(p.0), p.1) }).collect();
        c
    }

    /// Loudness and frequency of a second of sound around `at` seconds (from its zero crossings).
    fn measure(x: &[Frame], at: f64) -> (f64, f64) {
        let from = ((at - 0.1) * RATE as f64) as usize;
        let part: Vec<f64> = x[from..from + RATE as usize / 5].iter().map(|v| v[0] as f64).collect();
        let loud = (part.iter().map(|v| v * v).sum::<f64>() / part.len() as f64).sqrt() * 2f64.sqrt();
        let up = part.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        (loud, up as f64 * 5.0)
    }

    #[test]
    fn it_is_heard_where_it_is_seen() {
        let c = clip(&[(1.0, 1.0), (4.0, 2.0), (6.0, 0.5), (9.0, 1.0)]);
        for keep in [true, false] {
            let mut s = Stretch::new(Arc::new(Tone(440.0)), Path::new(&c, None), keep, 256);
            let mut all = vec![[0.0; 2]; 8 * RATE as usize];
            for (i, o) in all.chunks_mut(256).enumerate() {
                assert!(s.read(i as i64 * 256, o));
            }
            for at in [0.5, 1.5, 2.5, 4.0, 5.5, 7.5] {
                let t = c.start + Time::from_secs(at);
                let (loud, tone) = measure(&all, at);
                let want = 0.1 + c.source_time(t).secs() / 25.0;
                assert!((loud - want).abs() < 0.004, "{keep} {at}: {loud} instead of {want}");
                let pitch = if keep { 440.0 } else { 440.0 * c.speed_at(t) };
                assert!((tone / pitch - 1.0).abs() < 0.06, "{keep} {at}: {tone} instead of {pitch}");
            }
        }
    }

    #[test]
    fn normal_speed_changes_nothing() {
        let c = clip(&[(1.0, 1.0), (5.0, 1.0)]);
        for keep in [true, false] {
            let mut s = Stretch::new(Arc::new(Tone(313.0)), Path::new(&c, None), keep, 256);
            let (mut got, mut want) = (vec![[0.0; 2]; 256], vec![[0.0; 2]; 256]);
            for i in 0..40 {
                s.read(i * 256, &mut got);
                Tone(313.0).read(RATE as i64 + i * 256, &mut want);
                assert!(got.iter().zip(&want).all(|(a, b)| (a[0] - b[0]).abs() < 1e-3), "{keep} {i}");
            }
        }
    }

    #[test]
    fn backwards_ends_where_the_clip_begins() {
        let c = Clip { reversed: true, ..clip(&[(2.0, 1.0), (6.0, 3.0)]) };
        let (p, end) = (Path::new(&c, None), Path::new(&c, Some(Time::from_secs(20.0))));
        for i in [0.0, 1e5, 3.84e5] {
            let t = c.start + Time::from_secs(i / RATE as f64);
            assert!((p.at(i) / RATE as f64 - c.source_time(t).secs()).abs() < 1e-6);
            assert!((end.at(i) + p.at(i) - 20.0 * RATE as f64).abs() < 1e-3);
        }
        assert!((p.at(8.0 * RATE as f64) - RATE as f64).abs() < 1e-3);
    }
}
