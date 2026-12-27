//! Sound effects for edits: whooshes, impacts, risers, glitches and small sounds. All of them are calculated here, so
//! nobody else has rights to them and they take no room in the installer. A project uses them as WAV files in the
//! folder of q-edit; where such a file is missing, as on another PC, it is made again.
use crate::RATE;
use crate::treat::{Frame, Hall, Svf};
use anyhow::{Context as _, Result};
use qedit_core::{Project, paths};
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

/// One sound effect.
pub struct Effect {
    /// Its file is called like this. Never change one: projects refer to it.
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// Words people may search for.
    pub words: &'static str,
    make: fn(&mut Noise) -> Vec<Frame>,
}

/// The groups in the order they are shown.
pub const GROUPS: &[&str] = &["Whooshes", "Impacts", "Drops and risers", "Glitches", "Small sounds"];

macro_rules! effects {
    ($($group:literal { $($id:literal $name:literal $words:literal $make:expr;)* })*) => {
        /// All of them, group by group.
        pub const EFFECTS: &[Effect] = &[
            $($(Effect { id: $id, name: $name, group: $group, words: $words, make: $make },)*)*
        ];
    };
}

effects! {
    "Whooshes" {
        "whoosh-short" "Short whoosh" "transition fast swoosh" |n| whoosh(n, 0.45, [500.0, 3200.0, 900.0], 0.55, 1.0);
        "whoosh-long" "Long whoosh" "transition slow swoosh" |n| whoosh(n, 1.3, [220.0, 2400.0, 300.0], 0.6, 1.2);
        "whoosh-up" "Whoosh up" "transition rise swoosh" |n| whoosh(n, 0.7, [250.0, 1600.0, 6500.0], 0.72, 1.0);
        "whoosh-down" "Whoosh down" "transition fall swoosh" |n| whoosh(n, 0.8, [6000.0, 1500.0, 160.0], 0.3, 1.0);
        "whoosh-deep" "Deep whoosh" "transition low wind pass" |n| whoosh(n, 1.1, [70.0, 420.0, 80.0], 0.55, 0.8);
        "swish" "Swish" "whip sword fast cut" |n| whoosh(n, 0.22, [1800.0, 7000.0, 3000.0], 0.5, 1.4);
    }
    "Impacts" {
        "boom" "Boom" "bass explosion hit" boom;
        "impact-deep" "Deep impact" "cinematic trailer hit braam" impact;
        "punch" "Punch" "hit kick fight" punch;
        "metal-hit" "Metal hit" "clang sword anvil" metal;
        "thud" "Thud" "drop fall kick" |n| thump(n, 0.4, [120.0, 48.0], 0.09, 500.0);
    }
    "Drops and risers" {
        "sub-drop" "Sub drop" "808 bass fall" sub_drop;
        "riser" "Riser" "build up tension noise" |n| riser(n, 3.0, false);
        "riser-long" "Tense riser" "build up tension synth" |n| tension(n, 4.0);
        "swell" "Reverse swell" "cymbal reversed build up" swell;
        "downer" "Downer" "fall down after drop" |n| riser(n, 2.2, true);
    }
    "Glitches" {
        "glitch" "Glitch burst" "error digital broken" |n| glitch(n, 0.7);
        "glitch-short" "Short glitch" "error digital broken" |n| glitch(n, 0.25);
        "stutter" "Stutter" "repeat gate" stutter;
        "static" "Static" "noise radio tv" noise_burst;
        "vinyl-stop" "Vinyl stop" "tape record slow down" vinyl_stop;
        "rewind" "Rewind" "tape back vhs" rewind;
    }
    "Small sounds" {
        "shutter" "Camera shutter" "photo click" shutter;
        "click" "Click" "mouse button" |n| tap(n, 0.05, 2600.0, 0.0022, 0.6);
        "pop" "Pop" "bubble plop" pop;
        "tick" "Tick" "clock" |n| tap(n, 0.09, 4200.0, 0.006, 0.25);
        "ding" "Ding" "bell idea right" ding;
        "sparkle" "Sparkle" "magic shine glitter" sparkle;
        "heartbeat" "Heartbeat" "pulse tension" heartbeat;
        "beep" "Beep" "censor bleep" |_| tone(0.5, |t| (t * 1000.0 * TAU).sin() * 0.5);
    }
}

