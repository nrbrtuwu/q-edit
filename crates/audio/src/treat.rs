//! What can be done to a clip's sound besides volume and equalizer: muffled, thin, more bass, echo, reverb. The numbers
//! are the group `Treat` of the clip's properties, evaluated every GRID samples and gliding between, so that neither
//! keyframes nor edits while playing are heard as clicks.
//!
//! Echo and reverb go on after the clip's end, over whatever follows. They only add up what went into them, so a clip
//! that is cut in two sounds as before. Without any of these numbers a clip has no `Treat` and costs nothing.
use crate::RATE;
use qedit_core::{Clip, Group, Prop, Time};
use std::f32::consts::PI;

pub(crate) type Frame = [f32; 2];

/// Samples from one evaluation of the numbers to the next; the mixer's grid.
pub(crate) const GRID: i64 = 64;
/// How long the filters need to settle.
pub(crate) const PRIME: i64 = 1024;
/// The last bit of a tail fades out over this.
const FADE: i64 = 9600;
/// Longest tail, in seconds.
const LONGEST: f64 = 14.0;
/// Keeps filters that ring out from getting numbers so small that processors calculate slowly with them.
const TINY: f32 = 1e-18;

/// Low and high pass in one, which may be moved while it runs (Andrew Simper's state variable filter).
#[derive(Clone, Copy, Default)]
pub(crate) struct Svf {
    z: [[f32; 2]; 2],
}

impl Svf {
    /// `g` from [`Svf::tune`], `k` = 1 / Q. What is below and what is above the frequency.
    #[inline]
    pub(crate) fn run(&mut self, x: Frame, g: f32, k: f32) -> (Frame, Frame) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * g * a1);
        let (mut low, mut high) = ([0.0; 2], [0.0; 2]);
        for c in 0..2 {
            let [z1, z2] = self.z[c];
            let v3 = x[c] + TINY - z2;
            let v1 = a1 * z1 + a2 * v3;
            let v2 = z2 + a2 * z1 + a3 * v3;
            self.z[c] = [2.0 * v1 - z1, 2.0 * v2 - z2];
            (low[c], high[c]) = (v2, x[c] - k * v1 - v2);
        }
        (low, high)
    }
    pub(crate) fn tune(hz: f32) -> f32 {
        (PI * hz.clamp(5.0, 23_000.0) / RATE as f32).tan()
    }
}

/// 1 / Q of two filters in a row that make a clean slope of 24 dB per octave.
const STEEP: [f32; 2] = [1.8478, 0.7654];

/// Reads a ring of samples some time ago; a new time is faded to instead of jumped to.
#[derive(Clone, Copy, Default)]
struct Tap {
    from: usize,
    to: usize,
    /// How far the fade is; 0 = at rest at `to`.
    left: u32,
}

impl Tap {
    const FADE: u32 = 2048;
    #[inline]
    fn read(&mut self, ring: &[Frame], at: usize, want: usize) -> Frame {
        if self.left == 0 && want != self.to {
            if self.to > 0 {
                self.left = Tap::FADE;
            }
            (self.from, self.to) = (self.to, want);
        }
        let mask = ring.len() - 1;
        let new = ring[at.wrapping_sub(self.to) & mask];
        if self.left == 0 {
            return new;
        }
        let old = ring[at.wrapping_sub(self.from) & mask];
        let x = self.left as f32 / Tap::FADE as f32;
        self.left -= 1;
        [0, 1].map(|c| new[c] + (old[c] - new[c]) * x)
    }
}

/// Repeats that get quieter and duller, from side to side.
#[derive(Clone)]
struct Echo {
    ring: Vec<Frame>,
    at: usize,
    tap: Tap,
    dull: Frame,
    /// What lies under 120 Hz, which isn't repeated: it would turn into mud.
    mud: Frame,
}

impl Echo {
    fn new() -> Echo {
        Echo { ring: vec![[0.0; 2]; 1 << 17], at: 0, tap: Tap::default(), dull: [0.0; 2], mud: [0.0; 2] }
    }
    fn clear(&mut self) {
        self.ring.fill([0.0; 2]);
        (self.tap, self.dull, self.mud) = (Tap::default(), [0.0; 2], [0.0; 2]);
    }
    #[inline]
    fn run(&mut self, x: Frame, every: usize, back: f32) -> Frame {
        let d = self.tap.read(&self.ring, self.at, every);
        for (c, d) in d.iter().enumerate() {
            self.dull[c] += (d - self.dull[c]) * 0.42 + TINY;
            self.mud[c] += (self.dull[c] - self.mud[c]) * 0.0156;
        }
        let d = [0, 1].map(|c| self.dull[c] - self.mud[c]);
        self.ring[self.at] = [x[0] + d[1] * back, x[1] + d[0] * back];
        self.at = (self.at + 1) & (self.ring.len() - 1);
        d
    }
}

