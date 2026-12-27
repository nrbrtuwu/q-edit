//! The sound of a sequence, the same for the sound card and for a file.
use crate::stretch::{Path, Stretch};
use crate::treat::{self, PRIME, Treat};
use crate::{Biquad, Meters, RATE};
use qedit_core::{Clip, Group, Project, Prop, SeqId, Sequence, Source, Time, TrackId, TrackRef, Transition};
use qedit_media::{PcmKey, Sound};
use std::collections::VecDeque;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, SQRT_2, TAU};
use std::sync::Arc;

/// How the mixer gets the decoded sound of a clip (PcmStore::get in the app).
pub type Sounds = Arc<dyn Fn(&PcmKey) -> Arc<dyn Sound> + Send + Sync>;

/// Nothing that leaves the mixer is louder than this.
pub const CEILING: f32 = 0.95;
/// Samples of sound in a scrub snippet.
pub const SCRUB_LEN: usize = 4096;

const CHUNK: usize = 256;
/// Volume keyframes and equalizer are evaluated this often and interpolated between.
const GRID: i64 = treat::GRID;
/// Ramp at a clip's ends so cuts don't click.
const EDGE: i64 = 144;
/// Time track faders take to reach a new value while playing.
const GLIDE: u32 = 480;
/// What is mixed and thrown away after a jump, for everything that has a memory.
const RUNUP: i64 = RATE as i64;
/// The limiter's look-ahead and hold, in samples.
const LOOK: usize = 480;
const HOLD: usize = 4800;
/// Grain for playing at other speeds; twice as long above 2x.
const GRAIN: i64 = 2048;

type Frame = [f32; 2];

enum Src {
    /// A decoded stream; `base` is its sample at the clip's start.
    File {
        key: PcmKey,
        sound: Arc<dyn Sound>,
        base: i64,
    },
    /// A decoded stream whose speed changes.
    Stretch(Box<Stretch>),
    Nest(Box<Nest>),
}

/// A sequence used as a clip.
struct Nest {
    bus: Bus,
    path: Path,
    /// Mixed samples of the sequence from `from` on.
    cache: Vec<Frame>,
    from: i64,
}

/// One clip, ready to be mixed. Positions are timeline samples.
struct Voice {
    clip: Clip,
    src: Src,
    start: i64,
    /// Where it falls silent: its end, or later if the next clip crossfades over it.
    end: i64,
    /// Length of the transition coming in and leaving, and how they are eased.
    cross_in: Option<(i64, Transition)>,
    cross_out: Option<(i64, i64, Transition)>,
    fade_in: i64,
    fade_out: i64,
    ramp_in: bool,
    ramp_out: bool,
    has_eq: bool,
    eq: [Biquad; 3],
    eq_db: [f64; 3],
    eq_next: i64,
    /// Muffled, echo, reverb and the like; they go on for `tail` samples after its end.
    treat: Option<Box<Treat>>,
    tail: i64,
    /// Neither this nor an earlier clip of the track is heard from here on.
    until: i64,
}

struct Strip {
    id: TrackId,
    /// Sorted by start.
    voices: Vec<Voice>,
    duck: bool,
    /// How much it makes room: the power of the usual gain.
    duck_by: f32,
    /// Left and right, from track volume and pan.
    target: [f32; 2],
    gain: [f32; 2],
    glide: u32,
}

/// The tracks of one sequence with what they remember.
struct Bus {
    strips: Vec<Strip>,
    /// The sample that would continue the last one mixed.
    next: i64,
    /// Ducking detector (mean square of the other tracks).
    env: f64,
    /// After a jump, echo and reverb are brought to where they would be. Too much work for the short pieces that
    /// playing at another speed is made of.
    exact: bool,
    tmp: Vec<Frame>,
    strip: Vec<Frame>,
    key: Vec<Frame>,
    duck: Vec<f32>,
}

fn db(v: f64) -> f64 {
    10f64.powf(v / 20.0)
}

/// Equal power, and 1 on both sides in the middle.
fn pan_gains(pan: f64) -> [f32; 2] {
    let a = (pan.clamp(-100.0, 100.0) / 100.0 + 1.0) * FRAC_PI_4;
    [(a.cos() * SQRT_2) as f32, (a.sin() * SQRT_2) as f32]
}