impl Effect {
    /// The sound itself, 48 kHz stereo.
    pub fn samples(&self) -> Vec<Frame> {
        let seed = self.id.bytes().fold(0x9e37_79b9u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
        finish((self.make)(&mut Noise(seed | 1)))
    }
    /// The WAV file in `folder`, made if it isn't there.
    pub fn file(&self, folder: &Path) -> Result<PathBuf> {
        let path = folder.join(self.id).with_extension("wav");
        if !path.is_file() {
            std::fs::create_dir_all(folder).context("folder of the sound effects")?;
            paths::write_file(&path, &wav(&self.samples())).context("sound effect")?;
        }
        Ok(path)
    }
    /// The effect a file was made for: `.../sounds/boom.wav`.
    pub fn of(path: &Path) -> Option<&'static Effect> {
        let inside = path.parent()?.file_name()?.eq_ignore_ascii_case("sounds");
        let wav = path.extension()?.eq_ignore_ascii_case("wav");
        EFFECTS.iter().find(|e| inside && wav && path.file_stem().is_some_and(|s| s == e.id))
    }
}

/// Where the files of the effects are.
pub fn folder() -> PathBuf {
    paths::user_dir().join("sounds")
}

/// Makes the sound effects of a project that aren't on this PC. How many there were.
pub fn restore(p: &mut Project, folder: &Path) -> usize {
    let mut n = 0;
    for m in p.media.iter_mut().filter(|m| m.offline) {
        let Some(e) = Effect::of(&m.path) else { continue };
        match e.file(folder) {
            Ok(path) => {
                (m.path, m.rel, m.offline) = (path, None, false);
                n += 1;
            }
            Err(err) => log::warn!("making {} again: {err:#}", e.id),
        }
    }
    n
}