const LINES: usize = 16;
/// Lengths of the reverb's delay lines: primes, so that their echoes never fall together.
const LENGTHS: [usize; LINES] =
    [887, 1021, 1187, 1277, 1459, 1637, 1789, 1997, 2161, 2437, 2677, 2953, 3271, 3557, 3929, 4373];
/// Smears the sound before it enters the lines: length left, length right, strength.
const SMEAR: [(usize, usize, f32); 4] =
    [(229, 241, 0.75), (173, 181, 0.75), (611, 631, 0.625), (447, 461, 0.625)];

/// A room: sixteen delay lines that feed each other through a Hadamard matrix (a feedback delay network), each losing
/// just enough on its way for the time the room needs to fall silent.
#[derive(Clone)]
pub(crate) struct Hall {
    before: Vec<Frame>,
    at: usize,
    tap: Tap,
    smear: [Vec<Frame>; 4],
    smear_at: [[usize; 2]; 4],
    /// All lines in one piece, one after the other.
    lines: Vec<f32>,
    line_at: [usize; LINES],
    dull: [f32; LINES],
    keep: [f32; LINES],
    mud: Frame,
    size: f32,
    level: f32,
    /// Samples until its first sound.
    late: usize,
}

impl Hall {
    pub(crate) fn new() -> Hall {
        Hall {
            before: vec![[0.0; 2]; 4096],
            at: 0,
            tap: Tap::default(),
            smear: SMEAR.map(|s| vec![[0.0; 2]; s.0.max(s.1)]),
            smear_at: [[0; 2]; 4],
            lines: vec![0.0; LENGTHS.iter().sum()],
            line_at: [0; LINES],
            dull: [0.0; LINES],
            keep: [0.0; LINES],
            mud: [0.0; 2],
            size: -1.0,
            level: 0.0,
            late: 0,
        }
    }
    fn clear(&mut self) {
        self.before.fill([0.0; 2]);
        self.smear.iter_mut().for_each(|s| s.fill([0.0; 2]));
        self.lines.fill(0.0);
        (self.dull, self.mud, self.tap) = ([0.0; LINES], [0.0; 2], Tap::default());
    }
    /// Seconds until a room of size 0..1 has become a thousand times quieter.
    pub(crate) fn seconds(size: f32) -> f32 {
        0.35 * 20f32.powf(size)
    }
    pub(crate) fn set_size(&mut self, size: f32) {
        if size == self.size {
            return;
        }
        self.size = size;
        let time = Hall::seconds(size) * RATE as f32;
        self.keep = LENGTHS.map(|n| 0.001f32.powf(n as f32 / time));
        // as loud in a big room as in a small one
        self.level = 0.62 / Hall::seconds(size).sqrt();
        self.late = (RATE as f32 * (0.006 + 0.03 * size)) as usize;
    }
    #[inline]
    pub(crate) fn run(&mut self, x: Frame) -> Frame {
        self.before[self.at] = x;
        let mut x = self.tap.read(&self.before, self.at, self.late);
        self.at = (self.at + 1) & (self.before.len() - 1);
        for (x, mud) in x.iter_mut().zip(&mut self.mud) {
            *mud += (*x - *mud) * 0.013;
            *x += TINY - *mud;
        }
        for ((s, at), ring) in SMEAR.iter().zip(&mut self.smear_at).zip(&mut self.smear) {
            for (c, len) in [s.0, s.1].into_iter().enumerate() {
                let old = ring[at[c]][c];
                let v = x[c] - s.2 * old;
                ring[at[c]][c] = v;
                x[c] = old + s.2 * v;
                at[c] = if at[c] + 1 == len { 0 } else { at[c] + 1 };
            }
        }
        let mut v = [0.0f32; LINES];
        let mut base = 0;
        for i in 0..LINES {
            self.dull[i] += (self.lines[base + self.line_at[i]] - self.dull[i]) * 0.62;
            v[i] = self.dull[i] * self.keep[i];
            base += LENGTHS[i];
        }
        let (mut l, mut r) = (0.0, 0.0);
        for (i, p) in v.as_chunks::<4>().0.iter().enumerate() {
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            l += (p[0] - p[2]) * sign;
            r += (p[1] - p[3]) * sign;
        }
        let mut half = 1;
        while half < LINES {
            for block in v.chunks_exact_mut(2 * half) {
                let (a, b) = block.split_at_mut(half);
                for (a, b) in a.iter_mut().zip(b) {
                    (*a, *b) = (*a + *b, *a - *b);
                }
            }
            half *= 2;
        }
        let mut base = 0;
        for i in 0..LINES {
            self.lines[base + self.line_at[i]] = v[i] * 0.25 + if i % 2 == 0 { x[0] } else { x[1] };
            self.line_at[i] = if self.line_at[i] + 1 == LENGTHS[i] { 0 } else { self.line_at[i] + 1 };
            base += LENGTHS[i];
        }
        [l * self.level, r * self.level]
    }
}