/// Low shelf at 200 Hz, bell at 1 kHz, high shelf at 4 kHz (Audio EQ Cookbook).
fn eq_coeffs(band: usize, gain_db: f64) -> [f64; 5] {
    let a = 10f64.powf(gain_db / 40.0);
    let w = TAU * [200.0, 1000.0, 4000.0][band] / RATE as f64;
    let (sin, cos) = w.sin_cos();
    let (b, d) = if band == 1 {
        let al = sin / (2.0 * 0.7);
        ([1.0 + al * a, -2.0 * cos, 1.0 - al * a], [1.0 + al / a, -2.0 * cos, 1.0 - al / a])
    } else {
        let s = if band == 0 { 1.0 } else { -1.0 };
        let q = 2.0 * a.sqrt() * sin / SQRT_2;
        let (p, m) = (a + 1.0, a - 1.0);
        (
            [a * (p - s * m * cos + q), s * 2.0 * a * (m - s * p * cos), a * (p - s * m * cos - q)],
            [p + s * m * cos + q, -s * 2.0 * (m + s * p * cos), p + s * m * cos - q],
        )
    };
    [b[0] / d[0], b[1] / d[0], b[2] / d[0], d[1] / d[0], d[2] / d[0]]
}

/// The gain FFmpeg's sidechaincompress=threshold=0.03:ratio=8 (RMS, soft knee) gives for a
/// detector value.
fn duck_gain(env: f64) -> f64 {
    let (threshold, ratio, knee) = (0.03f64.ln(), 8.0, 2.82843f64.ln() / 2.0);
    let (lo, hi) = (threshold - knee, threshold + knee);
    let x = 0.5 * env.max(1e-20).ln();
    if x <= lo {
        return 1.0;
    }
    let above = |x: f64| (x - threshold) / ratio + threshold;
    let y = if x < hi {
        // cubic Hermite from slope 1 to slope 1 / ratio
        let (w, t) = (hi - lo, (x - lo) / (hi - lo));
        let (p0, p1, m0, m1) = (lo, above(hi), w, w / ratio);
        let (c2, c3) = (-3.0 * p0 - 2.0 * m0 + 3.0 * p1 - m1, 2.0 * p0 + m0 - 2.0 * p1 + m1);
        ((c3 * t + c2) * t + m0) * t + p0
    } else {
        above(x)
    };
    (y - x).exp()
}

impl Voice {
    fn gain_at(&self, n: i64) -> [f32; 2] {
        let t = Time::from_samples(n, RATE);
        let g = db(self.clip.get(Prop::Gain, t)) as f32;
        let [l, r] = pan_gains(self.clip.get(Prop::Pan, t));
        [g * l, g * r]
    }

    /// Fades, crossfades and cut ramps at sample n.
    fn envelope(&self, n: i64) -> f32 {
        let (into, left) = ((n - self.start) as f64 + 0.5, (self.end - n) as f64 - 0.5);
        let mut g = 1.0;
        if self.ramp_in {
            g *= (into / EDGE as f64).min(1.0);
        }
        if self.ramp_out {
            g *= (left / EDGE as f64).min(1.0);
        }
        if let Some((d, tr)) = self.cross_in
            && into < d as f64
        {
            g *= (tr.ease.apply(into / d as f64) * FRAC_PI_2).sin();
        }
        if let Some((from, d, tr)) = self.cross_out
            && n >= from
        {
            g *= (tr.ease.apply(((n - from) as f64 + 0.5) / d as f64) * FRAC_PI_2).cos();
        }
        if self.fade_in > 0 {
            g *= (into / self.fade_in as f64).min(1.0);
        }
        if self.fade_out > 0 {
            // counted from the clip's own end; silent in a tail beyond it
            let own = self.clip.end().samples(RATE);
            g *= (((own - n) as f64 - 0.5) / self.fade_out as f64).clamp(0.0, 1.0);
        }
        g as f32
    }