/// A WAV file with 16 bits.
fn wav(x: &[Frame]) -> Vec<u8> {
    let bytes = x.len() as u32 * 4;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 2].map(u16::to_le_bytes).concat());
    out.extend([RATE, RATE * 4].map(u32::to_le_bytes).concat());
    out.extend([4u16, 16].map(u16::to_le_bytes).concat());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for v in x.iter().flatten() {
        out.extend(((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

/// White noise that is the same every time.
struct Noise(u32);

impl Noise {
    /// -1..1
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
    fn pair(&mut self) -> Frame {
        [self.next(), self.next()]
    }
    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.next() * 0.5 + 0.5)
    }
}

fn len(secs: f32) -> usize {
    (secs * RATE as f32) as usize
}
const DT: f32 = 1.0 / RATE as f32;

/// `f` for every sample, with the time in seconds.
fn stereo(secs: f32, mut f: impl FnMut(f32) -> Frame) -> Vec<Frame> {
    (0..len(secs)).map(|i| f(i as f32 * DT)).collect()
}
fn tone(secs: f32, mut f: impl FnMut(f32) -> f32) -> Vec<Frame> {
    stereo(secs, |t| [f(t); 2])
}
/// Adds `b`, `gain` times as loud and `at` seconds later.
fn add(a: &mut Vec<Frame>, b: &[Frame], at: f32, gain: f32) {
    let from = len(at);
    if a.len() < from + b.len() {
        a.resize(from + b.len(), [0.0; 2]);
    }
    for (a, b) in a[from..].iter_mut().zip(b) {
        *a = [a[0] + b[0] * gain, a[1] + b[1] * gain];
    }
}
/// Puts it into a room.
fn room(x: &[Frame], size: f32, wet: f32, more: f32) -> Vec<Frame> {
    let mut h = Hall::new();
    h.set_size(size);
    let rest = std::iter::repeat_n([0.0; 2], len(more));
    x.iter()
        .copied()
        .chain(rest)
        .map(|s| {
            let w = h.run(s);
            [s[0] + w[0] * wet, s[1] + w[1] * wet]
        })
        .collect()
}
fn low(x: &mut [Frame], hz: impl Fn(f32) -> f32) {
    let (mut a, mut b) = (Svf::default(), Svf::default());
    for (i, s) in x.iter_mut().enumerate() {
        let g = Svf::tune(hz(i as f32 * DT));
        *s = b.run(a.run(*s, g, 1.8478).0, g, 0.7654).0;
    }
}
fn high(x: &mut [Frame], hz: impl Fn(f32) -> f32) {
    let mut a = Svf::default();
    for (i, s) in x.iter_mut().enumerate() {
        *s = a.run(*s, Svf::tune(hz(i as f32 * DT)), 1.414).1;
    }
}
/// Only what lies around a frequency, evenly loud wherever that is; `k` = width.
fn band(f: &mut Svf, x: Frame, hz: f32, k: f32) -> Frame {
    let (l, h) = f.run(x, Svf::tune(hz), k);
    let even = (1500.0 / hz.max(40.0)).sqrt().min(4.0);
    [0, 1].map(|c| (x[c] - l[c] - h[c]) * even)
}
/// Up within `rise` seconds, then falling to a third every `fall` seconds.
fn hit(t: f32, rise: f32, fall: f32) -> f32 {
    if t < 0.0 { 0.0 } else { (t / rise).min(1.0) * (-(t - rise).max(0.0) / fall).exp() }
}
/// Silent at the end, for what would still be heard a little there.
fn close(t: f32, secs: f32) -> f32 {
    ((secs - t) / (secs * 0.35)).clamp(0.0, 1.0)
}
/// Through a, b, c on a scale where every octave is as far as the next; b at the place `mid`.
fn glide(p: [f32; 3], mid: f32, x: f32) -> f32 {
    let smooth = |x: f32| x * x * (3.0 - 2.0 * x);
    if x < mid {
        p[0] * (p[1] / p[0]).powf(smooth(x / mid))
    } else {
        p[1] * (p[2] / p[1]).powf(smooth((x - mid) / (1.0 - mid)))
    }
}
/// A sawtooth without the harmonics that would mirror at the top (PolyBLEP).
fn saw(phase: f32, step: f32) -> f32 {
    let mut v = 2.0 * phase - 1.0;
    if phase < step {
        let x = phase / step;
        v -= x + x - x * x - 1.0;
    } else if phase > 1.0 - step {
        let x = (phase - 1.0) / step;
        v -= x * x + x + x + 1.0;
    }
    v
}
/// Phase that runs at a changing frequency.
#[derive(Default)]
struct Osc(f32);
impl Osc {
    fn go(&mut self, hz: f32) -> f32 {
        self.0 = (self.0 + hz * DT).fract();
        self.0
    }
    fn sine(&mut self, hz: f32) -> f32 {
        (self.go(hz) * TAU).sin()
    }
    fn saw(&mut self, hz: f32) -> f32 {
        let p = self.go(hz);
        saw(p, hz * DT)
    }
}

/// Evens out and rounds off: no offset, no click at the ends, about as loud as the others.
fn finish(mut x: Vec<Frame>) -> Vec<Frame> {
    high(&mut x, |_| 22.0);
    let top = |x: &[Frame]| x.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
    let most = top(&x).max(1e-9);
    let end = x.iter().rposition(|s| s[0].abs().max(s[1].abs()) > most * 0.0006).map_or(0, |i| i + 1);
    x.truncate(end);
    // as loud as its loudest 0.1 seconds, as far as the peaks allow
    let part = len(0.1);
    let power = |x: &[Frame]| x.iter().flatten().map(|v| v * v).sum::<f32>() / (2 * part) as f32;
    let loud = x.chunks(part).map(power).fold(0.0, f32::max).sqrt().max(1e-9);
    let gain = (0.3 / loud).min(1.6 / most);
    for v in x.iter_mut().flatten() {
        // what goes over the edge is rounded instead of cut
        let y = *v * gain;
        *v = if y.abs() <= 0.6 { y } else { y.signum() * (0.6 + 0.29 * ((y.abs() - 0.6) / 0.29).tanh()) };
    }
    let n = x.len();
    let (start, stop) = (len(0.0008).min(n / 4), len(0.012).min(n / 3));
    for (i, s) in x.iter_mut().take(start).enumerate() {
        *s = s.map(|v| v * i as f32 / start as f32);
    }
    for i in 0..stop {
        let g = i as f32 / stop as f32;
        x[n - 1 - i] = x[n - 1 - i].map(|v| v * g * g);
    }
    x
}

/// Air that something moves through, from one side to the other.
fn whoosh(n: &mut Noise, secs: f32, hz: [f32; 3], mid: f32, width: f32) -> Vec<Frame> {
    let (mut a, mut b, mut c) = (Svf::default(), Svf::default(), Svf::default());
    let mut slow = 0.0;
    stereo(secs, |t| {
        let x = t / secs;
        let up = (x / mid).min(1.0);
        let down = ((1.0 - x) / (1.0 - mid)).min(1.0);
        // a little turbulence keeps it from sounding like a filter
        slow += (n.next() - slow) * 0.0015;
        let env = up.powf(2.4) * down.powf(1.8) * (1.0 + 7.0 * slow).clamp(0.5, 1.5);
        let f = glide(hz, mid, x);
        let white = n.pair();
        let core = band(&mut b, band(&mut a, white, f, width), f, width);
        let body = band(&mut c, white, f * 0.4, 1.4);
        let side = 0.55 * (1.0 - 2.0 * x);
        let s = [0, 1].map(|i| core[i] + 0.35 * body[i]);
        [s[0] * env * (1.0 + side), s[1] * env * (1.0 - side)]
    })
}

/// A low tone that falls, with a short dull noise at its start.
fn thump(n: &mut Noise, secs: f32, hz: [f32; 2], fall: f32, noise: f32) -> Vec<Frame> {
    let mut o = Osc::default();
    let mut x = tone(secs, |t| {
        let f = hz[1] + (hz[0] - hz[1]) * (-t / (fall * 0.45)).exp();
        (o.sine(f) * hit(t, 0.002, fall) * 1.7).tanh() * close(t, secs)
    });
    let mut y = stereo(0.12, |t| n.pair().map(|v| v * hit(t, 0.0005, 0.018)));
    low(&mut y, |_| noise);
    add(&mut x, &y, 0.0, 1.4);
    x
}

fn boom(n: &mut Noise) -> Vec<Frame> {
    let mut x = thump(n, 1.9, [130.0, 38.0], 0.55, 900.0);
    let mut o = Osc::default();
    // the same an octave up, so that phones play it, too
    add(
        &mut x,
        &tone(0.9, |t| {
            (o.sine(70.0 + 160.0 * (-t / 0.05).exp()) * 2.5).tanh() * hit(t, 0.002, 0.16) * close(t, 0.9)
        }),
        0.0,
        0.4,
    );
    let mut x = room(&x, 0.55, 0.35, 1.2);
    low(&mut x, |t| 400.0 + 5000.0 * (-t / 0.12).exp());
    x
}

fn impact(n: &mut Noise) -> Vec<Frame> {
    let mut x = boom(n);
    let mut o: [Osc; 5] = Default::default();
    // low brass that dies away
    let mut brass = stereo(2.6, |t| {
        let e = hit(t, 0.012, 0.75) * close(t, 2.6);
        let v = |i: usize, o: &mut Osc| o.saw([55.0, 55.4, 82.6, 110.3, 109.6][i]) * e;
        let s: Vec<f32> = o.iter_mut().enumerate().map(|(i, o)| v(i, o)).collect();
        [s[0] + s[2] + 0.6 * s[3], s[1] + s[2] + 0.6 * s[4]]
    });
    low(&mut brass, |t| 180.0 + 2200.0 * (-t / 0.35).exp());
    add(&mut x, &brass, 0.0, 0.3);
    let mut crash = stereo(1.6, |t| n.pair().map(|v| v * hit(t, 0.001, 0.22)));
    high(&mut crash, |_| 2500.0);
    add(&mut x, &crash, 0.0, 0.16);
    room(&x, 0.8, 0.45, 2.4)
}

fn punch(n: &mut Noise) -> Vec<Frame> {
    let mut x = thump(n, 0.35, [260.0, 62.0], 0.07, 3500.0);
    let mut f = Svf::default();
    let slap = stereo(0.16, |t| {
        let e = hit(t, 0.001, 0.02) + 0.7 * hit(t - 0.012, 0.001, 0.016);
        band(&mut f, n.pair(), 1500.0, 1.2).map(|v| v * e)
    });
    add(&mut x, &slap, 0.0, 0.8);
    room(&x, 0.1, 0.18, 0.3)
}

/// Partials that aren't multiples of each other, as in metal: (times the lowest, loudness, seconds).
fn ring(secs: f32, hz: f32, parts: &[(f32, f32, f32)]) -> Vec<Frame> {
    let mut o: Vec<[Osc; 2]> = parts.iter().map(|_| Default::default()).collect();
    stereo(secs, |t| {
        let mut s = [0.0; 2];
        for (o, (f, loud, fall)) in o.iter_mut().zip(parts) {
            let e = loud * hit(t, 0.0008, *fall) * close(t, secs);
            s[0] += o[0].sine(hz * f) * e;
            s[1] += o[1].sine(hz * f * 1.0017) * e;
        }
        s
    })
}

fn metal(n: &mut Noise) -> Vec<Frame> {
    let mut x = ring(
        1.8,
        410.0,
        &[
            (1.0, 0.7, 0.35),
            (1.51, 0.8, 0.5),
            (2.33, 0.7, 0.3),
            (3.87, 0.6, 0.42),
            (5.29, 0.5, 0.22),
            (7.61, 0.4, 0.14),
            (9.83, 0.3, 0.09),
        ],
    );
    let mut tick = stereo(0.05, |t| n.pair().map(|v| v * hit(t, 0.0004, 0.006)));
    high(&mut tick, |_| 1500.0);
    add(&mut x, &tick, 0.0, 1.6);
    add(&mut x, &thump(n, 0.3, [240.0, 90.0], 0.05, 900.0), 0.0, 0.5);
    room(&x, 0.5, 0.25, 1.0)
}

fn sub_drop(_: &mut Noise) -> Vec<Frame> {
    let mut o = Osc::default();
    let mut x = tone(2.6, |t| {
        let f = 30.0 + 95.0 * (-t / 0.7).exp();
        let e = (t / 0.004).min(1.0) * (1.0 - (t / 2.6)).powf(1.3);
        (o.sine(f) * e * 1.9).tanh()
    });
    low(&mut x, |_| 700.0);
    x
}

fn riser(n: &mut Noise, secs: f32, falling: bool) -> Vec<Frame> {
    let (mut a, mut b) = (Svf::default(), Svf::default());
    let mut o: [Osc; 4] = Default::default();
    let mut x = stereo(secs, |t| {
        let x = if falling { 1.0 - t / secs } else { t / secs };
        let env = (x.powf(1.7) * 0.97 + 0.03) * if falling { (t / 0.01).min(1.0) } else { 1.0 };
        let f = 250.0 * 32f32.powf(x);
        let air = band(&mut b, band(&mut a, n.pair(), f, 0.9), f, 0.9);
        let hz = 110.0 * 4f32.powf(x);
        let v: Vec<f32> =
            o.iter_mut().enumerate().map(|(i, o)| o.saw(hz * [1.0, 1.007, 1.5, 1.507][i])).collect();
        [air[0] + 0.16 * (v[0] + v[2]), air[1] + 0.16 * (v[1] + v[3])].map(|v| v * env)
    });
    if falling {
        x = room(&x, 0.6, 0.4, 1.5);
    }
    x
}

fn tension(_: &mut Noise, secs: f32) -> Vec<Frame> {
    let mut o: [Osc; 6] = Default::default();
    let mut beat = Osc::default();
    let mut x = stereo(secs, |t| {
        let x = t / secs;
        let hz = 98.0 * 4f32.powf(x * x);
        let v: Vec<f32> = o
            .iter_mut()
            .enumerate()
            .map(|(i, o)| o.saw(hz * [1.0, 1.009, 1.189, 1.198, 2.0, 2.015][i]))
            .collect();
        // it trembles faster and faster
        let shake = 0.62 + 0.38 * beat.sine(3.0 + 17.0 * x * x);
        let env = (0.08 + 0.92 * x.powf(1.6)) * (1.0 - (1.0 - shake) * (0.3 + 0.7 * x)) * (t / 0.05).min(1.0);
        [v[0] + v[2] + 0.5 * v[4], v[1] + v[3] + 0.5 * v[5]].map(|v| v * env)
    });
    low(&mut x, |t| 260.0 * 30f32.powf(t / secs));
    room(&x, 0.4, 0.25, 0.0)
}

fn swell(n: &mut Noise) -> Vec<Frame> {
    let mut x = stereo(2.4, |t| n.pair().map(|v| v * hit(t, 0.001, 0.55)));
    high(&mut x, |_| 3200.0);
    let parts: Vec<(f32, f32, f32)> =
        (0..14).map(|i| (n.between(1.0, 5.5), 0.16, 0.8 - 0.03 * i as f32)).collect();
    add(&mut x, &ring(2.4, 1700.0, &parts), 0.0, 0.7);
    low(&mut x, |t| 2500.0 + 15_000.0 * (-t / 0.7).exp());
    let mut x = room(&x, 0.55, 0.3, 0.3);
    x.reverse();
    x
}

/// Pieces of broken sound, one after the other.
fn glitch(n: &mut Noise, secs: f32) -> Vec<Frame> {
    let mut out = vec![];
    while out.len() < len(secs) {
        let d = n.between(0.012, 0.06);
        let (kind, hz, side) = (n.between(0.0, 5.0) as i32, n.between(90.0, 2600.0), n.between(-0.7, 0.7));
        let hold = n.between(3.0, 26.0) as usize;
        let (mut o, mut kept, mut i) = (Osc::default(), 0.0, 0);
        let part = tone(d, |t| {
            i += 1;
            let fresh = i % hold == 1;
            let v = match kind {
                0 => (o.sine(hz) * 9.0).tanh() * 0.6,
                1 if fresh => n.next(),
                2 if fresh => (o.saw(hz * hold as f32) * 4.0).round() / 4.0,
                1 | 2 => kept,
                3 => o.saw(hz * (1.0 - 6.0 * t).max(0.2)),
                _ => 0.0,
            };
            kept = v;
            v * (t / 0.0006).min(1.0) * ((d - t) / 0.0006).clamp(0.0, 1.0)
        });
        let part: Vec<Frame> = part.iter().map(|s| [s[0] * (1.0 - side), s[1] * (1.0 + side)]).collect();
        let times = if kind == 4 { 1 } else { n.between(1.0, 4.0) as usize };
        (0..times).for_each(|_| out.extend(&part));
    }
    out.truncate(len(secs));
    low(&mut out, |_| 9000.0);
    out
}

/// A minor chord of saws, for sounds that something happens to.
fn chord(o: &mut [Osc; 6], speed: f32) -> Frame {
    let v: Vec<f32> = o
        .iter_mut()
        .enumerate()
        .map(|(i, o)| o.saw(speed * [110.0, 220.6, 261.6, 262.4, 329.6, 330.9][i]))
        .collect();
    [v[0] + 0.7 * (v[1] + v[2] + v[4]), v[0] + 0.7 * (v[1] + v[3] + v[5])].map(|v| v * 0.3)
}

fn stutter(n: &mut Noise) -> Vec<Frame> {
    let mut out = vec![];
    for i in 0..11 {
        // shorter and shorter
        let d = 0.13 * 0.84f32.powi(i);
        let mut o: [Osc; 6] = Default::default();
        let mut part = stereo(d, |t| {
            let e = (t / 0.001).min(1.0) * ((d * 0.72 - t) / 0.002).clamp(0.0, 1.0);
            let s = chord(&mut o, 1.0 + 0.06 * i as f32);
            [s[0] + 0.12 * n.next(), s[1] + 0.12 * n.next()].map(|v| v * e)
        });
        low(&mut part, |_| 2200.0 + 700.0 * i as f32);
        out.extend(part);
    }
    out
}

fn noise_burst(n: &mut Noise) -> Vec<Frame> {
    let (mut level, mut want, mut left) = (0.0, 0.5, 0);
    let mut x = stereo(0.9, |t| {
        if left == 0 {
            left = len(n.between(0.004, 0.05));
            want = n.between(0.0, 1.0).powi(2);
        }
        left -= 1;
        level += (want - level) * 0.02;
        let crack = if n.next() > 0.9985 { 2.0 } else { 0.0 };
        let e = (0.25 + 0.75 * level) * ((0.9 - t) / 0.08).min(1.0);
        n.pair().map(|v| (v + v.signum() * crack) * e)
    });
    high(&mut x, |_| 500.0);
    low(&mut x, |_| 7000.0);
    x
}

fn vinyl_stop(n: &mut Noise) -> Vec<Frame> {
    let mut o: [Osc; 6] = Default::default();
    let mut x = stereo(1.15, |t| {
        let speed = (1.0 - ((t - 0.1) / 1.0).clamp(0.0, 1.0)).powf(1.35);
        let s = chord(&mut o, speed);
        let e = (t / 0.004).min(1.0) * speed.powf(0.35);
        [s[0] + 0.03 * speed * n.next(), s[1] + 0.03 * speed * n.next()].map(|v| v * e)
    });
    low(&mut x, |t| 200.0 + 4300.0 * (1.0 - ((t - 0.1) / 1.0).clamp(0.0, 1.0)));
    x
}

fn rewind(n: &mut Noise) -> Vec<Frame> {
    let mut f = Svf::default();
    let (mut a, mut b, mut wow) = (Osc::default(), Osc::default(), Osc::default());
    let mut x = stereo(1.2, |t| {
        let x = t / 1.2;
        let hz = 900.0 * 3.4f32.powf(x) * (1.0 + 0.22 * wow.sine(13.0 + 14.0 * x));
        let e = (t / 0.02).min(1.0) * ((1.2 - t) / 0.03).min(1.0);
        let air = band(&mut f, n.pair(), hz * 1.4, 0.7);
        let v = 0.35 * a.sine(hz) + 0.25 * b.sine(hz * 1.62);
        [air[0] * 0.5 + v, air[1] * 0.5 + v].map(|v| v * e)
    });
    high(&mut x, |_| 400.0);
    x
}

/// Something small and hard that is touched: a short ring and a bit of noise.
fn tap(n: &mut Noise, secs: f32, hz: f32, fall: f32, noise: f32) -> Vec<Frame> {
    let mut x = ring(
        secs,
        hz,
        &[(1.0, 0.8, fall * 2.0), (1.63, 0.5, fall), (2.41, 0.3, fall * 0.7), (0.42, 0.5, fall * 1.6)],
    );
    let mut y = stereo(secs, |t| n.pair().map(|v| v * hit(t, 0.0003, fall)));
    high(&mut y, |_| hz * 0.5);
    add(&mut x, &y, 0.0, noise);
    room(&x, 0.0, 0.05, 0.05)
}

fn shutter(n: &mut Noise) -> Vec<Frame> {
    let mut x = tap(n, 0.06, 1900.0, 0.004, 1.4);
    add(&mut x, &thump(n, 0.08, [240.0, 130.0], 0.014, 2500.0), 0.0, 0.7);
    // the curtain runs, then the mirror comes back
    let mut f = Svf::default();
    let run = stereo(0.07, |t| {
        band(&mut f, n.pair(), 5200.0, 0.8).map(|v| v * (t / 0.01).min(1.0) * ((0.07 - t) / 0.03).min(1.0))
    });
    add(&mut x, &run, 0.012, 0.35);
    add(&mut x, &tap(n, 0.06, 1500.0, 0.005, 1.2), 0.085, 0.85);
    add(&mut x, &thump(n, 0.08, [200.0, 110.0], 0.016, 1800.0), 0.087, 0.7);
    room(&x, 0.0, 0.12, 0.15)
}

fn pop(_: &mut Noise) -> Vec<Frame> {
    let mut o = Osc::default();
    tone(0.11, |t| o.sine(300.0 + 900.0 * (t / 0.05).min(1.0).powi(2)) * hit(t, 0.002, 0.016))
}

fn ding(n: &mut Noise) -> Vec<Frame> {
    let mut x = ring(
        1.9,
        1318.5,
        &[(1.0, 1.0, 0.45), (2.0, 0.35, 0.3), (2.76, 0.4, 0.22), (5.4, 0.22, 0.09), (8.93, 0.1, 0.04)],
    );
    add(&mut x, &tap(n, 0.03, 4000.0, 0.002, 0.5), 0.0, 0.25);
    room(&x, 0.35, 0.18, 0.6)
}

fn sparkle(n: &mut Noise) -> Vec<Frame> {
    let mut x = vec![];
    // a scale without wrong notes, upwards in small random steps
    let scale = [0.0, 2.0, 4.0, 7.0, 9.0];
    for i in 0..18 {
        let step = i / 2 + n.between(0.0, 3.0) as usize;
        let hz = 1046.5 * ((scale[step % 5] + 12.0 * (step / 5) as f32) / 12.0).exp2();
        let mut note = ring(0.7, hz, &[(1.0, 1.0, 0.16), (2.76, 0.25, 0.06), (4.1, 0.12, 0.03)]);
        let side = n.between(-0.8, 0.8);
        note.iter_mut().for_each(|s| *s = [s[0] * (1.0 - side), s[1] * (1.0 + side)]);
        add(&mut x, &note, i as f32 * 0.045 + n.between(0.0, 0.02), n.between(0.35, 0.8));
    }
    room(&x, 0.5, 0.35, 1.2)
}

fn heartbeat(n: &mut Noise) -> Vec<Frame> {
    let mut x = vec![];
    for at in [0.0, 0.92] {
        add(&mut x, &thump(n, 0.32, [88.0, 46.0], 0.07, 260.0), at, 1.0);
        add(&mut x, &thump(n, 0.28, [100.0, 56.0], 0.05, 300.0), at + 0.27, 0.72);
    }
    let mut x = room(&x, 0.15, 0.12, 0.25);
    low(&mut x, |_| 420.0);
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::{Media, MediaId, MediaKind};

    #[test]
    fn effects_are_loud_clean_and_the_same_each_time() {
        let mut ids: Vec<_> = EFFECTS.iter().map(|e| e.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), EFFECTS.len());
        for e in EFFECTS {
            assert!(GROUPS.contains(&e.group));
            let x = e.samples();
            let top = x.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(
                x.iter().flatten().all(|v| v.is_finite()) && (0.3..=0.9).contains(&top),
                "{}: {top}",
                e.id
            );
            let secs = x.len() as f32 * DT;
            assert!((0.03..7.0).contains(&secs), "{}: {secs} s", e.id);
            // nothing starts or ends with a jump, and nothing pushes the speaker to one side
            let n = x.len();
            assert!(x[0][0].abs() < 0.02 && x[n - 1][0].abs() < 0.002, "{}", e.id);
            let mean = x.iter().map(|s| s[0]).sum::<f32>() / n as f32;
            assert!(mean.abs() < 0.012, "{}: {mean}", e.id);
            assert!(x == e.samples());
        }
    }

    #[test]
    fn whooshes_sweep_and_tails_have_no_edge() {
        let of = |id: &str| EFFECTS.iter().find(|e| e.id == id).unwrap().samples();
        // how bright a third of it is: how often it crosses zero
        let bright = |x: &[Frame], third: usize| {
            let part = &x[third * x.len() / 3..(third + 1) * x.len() / 3];
            part.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count() as f32 / part.len() as f32
        };
        let (up, down, long) = (of("whoosh-up"), of("whoosh-down"), of("whoosh-long"));
        assert!(bright(&up, 2) > 1.8 * bright(&up, 0));
        assert!(bright(&down, 0) > 1.8 * bright(&down, 2));
        assert!(bright(&long, 1) > 1.4 * bright(&long, 0) && bright(&long, 1) > 1.2 * bright(&long, 2));
        for id in ["boom", "impact-deep", "metal-hit", "ding"] {
            let x = of(id);
            let level: Vec<f32> =
                x.chunks(960).map(|c| c.iter().flatten().map(|v| v * v).sum::<f32>().sqrt()).collect();
            let most = level.iter().copied().fold(0.0, f32::max);
            let falls =
                level.windows(2).skip(level.len() / 2).all(|w| w[1] > w[0] * 0.35 || w[0] < most * 0.002);
            assert!(falls, "{id} ends with an edge");
        }
    }

    #[test]
    fn missing_ones_are_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("sounds");
        let mut p = Project::new(1920, 1080, Default::default(), 1, 1);
        for (i, path) in
            ["Q:/other/sounds/boom.wav", "Q:/other/sounds/mine.wav", "Q:/other/boom.wav"].iter().enumerate()
        {
            p.media.push(Media {
                id: MediaId(i as u64 + 1),
                path: path.into(),
                rel: None,
                name: "x".into(),
                kind: MediaKind::Audio,
                info: Default::default(),
                bin: None,
                label: Default::default(),
                mark_in: None,
                mark_out: None,
                proxy: None,
                offline: true,
                beats: None,
            });
        }
        assert_eq!(restore(&mut p, &here), 1);
        assert_eq!(p.media.iter().map(|m| m.offline).collect::<Vec<_>>(), [false, true, true]);
        let bytes = std::fs::read(&p.media[0].path).unwrap();
        assert!(p.media[0].path.starts_with(&here) && bytes.starts_with(b"RIFF"));
        assert_eq!(bytes.len(), 44 + 4 * EFFECTS.iter().find(|e| e.id == "boom").unwrap().samples().len());
    }
}