const PROPS: [Prop; 8] = [
    Prop::Muffle,
    Prop::Thin,
    Prop::Bass,
    Prop::Reverb,
    Prop::Room,
    Prop::Echo,
    Prop::EchoTime,
    Prop::EchoBack,
];

/// The numbers in the form the filters want; they glide from one grid point to the next.
#[derive(Clone, Copy, Default)]
struct Coefs {
    /// Low pass: tuning, and how much of it.
    low: [f32; 2],
    high: [f32; 2],
    bass: f32,
    dry: f32,
    wet: f32,
    echo: f32,
    back: f32,
}

impl Coefs {
    fn of(v: &[f64; 8]) -> Coefs {
        let part = |i: usize| (v[i] / 100.0).clamp(0.0, 1.0) as f32;
        // just switched on, a filter fades in: its first moments aren't right yet
        let on = |x: f32| (x / 0.03).min(1.0);
        let (low, high, wet) = (part(0), part(1), part(3));
        Coefs {
            low: [Svf::tune(20_000.0 * 0.0075f32.powf(low)), on(low)],
            high: [Svf::tune(20.0 * 100f32.powf(high)), on(high)],
            bass: part(2),
            dry: 1.0 - 0.7 * wet * wet,
            wet,
            echo: part(5),
            back: part(7),
        }
    }
    fn between(a: &Coefs, b: &Coefs, x: f32) -> Coefs {
        let m = |a: f32, b: f32| a + (b - a) * x;
        Coefs {
            low: [m(a.low[0], b.low[0]), m(a.low[1], b.low[1])],
            high: [m(a.high[0], b.high[0]), m(a.high[1], b.high[1])],
            bass: m(a.bass, b.bass),
            dry: m(a.dry, b.dry),
            wet: m(a.wet, b.wet),
            echo: m(a.echo, b.echo),
            back: m(a.back, b.back),
        }
    }
}

/// The treatments of one clip with all they remember.
#[derive(Clone)]
pub(crate) struct Treat {
    /// The sample that would continue the last one.
    pub next: i64,
    /// Nothing went through yet: the numbers start where they are instead of gliding there.
    fresh: bool,
    vals: [f64; 8],
    grid: i64,
    from: Coefs,
    to: Coefs,
    now: Coefs,
    low: [Svf; 2],
    high: [Svf; 2],
    sub: Svf,
    echo: Option<Box<Echo>>,
    hall: Option<Box<Hall>>,
    /// How long echo and reverb go on after the clip.
    pub tail: i64,
    /// Taken off while playing: how many samples until it is gone. The clip has none of these numbers any more.
    leaving: Option<i64>,
}

impl Treat {
    /// None if the clip has nothing of the kind.
    pub(crate) fn of(clip: &Clip) -> Option<Box<Treat>> {
        clip.props.any(Group::Treat).then(|| {
            let has = |p: Prop| !clip.props.is_default(p);
            let mut t = Treat::empty();
            t.echo = has(Prop::Echo).then(|| Box::new(Echo::new()));
            t.hall = has(Prop::Reverb).then(|| Box::new(Hall::new()));
            t.tail = tail(clip);
            Box::new(t)
        })
    }
    fn empty() -> Treat {
        let vals = PROPS.map(Prop::default);
        let c = Coefs::of(&vals);
        Treat {
            next: i64::MIN,
            fresh: true,
            vals,
            grid: i64::MIN,
            from: c,
            to: c,
            now: c,
            low: Default::default(),
            high: Default::default(),
            sub: Svf::default(),
            echo: None,
            hall: None,
            tail: 0,
            leaving: None,
        }
    }