    /// The samples of its source that belong to the timeline from `a` on.
    fn read(&mut self, a: i64, out: &mut [Frame]) -> bool {
        match &mut self.src {
            Src::File { sound, base, .. } => sound.read(*base + a - self.start, out),
            Src::Stretch(s) => s.read(a - self.start, out),
            Src::Nest(nest) => nest.read(a - self.start, out),
        }
    }

    /// The treatments start at `a`: afresh at the clip's start, else with the filters as if they had always run.
    fn prime(&mut self, a: i64, tmp: &mut [Frame]) {
        let Some(mut t) = self.treat.take() else { return };
        if a == self.start {
            t.reset()
        } else {
            t.jump()
        }
        // a clip that goes on from the one before it has no fade that would hide where filters start
        if a > self.start || !self.ramp_in {
            let to = a.min(self.end);
            let mut from = a - PRIME;
            while from < to {
                let n = (to - from).min(CHUNK as i64) as usize;
                self.read(from, &mut tmp[..n]);
                t.grid(&self.clip, a - a.rem_euclid(GRID));
                for x in &tmp[..n] {
                    t.tone(*x, 0.0);
                }
                from += n as i64;
            }
        }
        self.treat = Some(t);
    }

    /// Brings echo and reverb to where they are at `to` when the clip is played from its start.
    fn settle(&mut self, to: i64, tmp: &mut [Frame]) {
        let Some(t) = &mut self.treat else { return };
        t.reset();
        if self.tail == 0 || to <= self.start || to >= self.end + self.tail {
            return;
        }
        let mut at = (to - t.memory()).max(self.start);
        let mut nowhere = [[0.0; 2]; CHUNK];
        while at < to {
            let n = (to - at).min(CHUNK as i64) as usize;
            self.add(at, tmp, &mut nowhere[..n]);
            at += n as i64;
        }
    }

    /// Adds the clip's sound from `at` on to out; tmp is at least as long.
    fn add(&mut self, at: i64, tmp: &mut [Frame], out: &mut [Frame]) -> bool {
        let (a, b) = (at.max(self.start), (at + out.len() as i64).min(self.end + self.tail));
        if a >= b {
            return true;
        }
        if self.treat.as_ref().is_some_and(|t| t.next != a) {
            self.prime(a, tmp);
        }
        let tmp = &mut tmp[..(b - a) as usize];
        // behind the end only echo and reverb are left
        let live = (self.end - a).clamp(0, b - a) as usize;
        tmp[live..].fill([0.0; 2]);
        let ready = live == 0 || self.read(a, &mut tmp[..live]);
        if self.has_eq && self.eq_next != a {
            self.eq.iter_mut().for_each(Biquad::clear);
            self.eq_db = [f64::NAN; 3];
        }
        self.eq_next = b;
        let (mut grid, mut g0, mut g1) = (i64::MIN, [0.0; 2], [0.0; 2]);
        for (i, x) in tmp.iter().enumerate() {
            let n = a + i as i64;
            let at_grid = n - n.rem_euclid(GRID);
            if at_grid != grid {
                g0 = if at_grid == grid.saturating_add(GRID) { g1 } else { self.gain_at(at_grid) };
                g1 = self.gain_at(at_grid + GRID);
                grid = at_grid;
                if self.has_eq {
                    let t = Time::from_samples(grid, RATE);
                    for (band, prop) in [Prop::EqLow, Prop::EqMid, Prop::EqHigh].into_iter().enumerate() {
                        let v = self.clip.get(prop, t);
                        if v != self.eq_db[band] {
                            self.eq_db[band] = v;
                            self.eq[band].c = eq_coeffs(band, v);
                        }
                    }
                }
                if let Some(t) = &mut self.treat {
                    t.grid(&self.clip, grid);
                }
            }
            let mut s = *x;
            if self.has_eq {
                let mut y = [s[0] as f64, s[1] as f64];
                for f in &mut self.eq {
                    y = f.run(y);
                }
                s = [y[0] as f32, y[1] as f32];
            }
            let frac = (n - grid) as f32 / GRID as f32;
            if let Some(t) = &mut self.treat {
                s = t.tone(s, frac);
            }
            // the filters' own ringing ends with the clip: what goes on after a cut has it already
            let env = if n < self.end { self.envelope(n) } else { 0.0 };
            for ch in 0..2 {
                s[ch] = s[ch] * env * (g0[ch] + (g1[ch] - g0[ch]) * frac);
            }
            if let Some(t) = &mut self.treat {
                s = t.space(s, self.end + self.tail - n);
            }
            let o = &mut out[(n - at) as usize];
            for ch in 0..2 {
                o[ch] += s[ch];
            }
        }
        if let Some(t) = &mut self.treat {
            t.next = b;
        }
        ready
    }

    /// Waits for the decoder as far as sample `to` of the timeline needs.
    fn wait(&self, from: i64, to: i64) {
        let (a, b) = (from.max(self.start), to.min(self.end + self.tail));
        if a >= b {
            return;
        }
        // a tail needs what the clip had at its end
        let (a, b) = (a.min(self.end), b.min(self.end));
        match &self.src {
            Src::File { sound, base, .. } => sound.wait(base + b - self.start),
            Src::Stretch(s) => s.wait(b - self.start),
            Src::Nest(n) => {
                let p = |s: i64| n.path.at((s - self.start) as f64);
                let (x, y) = (p(a), p(b));
                n.bus.wait(x.min(y) as i64, x.max(y).ceil() as i64 + 1);
            }
        }
    }
}

impl Nest {
    /// The sequence's sound for the samples of the clip from `into` on.
    fn read(&mut self, into: i64, out: &mut [Frame]) -> bool {
        let p = |i: usize| self.path.at((into + i as i64) as f64);
        let (x, y) = (p(0), p(out.len() - 1));
        let (lo, hi) = (x.min(y).floor() as i64, x.max(y).floor() as i64 + 2);
        // keep what was mixed before, so that the sequence is mixed in one go when played forwards
        let kept = if self.path.forwards() && lo >= self.from && lo <= self.from + self.cache.len() as i64 {
            let drop = (lo - self.from) as usize;
            self.cache.copy_within(drop.., 0);
            self.cache.len() - drop
        } else {
            0
        };
        let len = ((hi - lo) as usize).max(kept);
        self.cache.resize(len, [0.0; 2]);
        self.from = lo;
        let ready = self.bus.render(lo + kept as i64, &mut self.cache[kept..], None, i64::MIN);
        for (i, o) in out.iter_mut().enumerate() {
            let pos = (self.path.at((into + i as i64) as f64) - lo as f64).max(0.0);
            let (j, f) = (pos as usize, pos.fract() as f32);
            let (a, b) = (self.cache[j.min(len - 1)], self.cache[(j + 1).min(len - 1)]);
            *o = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
        }
        ready
    }
}