    /// After an edit: goes on from what the same clip had before. `playing`: the clip was being heard.
    pub(crate) fn inherit(new: Option<Box<Treat>>, old: Option<&Treat>, playing: bool) -> Option<Box<Treat>> {
        match (new, old) {
            (Some(mut n), Some(o)) => {
                let (tail, had) = (n.tail, (n.echo.is_some(), n.hall.is_some()));
                let mut t = o.clone();
                t.echo = t.echo.or(n.echo.take());
                t.hall = t.hall.or(n.hall.take());
                // what was just taken off still rings out
                let gone = (!had.0 && o.echo.is_some()) || (!had.1 && o.hall.is_some());
                (t.tail, t.leaving) = (if gone { tail.max(o.tail) } else { tail }, None);
                Some(Box::new(t))
            }
            // comes up from nothing instead of being there at once
            (Some(mut n), None) => {
                n.fresh = !playing;
                Some(n)
            }
            (None, Some(o)) if o.leaving != Some(0) => {
                let mut t = o.clone();
                t.leaving = Some(o.leaving.unwrap_or(o.tail.max(RATE as i64 / 10)));
                Some(Box::new(t))
            }
            _ => None,
        }
    }

    /// Forgets everything.
    pub(crate) fn reset(&mut self) {
        (self.next, self.grid, self.fresh) = (i64::MIN, i64::MIN, true);
        (self.low, self.high, self.sub) = Default::default();
        if let Some(e) = &mut self.echo {
            e.clear();
        }
        if let Some(h) = &mut self.hall {
            h.clear();
        }
    }
    /// The filters start from silence, for a jump. Echo and reverb stay.
    pub(crate) fn jump(&mut self) {
        (self.low, self.high, self.sub) = Default::default();
    }
    /// How much of what came before is still heard, in samples.
    pub(crate) fn memory(&self) -> i64 {
        self.tail + PRIME
    }

    /// Evaluates the numbers for the grid cell that starts at `at`.
    pub(crate) fn grid(&mut self, clip: &Clip, at: i64) {
        if self.grid == at {
            return;
        }
        self.grid = at;
        let t = clip.source_time(Time::from_samples(at + GRID, RATE));
        let want = PROPS.map(|p| clip.props.at(p, t));
        if self.fresh {
            self.vals = want;
            self.to = Coefs::of(&want);
            self.fresh = false;
        }
        self.from = self.to;
        if self.vals != want {
            for (v, w) in self.vals.iter_mut().zip(want) {
                *v += (w - *v) * 0.16;
                if (w - *v).abs() < 1e-3 {
                    *v = w;
                }
            }
            // the time between echoes jumps: the tap fades over by itself
            self.vals[6] = want[6];
            self.to = Coefs::of(&self.vals);
        }
        if let Some(h) = &mut self.hall {
            h.set_size((self.vals[4] / 100.0) as f32);
        }
        if let Some(n) = &mut self.leaving {
            *n = (*n - GRID).max(0);
        }
    }

    /// The filters, before the clip's volume and fades. `x`: how far into the grid cell, 0..1.
    #[inline]
    pub(crate) fn tone(&mut self, s: Frame, x: f32) -> Frame {
        if self.leaving == Some(0) {
            return s;
        }
        let c = Coefs::between(&self.from, &self.to, x);
        self.now = c;
        let mut s = s;
        if c.bass > 0.0 {
            // the lows get louder and, driven a little, overtones that small speakers can play
            let (low, _) = self.sub.run(s, 0.0072, 1.6);
            let up = 1.0 + 3.2 * c.bass;
            for ch in 0..2 {
                let v = low[ch] * up;
                let warm = v / (1.0 + 0.55 * v * v).sqrt();
                s[ch] += v + (warm - v) * c.bass - low[ch];
            }
        }
        if c.high[1] > 0.0 {
            let one = self.high[0].run(s, c.high[0], STEEP[0]).1;
            let two = self.high[1].run(one, c.high[0], STEEP[1]).1;
            s = [0, 1].map(|ch| s[ch] + (two[ch] - s[ch]) * c.high[1]);
        }
        if c.low[1] > 0.0 {
            let one = self.low[0].run(s, c.low[0], STEEP[0]).0;
            let two = self.low[1].run(one, c.low[0], STEEP[1]).0;
            s = [0, 1].map(|ch| s[ch] + (two[ch] - s[ch]) * c.low[1]);
        }
        s
    }