impl Bus {
    fn new(project: &Project, seq: &Sequence, sounds: &Sounds, path: &mut Vec<SeqId>) -> Bus {
        path.push(seq.id);
        let strips = seq.audio.iter().enumerate().map(|(i, track)| {
            let clips: &[Clip] = if seq.audible(TrackRef::audio(i)) { &track.clips } else { &[] };
            let mut voices: Vec<Voice> = vec![];
            // whether the last voice is the clip right before this one
            let mut last_made = false;
            for (k, clip) in clips.iter().enumerate() {
                let made = clip.on.then(|| source(project, clip, sounds, path)).flatten();
                let Some(src) = made else {
                    last_made = false;
                    continue;
                };
                let (start, end) = (clip.start.samples(RATE), clip.end().samples(RATE));
                let dur = end - start;
                let touches = last_made && k > 0 && clips[k - 1].end() == clip.start;
                let mut v = Voice {
                    has_eq: clip.props.any(Group::Equalizer),
                    eq: [Biquad::new([1.0, 0.0, 0.0, 0.0, 0.0]); 3],
                    eq_db: [f64::NAN; 3],
                    eq_next: i64::MIN,
                    src,
                    start,
                    end,
                    cross_in: clip.trans_in.map(|t| (t.dur.samples(RATE).clamp(1, dur.max(1)), t)),
                    cross_out: None,
                    fade_in: clip.fade_in.samples(RATE),
                    fade_out: clip.fade_out.samples(RATE),
                    ramp_in: true,
                    ramp_out: true,
                    treat: Treat::of(clip),
                    tail: 0,
                    until: end,
                    clip: clip.clone(),
                };
                v.tail = v.treat.as_ref().map_or(0, |t| t.tail);
                let next = clips.get(k + 1).filter(|n| n.on && n.start == clip.end());
                if let Some(t) = clip.trans_out
                    && next.is_none_or(|n| n.trans_in.is_none())
                {
                    let d = t.dur.samples(RATE).clamp(1, dur.max(1));
                    v.cross_out = Some((end - d, d, t));
                }
                if touches && let Some(prev) = voices.last_mut() {
                    if let Some((d, t)) = v.cross_in {
                        prev.end = start + d;
                        prev.cross_out = Some((start, d, t));
                    } else if continues(prev, &v) {
                        (prev.ramp_out, v.ramp_in) = (false, false);
                    }
                }
                voices.push(v);
                last_made = true;
            }
            until(&mut voices);
            let [l, r] = pan_gains(track.pan);
            let g = db(track.gain) as f32;
            Strip {
                id: track.id,
                voices,
                duck: track.duck,
                duck_by: (track.duck_by / 100.0).clamp(0.0, 4.0) as f32,
                target: [g * l, g * r],
                gain: [g * l, g * r],
                glide: 0,
            }
        });
        let strips = strips.collect();
        path.pop();
        Bus {
            strips,
            next: i64::MIN,
            env: 0.0,
            exact: true,
            tmp: vec![[0.0; 2]; CHUNK],
            strip: vec![[0.0; 2]; CHUNK],
            key: vec![[0.0; 2]; CHUNK],
            duck: vec![1.0; CHUNK],
        }
    }

    /// Takes over what the mixer remembers from before an edit.
    fn inherit(&mut self, old: &Bus) {
        (self.next, self.env) = (old.next, old.env);
        for s in &mut self.strips {
            let Some(o) = old.strips.iter().find(|o| o.id == s.id) else { continue };
            s.gain = o.gain;
            s.glide = if s.gain == s.target { 0 } else { GLIDE };
            for v in &mut s.voices {
                if let Some(ov) = o.voices.iter().find(|ov| ov.clip.id == v.clip.id) {
                    (v.eq, v.eq_db, v.eq_next) = (ov.eq, ov.eq_db, ov.eq_next);
                    let playing = ov.start < self.next && self.next < ov.end;
                    v.treat = Treat::inherit(v.treat.take(), ov.treat.as_deref(), playing);
                    v.tail = v.treat.as_ref().map_or(0, |t| t.tail);
                    if let (Src::Stretch(new), Src::Stretch(old)) = (&mut v.src, &ov.src) {
                        new.inherit(old);
                    }
                }
            }
            until(&mut s.voices);
        }
    }

    /// Mixes the tracks from `at` on into out. Meters see the samples from `meter_from` on.
    fn render(
        &mut self,
        at: i64,
        out: &mut [Frame],
        mut meters: Option<&mut Meters>,
        meter_from: i64,
    ) -> bool {
        if at != self.next {
            self.env = 0.0;
            for s in &mut self.strips {
                (s.gain, s.glide) = (s.target, 0);
            }
            if self.exact {
                let voices = self.strips.iter_mut().flat_map(|s| &mut s.voices);
                voices.for_each(|v| v.settle(at, &mut self.tmp));
            }
        }
        self.next = at + out.len() as i64;
        let mut ready = true;
        let attack = 1.0 / (20.0 * RATE as f64 / 4000.0);
        let release = 1.0 / (400.0 * RATE as f64 / 4000.0);
        for (c, out) in out.chunks_mut(CHUNK).enumerate() {
            let at = at + (c * CHUNK) as i64;
            let n = out.len();
            out.fill([0.0; 2]);
            self.key[..n].fill([0.0; 2]);
            // first the tracks that are listened to, then the music that makes room for them
            for ducked in [false, true] {
                if ducked {
                    for (g, k) in self.duck[..n].iter_mut().zip(&self.key[..n]) {
                        let x = ((k[0].abs() + k[1].abs()) as f64 / 2.0).powi(2);
                        self.env += (x - self.env) * if x > self.env { attack } else { release };
                        *g = duck_gain(self.env) as f32;
                    }
                }
                for s in self.strips.iter_mut().filter(|s| s.duck == ducked) {
                    let buf = &mut self.strip[..n];
                    buf.fill([0.0; 2]);
                    let first = s.voices.partition_point(|v| v.until <= at);
                    for v in s.voices[first..].iter_mut().take_while(|v| v.start < at + n as i64) {
                        ready &= v.add(at, &mut self.tmp, buf);
                    }
                    for (i, x) in buf.iter_mut().enumerate() {
                        if s.glide > 0 {
                            for ch in 0..2 {
                                s.gain[ch] += (s.target[ch] - s.gain[ch]) / s.glide as f32;
                            }
                            s.glide -= 1;
                        }
                        let d = if ducked { self.duck[i].powf(s.duck_by) } else { 1.0 };
                        for ch in 0..2 {
                            x[ch] *= s.gain[ch] * d;
                            out[i][ch] += x[ch];
                            if !ducked {
                                self.key[i][ch] += x[ch];
                            }
                        }
                    }
                    if let Some(m) = meters.as_deref_mut() {
                        let skip = (meter_from.saturating_sub(at)).clamp(0, n as i64) as usize;
                        m.feed_track(s.id, &buf[skip..]);
                    }
                }
            }
        }
        ready
    }

    /// See the field; also for the sequences inside.
    fn set_exact(&mut self, exact: bool) {
        if self.exact == exact {
            return;
        }
        self.exact = exact;
        for v in self.strips.iter_mut().flat_map(|s| &mut s.voices) {
            if let Src::Nest(n) = &mut v.src {
                n.bus.set_exact(exact);
            }
        }
    }
    /// Echo and reverb fall silent at once.
    fn hush(&mut self) {
        for v in self.strips.iter_mut().flat_map(|s| &mut s.voices) {
            if let Some(t) = &mut v.treat {
                t.reset();
            }
            if let Src::Nest(n) = &mut v.src {
                n.bus.hush();
            }
        }
    }

    fn wait(&self, from: i64, to: i64) {
        self.strips.iter().flat_map(|s| &s.voices).for_each(|v| v.wait(from, to));
    }
}

/// Notes how far the voices of a track are heard, tails included.
fn until(voices: &mut [Voice]) {
    let mut far = i64::MIN;
    for v in voices {
        far = far.max(v.end + v.tail);
        v.until = far;
    }
}

/// The sound of a clip, if it has one that can be read.
fn source(project: &Project, clip: &Clip, sounds: &Sounds, path: &mut Vec<SeqId>) -> Option<Src> {
    let speed = if clip.speed > 0.0 { clip.speed } else { 1.0 };
    match clip.source {
        Source::Media { .. } => {
            let media = project.media_of(clip).filter(|m| !m.offline)?;
            let key = PcmKey::of(media, clip)?;
            if !clip.ramp.is_empty() {
                let path = Path::new(clip, clip.reversed.then_some(media.info.dur));
                return Some(Src::Stretch(Stretch::new(sounds(&key), path, clip.keep_pitch, CHUNK).into()));
            }
            let base = if clip.reversed {
                (media.info.dur - clip.offset).scale(1.0 / speed) - clip.dur
            } else {
                clip.offset.scale(1.0 / speed)
            };
            Some(Src::File { sound: sounds(&key), base: base.samples(RATE), key })
        }
        Source::Sequence { id } if !path.contains(&id) && path.len() < 6 => {
            let bus = Bus::new(project, project.sequence(id)?, sounds, path);
            let path = Path::new(clip, None);
            Some(Src::Nest(Box::new(Nest {
                bus,
                cache: Vec::with_capacity((CHUNK as f64 * path.fastest()) as usize + 8),
                path,
                from: i64::MIN / 2,
            })))
        }
        _ => None,
    }
}

/// Whether b goes on exactly where a stops (a split clip), so the cut needs no ramp.
fn continues(a: &Voice, b: &Voice) -> bool {
    let (Src::File { key: x, base: p, .. }, Src::File { key: y, base: q, .. }) = (&a.src, &b.src) else {
        return false;
    };
    x == y
        && (p + (b.start - a.start) - q).abs() <= 1
        && a.cross_out.is_none()
        && a.fade_out == 0
        && b.fade_in == 0
        && a.gain_at(b.start) == b.gain_at(b.start)
}