    /// Echo and reverb, after everything else; `left`: how many samples of the tail are still to come.
    #[inline]
    pub(crate) fn space(&mut self, s: Frame, left: i64) -> Frame {
        if self.leaving == Some(0) || (self.echo.is_none() && self.hall.is_none()) {
            return s;
        }
        let c = &self.now;
        let mut wet = [0.0; 2];
        if let Some(e) = &mut self.echo {
            let d = e.run(s, (self.vals[6] * RATE as f64) as usize, c.back);
            wet = d.map(|v| v * c.echo);
        }
        let mut dry = 1.0;
        if let Some(h) = &mut self.hall {
            let r = h.run([s[0] + wet[0], s[1] + wet[1]]);
            wet = [wet[0] * c.dry + r[0] * c.wet, wet[1] * c.dry + r[1] * c.wet];
            dry = c.dry;
        }
        let fade = if left < FADE { left.max(0) as f32 / FADE as f32 } else { 1.0 };
        [s[0] * dry + wet[0] * fade, s[1] * dry + wet[1] * fade]
    }
}

/// How long echo and reverb of a clip go on after its end, at most, in samples.
fn tail(clip: &Clip) -> i64 {
    let most = |p: Prop| {
        let v = clip.props.param(p);
        if v.keys.is_empty() { v.value } else { v.keys.iter().map(|k| k.v).fold(f64::MIN, f64::max) }
    };
    let mut secs = 0.0;
    if most(Prop::Echo) > 0.0 {
        // until a repeat is a thousand times quieter than the first
        let again = (-6.9 / (most(Prop::EchoBack) / 100.0).max(1e-4).ln()).ceil();
        secs += most(Prop::EchoTime) * (1.0 + again) + 0.05;
    }
    if most(Prop::Reverb) > 0.0 {
        secs += f64::from(Hall::seconds((most(Prop::Room) / 100.0) as f32)) + 0.05;
    }
    (secs.min(LONGEST) * RATE as f64) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise with an even level.
    fn noise(n: usize) -> Vec<Frame> {
        let mut s = 1u32;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as f32 / u32::MAX as f32 - 0.5
        };
        (0..n).map(|_| [next(), next()]).collect()
    }
    fn rms(x: &[Frame]) -> f32 {
        (x.iter().flatten().map(|v| v * v).sum::<f32>() / x.len() as f32 / 2.0).sqrt()
    }

    #[test]
    fn a_room_is_as_loud_as_the_sound_and_falls_silent_in_time() {
        for size in [0.0, 0.5, 1.0] {
            let mut h = Hall::new();
            h.set_size(size);
            let time = (Hall::seconds(size) * RATE as f32) as usize;
            let x = noise(time.max(96_000));
            let y: Vec<Frame> = x.iter().map(|s| h.run(*s)).collect();
            let loud = rms(&y[y.len() - 24_000..]) / rms(&x);
            assert!((0.45..1.6).contains(&loud), "size {size}: {loud}");
            let rest: Vec<Frame> = (0..time + 9600).map(|_| h.run([0.0; 2])).collect();
            let end = 20.0 * (rms(&rest[time - 480..time + 480]) / rms(&y[y.len() - 24_000..])).log10();
            // highs die sooner than what is in the middle
            assert!((-110.0..-50.0).contains(&end), "size {size}: {end} dB");
            // both sides differ, as in a real room
            let same: f32 = y.iter().map(|v| v[0] * v[1]).sum::<f32>() / y.len() as f32;
            assert!(same.abs() < 0.3 * rms(&y).powi(2), "{same}");
        }
    }

    #[test]
    fn a_big_room_has_no_ringing_tone() {
        let mut h = Hall::new();
        h.set_size(0.8);
        // a click, listened to from the time when the echoes are dense
        let y: Vec<f32> =
            (0..96_000).map(|i| h.run([f32::from(u8::from(i == 0)); 2])[0]).skip(24_000).collect();
        let level = |hz: f32| {
            let (s, c) = y.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, v)| {
                let a = i as f32 * hz * 2.0 * PI / RATE as f32;
                (s + v * a.sin(), c + v * a.cos())
            });
            s.hypot(c)
        };
        let all: Vec<f32> = (0..400).map(|i| level(300.0 + 3.7 * i as f32)).collect();
        let mean = all.iter().sum::<f32>() / all.len() as f32;
        let most = all.iter().copied().fold(0.0, f32::max);
        assert!(most < 5.0 * mean, "{}", most / mean);
    }
}