/// Holds peaks under the ceiling. It sees LOOK samples ahead, so output is LOOK - 1 samples behind
/// input. Only finite windows: what comes out doesn't depend on older history.
struct Limiter {
    delay: Vec<Frame>,
    /// Sliding minimum of the wanted gains: (sample number, gain), rising.
    min: VecDeque<(u64, f64)>,
    held: Vec<f64>,
    sum: f64,
    count: u64,
}

impl Limiter {
    fn new() -> Limiter {
        Limiter {
            delay: vec![[0.0; 2]; LOOK],
            min: VecDeque::with_capacity(HOLD + LOOK + 1),
            held: vec![1.0; LOOK],
            sum: LOOK as f64,
            count: 0,
        }
    }
    fn clear(&mut self) {
        self.delay.fill([0.0; 2]);
        self.min.clear();
        self.held.fill(1.0);
        (self.sum, self.count) = (LOOK as f64, 0);
    }
    fn push(&mut self, x: Frame) -> Frame {
        let peak = x[0].abs().max(x[1].abs());
        let want = if peak > CEILING { CEILING as f64 / peak as f64 } else { 1.0 };
        while self.min.back().is_some_and(|m| m.1 >= want) {
            self.min.pop_back();
        }
        self.min.push_back((self.count, want));
        if self.min[0].0 + (HOLD + LOOK) as u64 <= self.count {
            self.min.pop_front();
        }
        let i = (self.count % LOOK as u64) as usize;
        let low = self.min[0].1;
        self.sum += low - self.held[i];
        self.held[i] = low;
        self.delay[i] = x;
        self.count += 1;
        let old = self.delay[(self.count % LOOK as u64) as usize];
        let g = (self.sum / LOOK as f64) as f32;
        old.map(|s| (s * g).clamp(-CEILING, CEILING))
    }
}

struct Varispeed {
    rate: f64,
    origin: i64,
    /// Output samples made since origin.
    done: i64,
    grain: i64,
    /// The grains before and after `done`, each `grain` long, and their numbers.
    buf: [(i64, Vec<Frame>); 2],
}

/// Mixes the audio of one sequence. After set(), mix() neither allocates nor waits.
pub struct Mixer {
    sounds: Sounds,
    bus: Bus,
    limiter: Limiter,
    /// The timeline sample mix() would deliver next without a new run-up.
    next: i64,
    block: Vec<Frame>,
    vary: Varispeed,
}

impl Mixer {
    pub fn new(sounds: Sounds) -> Mixer {
        let empty = Project::new(16, 16, Default::default(), 0, 0);
        Mixer {
            bus: Bus::new(&empty, empty.seq(), &sounds, &mut vec![]),
            sounds,
            limiter: Limiter::new(),
            next: i64::MIN,
            block: vec![[0.0; 2]; CHUNK],
            vary: Varispeed {
                rate: 0.0,
                origin: 0,
                done: 0,
                grain: GRAIN,
                buf: std::array::from_fn(|_| (i64::MIN, vec![[0.0; 2]; 2 * GRAIN as usize])),
            },
        }
    }

    /// Takes a new state of the project (after every edit). Playback goes on without a gap.
    pub fn set(&mut self, project: Arc<Project>, sequence: SeqId) {
        let seq = project.sequence(sequence).unwrap_or_else(|| project.seq());
        let mut bus = Bus::new(&project, seq, &self.sounds, &mut vec![]);
        bus.inherit(&self.bus);
        self.bus = bus;
        self.vary.rate = 0.0;
    }

    /// Waits until the sound needed to mix from `from` to `to` is decoded (for exports).
    pub fn wait(&self, from: i64, to: i64) {
        self.bus.wait(from - RUNUP, to + LOOK as i64);
    }

    /// The sound from sample `at` of the timeline on. False if something wasn't decoded yet.
    pub fn mix(&mut self, at: i64, out: &mut [Frame], mut meters: Option<&mut Meters>) -> bool {
        let lag = LOOK as i64 - 1;
        self.bus.set_exact(true);
        // `input` is the next sample to give the limiter; its output lags behind by `lag`
        let mut input = if at == self.next && self.bus.next == at + lag {
            at + lag
        } else {
            self.limiter.clear();
            self.bus.next = i64::MIN;
            at - RUNUP
        };
        let end = at + out.len() as i64 + lag;
        let mut ready = true;
        while input < end {
            let n = (end - input).min(CHUNK as i64) as usize;
            let block = &mut self.block[..n];
            ready &= self.bus.render(input, block, meters.as_deref_mut(), at);
            for x in block.iter() {
                if let Some(m) = meters.as_deref_mut()
                    && input >= at
                    && x[0].abs().max(x[1].abs()) > 1.0
                {
                    m.master.clipped = true;
                }
                let y = self.limiter.push(*x);
                if input - lag >= at {
                    out[(input - lag - at) as usize] = y;
                }
                input += 1;
            }
        }
        self.next = at + out.len() as i64;
        if let Some(m) = meters {
            m.feed_master(out);
        }
        ready
    }

    /// Playing at another speed, also backwards: out[i] belongs to timeline sample at + i * rate.
    /// Overlapping grains keep the pitch; far from 1x they turn into short chunks.
    pub fn mix_rate(&mut self, at: i64, rate: f64, out: &mut [Frame], meters: Option<&mut Meters>) -> bool {
        let v = &mut self.vary;
        let expected = v.origin + (v.done as f64 * v.rate).round() as i64;
        if v.rate != rate || (at - expected).abs() > 2 {
            (v.rate, v.origin, v.done) = (rate, at, 0);
            v.grain = if rate.abs() > 2.0 { 2 * GRAIN } else { GRAIN };
            v.buf.iter_mut().for_each(|b| b.0 = i64::MIN);
        }
        let hop = v.grain / 2;
        self.bus.set_exact(false);
        let mut ready = true;
        for o in out.iter_mut() {
            let k = v.done / hop;
            let mut sum = [0.0f32; 2];
            // grain k is coming in, grain k - 1 is going out
            for g in [k - 1, k] {
                if g < 0 {
                    continue;
                }
                let slot = (g % 2) as usize;
                let (number, buf) = &mut v.buf[slot];
                if *number != g {
                    *number = g;
                    let from = v.origin + ((g * hop) as f64 * rate).round() as i64;
                    let buf = &mut buf[..v.grain as usize];
                    if rate >= 0.0 {
                        ready &= self.bus.render(from, buf, None, i64::MIN);
                    } else {
                        ready &= self.bus.render(from - v.grain + 1, buf, None, i64::MIN);
                        buf.reverse();
                    }
                }
                let i = v.done - g * hop;
                // the two halves of a Hann window add up to 1; the very first grain starts at full
                let w = if k == 0 && i < hop {
                    1.0
                } else {
                    (0.5 - 0.5 * (TAU * i as f64 / v.grain as f64).cos()) as f32
                };
                sum = [sum[0] + buf[i as usize][0] * w, sum[1] + buf[i as usize][1] * w];
            }
            *o = sum.map(|s| s.clamp(-CEILING, CEILING));
            v.done += 1;
        }
        self.next = i64::MIN;
        if let Some(m) = meters {
            m.feed_master(out);
        }
        ready
    }

    /// A short soft snippet at `at`, for dragging or stepping the playhead. Fills up to SCRUB_LEN
    /// samples; the rest of out is silent.
    pub fn scrub(&mut self, at: i64, out: &mut [Frame]) -> bool {
        out.fill([0.0; 2]);
        let n = out.len().min(SCRUB_LEN);
        let out = &mut out[..n];
        self.bus.next = i64::MIN;
        self.bus.set_exact(false);
        self.bus.hush();
        let ready = self.bus.render(at, out, None, i64::MIN);
        self.next = i64::MIN;
        for (i, x) in out.iter_mut().enumerate() {
            let w = 0.7 * ((i.min(n - 1 - i) as f32 + 0.5) / 960.0).min(1.0);
            *x = x.map(|s| (s * w).clamp(-CEILING, CEILING));
        }
        ready
    }
}
