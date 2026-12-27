//! Finds the beat of music: where every beat is, how strong it is, which one begins a bar, the hits of the bass drum and
//! the drops. And, for edits cut to it, where in a video the most happens.
use crate::store::sound_filters;
use crate::{Cancel, Program, art, cache, ffmpeg};
use anyhow::{Result, bail};
use qedit_core::edit::Lively;
use qedit_core::{Beat, Beats, Media, MediaKind, Time, paths};
use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::path::{Path, PathBuf};

/// Samples per second that are listened to; what is above 11 kHz says nothing new.
const RATE: usize = 22_050;
/// 46 ms are looked at at once, every 6 ms.
const WINDOW: usize = 1024;
const HOP: usize = 128;
/// Looks per second.
const FRAMES: f64 = RATE as f64 / HOP as f64;
/// Energy is also kept in steps of 3 ms, to tell exactly when a hit begins.
const FINE: usize = 64;

/// Something found out about a file, kept in the cache until the file changes.
fn kept<T: Serialize + DeserializeOwned>(file: &Path, make: impl FnOnce() -> Result<T>) -> Result<T> {
    if let Some(found) = fs::read(file).ok().and_then(|d| serde_json::from_slice(&d).ok()) {
        cache::touch(file);
        return Ok(found);
    }
    let made = make()?;
    if let Err(e) = paths::write_file(file, &serde_json::to_vec(&made)?) {
        log::warn!("{}: {e}", file.display());
    }
    Ok(made)
}

fn place(media: &Media, what: &str) -> PathBuf {
    paths::cache_dir().join("beats").join(format!("{}_{what}", art::name(media)))
}

/// The beats of an audio stream; without any for speech, silence and less than a few seconds. Reads all of the sound,
/// which takes about a second for a song, unless it was done before.
pub fn find_beats(media: &Media, stream: u32, cancel: &Cancel, progress: impl Fn(f64)) -> Result<Beats> {
    // a new number whenever finding gets better
    kept(&place(media, &format!("{stream}.beats1")), || {
        let i = &media.info;
        let mut c = ffmpeg(true)?;
        c.args(["-copyts", "-vn", "-i"]).arg(&media.path).args(["-map", &format!("0:a:{stream}"), "-af"]);
        let mono = format!("aresample={RATE},aformat=sample_fmts=s16:channel_layouts=mono");
        c.arg(sound_filters(i, stream, i.start) + "," + &mono).args(["-f", "s16le", "pipe:1"]);
        let mut program = Program::start(c, cancel)?;
        let (mut ear, mut data) = (Ear::new(), vec![0u8; 1 << 17]);
        let all = (i.dur.secs() * RATE as f64).max(1.0);
        loop {
            let got = program.fill(&mut data);
            cancel.check()?;
            ear.hear(data[..got].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0));
            progress(ear.heard as f64 / all);
            if got < data.len() {
                break;
            }
        }
        if ear.heard == 0 {
            program.finish()?;
            bail!("there is no sound in it");
        }
        Ok(Beats { stream, ..ear.beats() })
    })
}

/// How much moves in a video, a few times a second. Looks at tiny pictures only, and in long files only at the key pictures.
/// None for pictures.
pub fn lively(media: &Media, cancel: &Cancel) -> Result<Option<Lively>> {
    const LONG: f64 = 180.0;
    const SIZE: usize = 32 * 18;
    if media.kind != MediaKind::Video {
        return Ok(None);
    }
    let secs = media.info.dur.secs();
    let rate = if secs > LONG { 1.0 } else { 8.0 };
    kept(&place(media, "lively1"), || {
        let mut c = ffmpeg(true)?;
        if secs > LONG {
            c.args(["-skip_frame", "nokey"]);
        }
        c.arg("-an").arg("-i").arg(&media.path).args(["-map", "0:v:0"]);
        // the mean of large fields, so that noise doesn't count as movement
        c.args([
            "-vf",
            &format!(
                "fps={rate}:start_time={:.6},scale=32:18:flags=area,format=gray",
                media.info.start.secs()
            ),
        ]);
        c.args(["-f", "rawvideo", "pipe:1"]);
        let mut program = Program::start(c, cancel)?;
        let (mut now, mut last) = (vec![0u8; SIZE], vec![]);
        let mut change = vec![];
        while program.fill(&mut now) == SIZE {
            cancel.check()?;
            let sum: u32 = now.iter().zip(&last).map(|(a, b): (&u8, &u8)| a.abs_diff(*b) as u32).sum();
            change.push(sum as f32 / SIZE as f32 / 255.0);
            last.clone_from(&now);
        }
        if change.is_empty() {
            program.finish()?;
            bail!("there is no picture in it");
        }
        Ok(look(&change, rate))
    })
    .map(Some)
}

/// `change`: the mean difference of each picture to the one before, from 0 to 1.
fn look(change: &[f32], rate: f64) -> Lively {
    let n = change.len();
    let half = rate.ceil() as usize;
    let around = |i: usize| {
        let mut near: Vec<f32> = change[i.saturating_sub(half)..(i + half + 1).min(n)].to_vec();
        near.sort_by(f32::total_cmp);
        near[near.len() / 2]
    };
    // a cut changes far more than what moves around it
    let cut = |i: usize| i > 0 && change[i] > 0.09 && change[i] > 4.0 * around(i);
    let cuts: Vec<usize> = (0..n).filter(|&i| cut(i)).collect();
    let calm: Vec<f32> =
        (0..n).map(|i| if i == 0 || cuts.contains(&i) { around(i) } else { change[i] }).collect();
    let mut sorted = calm.clone();
    sorted.sort_by(f32::total_cmp);
    let top = sorted[(n * 95 / 100).min(n - 1)].max(0.004);
    Lively {
        rate,
        moves: calm.iter().map(|v| (v / top).min(1.0)).collect(),
        cuts: cuts.iter().map(|&i| Time::from_secs((i as f64 - 0.5) / rate)).collect(),
    }
}

/// In-place FFT of WINDOW values.
struct Fft {
    turn: Vec<(f32, f32)>,
    order: Vec<u16>,
}

impl Fft {
    fn new() -> Fft {
        let bits = WINDOW.trailing_zeros();
        let turn = |k: usize| (-std::f32::consts::TAU * k as f32 / WINDOW as f32).sin_cos();
        Fft {
            turn: (0..WINDOW / 2).map(turn).map(|(s, c)| (c, s)).collect(),
            order: (0..WINDOW as u32).map(|i| (i.reverse_bits() >> (32 - bits)) as u16).collect(),
        }
    }
    fn run(&self, v: &mut [(f32, f32)]) {
        for (i, &j) in self.order.iter().enumerate() {
            if i < j as usize {
                v.swap(i, j as usize);
            }
        }
        let mut half = 1;
        while half < WINDOW {
            let step = WINDOW / 2 / half;
            for part in v.chunks_exact_mut(half * 2) {
                let (low, high) = part.split_at_mut(half);
                for ((a, b), &(c, s)) in low.iter_mut().zip(high).zip(self.turn.iter().step_by(step)) {
                    let t = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            half *= 2;
        }
    }
}

/// Listens to a sound piece by piece and keeps what matters: how much new sound begins at every moment.
struct Ear {
    fft: Fft,
    hann: Vec<f32>,
    /// First and last bin of each band.
    bands: Vec<(usize, usize)>,
    /// Samples that are still needed; begins with half a window of silence, so that look i is around sample i * HOP.
    buf: Vec<f32>,
    heard: usize,
    /// Loudness of the bands in the last looks.
    before: [Vec<f32>; LAG],
    looks: usize,
    /// How much got louder, all bands and the bass alone.
    rise: Vec<f32>,
    bass: Vec<f32>,
    /// Energy of the bass at each look.
    low: Vec<f32>,
    fine: Vec<f32>,
    part: (f32, usize),
}

/// An attack is compared with what was this many looks before it.
const LAG: usize = 3;
/// Bands up to this one are the bass drum (below about 140 Hz).
const BASS: usize = 3;

impl Ear {
    fn new() -> Ear {
        let per = RATE as f64 / WINDOW as f64;
        let mut edges: Vec<usize> = (0..=30)
            .map(|i| 32.0 * (10_000.0f64 / 32.0).powf(i as f64 / 30.0))
            .map(|f| (f / per).round() as usize)
            .collect();
        edges.dedup();
        let bands: Vec<(usize, usize)> = edges.windows(2).map(|w| (w[0], w[1])).collect();
        let tau = std::f32::consts::TAU;
        Ear {
            fft: Fft::new(),
            hann: (0..WINDOW).map(|i| 0.5 - 0.5 * (tau * i as f32 / WINDOW as f32).cos()).collect(),
            before: std::array::from_fn(|_| vec![0.0; bands.len()]),
            bands,
            buf: vec![0.0; WINDOW / 2],
            heard: 0,
            looks: 0,
            rise: vec![],
            bass: vec![],
            low: vec![],
            fine: vec![],
            part: (0.0, 0),
        }
    }

    fn hear(&mut self, sound: impl Iterator<Item = f32>) {
        let from = self.buf.len();
        self.buf.extend(sound);
        self.heard += self.buf.len() - from;
        for v in &self.buf[from..] {
            self.part = (self.part.0 + v * v, self.part.1 + 1);
            if self.part.1 == FINE {
                self.fine.push(self.part.0 / FINE as f32);
                self.part = (0.0, 0);
            }
        }
        self.look();
    }

    /// Two windows at a time: they are real, so one transform does both.
    fn look(&mut self) {
        let mut at = 0;
        let mut v = vec![(0.0f32, 0.0f32); WINDOW];
        while at + WINDOW + HOP <= self.buf.len() {
            let (a, b) = (&self.buf[at..at + WINDOW], &self.buf[at + HOP..at + HOP + WINDOW]);
            for (((v, a), b), h) in v.iter_mut().zip(a).zip(b).zip(&self.hann) {
                *v = (a * h, b * h);
            }
            self.fft.run(&mut v);
            for second in [false, true] {
                let size = |k: usize| {
                    let (x, y) = (v[k], v[WINDOW - k]);
                    let (re, im) = if second { (x.1 + y.1, y.0 - x.0) } else { (x.0 + y.0, x.1 - y.1) };
                    (re * re + im * im) * 0.25
                };
                let (mut rise, mut bass, mut low) = (0.0, 0.0, 0.0);
                for (i, &(a, b)) in self.bands.iter().enumerate() {
                    // 1 = a tone as loud as can be
                    let e = (a..b).map(size).sum::<f32>() * (4.0 / WINDOW as f32).powi(2);
                    let loud = (1.0 + 300.0 * e.sqrt()).ln();
                    let was = std::mem::replace(&mut self.before[self.looks % LAG][i], loud);
                    let up = (loud - was).max(0.0);
                    rise += up;
                    if i < BASS {
                        bass += up;
                        low += e;
                    }
                }
                self.rise.push(rise);
                self.bass.push(bass);
                self.low.push(low);
                self.looks += 1;
            }
            at += 2 * HOP;
        }
        self.buf.drain(..at);
    }

    /// Everything heard so far, put together.
    fn beats(mut self) -> Beats {
        let sum: f32 = self.fine.iter().sum();
        self.hear(std::iter::repeat_n(0.0, WINDOW + HOP));
        self.heard -= WINDOW + HOP;
        let n = self.rise.len();
        let mean = (sum / self.fine.len().max(1) as f32).sqrt();
        if n < (3.0 * FRAMES) as usize || mean < 1e-4 {
            return Beats::default();
        }
        let sharp = smooth(&stand_out(&self.rise), 1.5);
        let even = level(&sharp);
        let Some(period) = tempo(&even) else { return Beats::default() };
        let chain = grid(&even, period);
        let Some((mut places, period)) = settle(&chain, &even) else { return Beats::default() };
        // on into the calm start and end, where nothing says where the beat is
        let quiet = (mean * 0.01).powi(2).max(1e-9);
        let per_look = HOP / FINE;
        let first = self.fine.iter().position(|&e| e > quiet).unwrap_or(0) as f64 / per_look as f64;
        let last = self.fine.iter().rposition(|&e| e > quiet).unwrap_or(0) as f64 / per_look as f64;
        while places[0] - period > first - 0.2 * period {
            places.insert(0, places[0] - period);
        }
        while places[places.len() - 1] + period < last {
            places.push(places[places.len() - 1] + period);
        }
        places.retain(|&t| t > (first - 0.2 * period).max(-0.02 * FRAMES) && t < last + 0.1 * period);
        if places.len() < 4 {
            return Beats::default();
        }
        let near = |v: &[f32], t: f64, by: usize| {
            let i = t.round().max(0.0) as usize;
            v[i.saturating_sub(by).min(n)..(i + by + 1).min(n)].iter().copied().fold(0.0, f32::max)
        };
        let punch = smooth(&stand_out(&self.bass), 1.5);
        let tops = |v: &[f32]| -> Vec<f32> { places.iter().map(|&t| near(v, t, 6)).collect() };
        let (all, low) = (tops(&sharp), tops(&punch));
        let drums = low.iter().sum::<f32>() > 0.06 * all.iter().sum::<f32>();
        let (all, low) = (parts_of_most(&all), parts_of_most(&low));
        let strength: Vec<f32> = all.iter().zip(&low).map(|(a, b)| (0.6 * a + 0.4 * b).min(1.0)).collect();
        // a look at a hit is loudest a bit before the hit itself: the same bit for all of them
        let mut late: Vec<f64> = places
            .iter()
            .zip(&all)
            .filter(|(_, s)| **s > 0.5)
            .filter_map(|(&t, _)| Some(self.attack(t)? - t))
            .collect();
        late.sort_by(f64::total_cmp);
        let late = late.get(late.len() / 2).copied().unwrap_or(2.0);
        let time = |t: f64| Time::from_secs((t + late).max(0.0) / FRAMES);

        let drops = self.drops(&places);
        let first = bar(&strength, &low, drums, &drops);
        let mut kicks: Vec<f64> = peaks(&punch, 0.3, (0.12 * FRAMES) as usize);
        for k in &mut kicks {
            // what is nearly on a beat is on it
            if let Some(b) = places.iter().find(|b| (**b - *k).abs() < 0.04 * FRAMES) {
                *k = *b;
            }
        }
        let beats: Vec<Beat> = places
            .iter()
            .zip(&strength)
            .map(|(&t, &s)| Beat { t: time(t), strength: (s * 100.0).round() / 100.0 })
            .collect();
        Beats {
            stream: 0,
            bpm: (60.0 * FRAMES / period * 100.0).round() / 100.0,
            first,
            beats,
            kicks: kicks.into_iter().map(time).collect(),
            drops: drops.into_iter().map(|i| time(places[i])).collect(),
        }
    }

    /// Where the energy rises most right after look t, in looks.
    fn attack(&self, t: f64) -> Option<f64> {
        let per = (HOP / FINE) as f64;
        let from = ((t - 1.0) * per).round().max(4.0) as usize;
        let to = (from + (0.055 * RATE as f64 / FINE as f64) as usize).min(self.fine.len().checked_sub(4)?);
        let sum = |a: usize, b: usize| self.fine[a..b].iter().sum::<f32>() + 1e-7;
        let rise = |i: usize| (sum(i, i + 4) / sum(i - 4, i)).ln();
        let best = (from..to).max_by(|&a, &b| rise(a).total_cmp(&rise(b)))?;
        (rise(best) > 0.35).then_some(best as f64 / per)
    }

    /// The beats at which it gets loud after a calm part: much more bass, or much more of everything.
    fn drops(&self, places: &[f64]) -> Vec<usize> {
        const BAR: usize = 4;
        let n = places.len();
        let per = HOP / FINE;
        let db = |v: f32| 10.0 * v.max(1e-9).log10();
        let mean = |v: &[f32], a: f64, b: f64| {
            let (a, b) = ((a.max(0.0) as usize).min(v.len()), (b.max(0.0) as usize).min(v.len()));
            v[a..b.max(a)].iter().sum::<f32>() / (b - a).max(1) as f32
        };
        let part =
            |i: usize| (places[i], places.get(i + 1).copied().unwrap_or(places[i] * 2.0 - places[i - 1]));
        let loud: Vec<(f32, f32)> = (1..n)
            .map(|i| {
                let (a, b) = part(i);
                (mean(&self.low, a, b), mean(&self.fine, a * per as f64, b * per as f64))
            })
            .collect();
        let of = |a: usize, b: usize| {
            let s = &loud[a..b];
            let sum = s.iter().fold((0.0, 0.0), |x, y| (x.0 + y.0, x.1 + y.1));
            (db(sum.0 / s.len() as f32), db(sum.1 / s.len() as f32))
        };
        if loud.len() < 6 * BAR {
            return vec![];
        }
        let most = (0..=loud.len() - 2 * BAR).map(|i| of(i, i + 2 * BAR).1).fold(f32::MIN, f32::max);
        // how much louder two bars are than the bar (or two) before
        let jump = |i: usize| {
            let (before, just, after) = (of(i - 2 * BAR, i), of(i - BAR / 2, i), of(i, i + 2 * BAR));
            let up = |a: f32, b: f32, c: f32| (c - a).min(c - b).clamp(-20.0, 20.0);
            let step = 0.5 * up(before.0, just.0, after.0) + 0.5 * up(before.1, just.1, after.1);
            if after.1 > most - 5.0 { step } else { 0.0 }
        };
        let jumps: Vec<f32> = (0..loud.len())
            .map(|i| if i >= 2 * BAR && i + 2 * BAR <= loud.len() { jump(i) } else { 0.0 })
            .collect();
        let top = |i: usize| {
            let around = &jumps[i.saturating_sub(4 * BAR)..(i + 4 * BAR).min(jumps.len())];
            jumps[i] >= 5.0 && around.iter().all(|&v| v <= jumps[i])
        };
        (0..jumps.len()).filter(|&i| top(i)).map(|i| i + 1).collect()
    }
}

/// How far each value is above the mean of the second around it.
fn stand_out(v: &[f32]) -> Vec<f32> {
    let half = (0.4 * FRAMES) as usize;
    let mut sum = vec![0.0f64];
    v.iter().for_each(|&x| sum.push(sum[sum.len() - 1] + x as f64));
    let mean = |i: usize| {
        let (a, b) = (i.saturating_sub(half), (i + half + 1).min(v.len()));
        ((sum[b] - sum[a]) / (b - a) as f64) as f32
    };
    v.iter().enumerate().map(|(i, x)| (x - mean(i)).max(0.0)).collect()
}

fn smooth(v: &[f32], sigma: f32) -> Vec<f32> {
    let reach = (sigma * 3.0).ceil() as i64;
    let bell: Vec<f32> = (-reach..=reach).map(|i| (-0.5 * (i as f32 / sigma).powi(2)).exp()).collect();
    let all: f32 = bell.iter().sum();
    let at = |i: i64| if i < 0 { 0.0 } else { v.get(i as usize).copied().unwrap_or(0.0) };
    (0..v.len() as i64)
        .map(|i| bell.iter().enumerate().map(|(k, b)| b * at(i + k as i64 - reach)).sum::<f32>() / all)
        .collect()
}

/// Calm parts count as much as loud ones, but noise in near silence doesn't.
fn level(v: &[f32]) -> Vec<f32> {
    let step = (FRAMES / 2.0) as usize;
    let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
    let all = rms(v).max(1e-6);
    let around = |i: usize| rms(&v[i.saturating_sub(step * 8)..(i + step * 8).min(v.len())]).max(all * 0.15);
    let marks: Vec<f32> = (0..=v.len() / step + 1).map(|i| around((i * step).min(v.len()))).collect();
    v.iter()
        .enumerate()
        .map(|(i, x)| {
            let (k, f) = (i / step, (i % step) as f32 / step as f32);
            x / (marks[k] * (1.0 - f) + marks[k + 1] * f)
        })
        .collect()
}

/// Music is at least this much like itself one or four beats later; speech isn't.
const SURE: f32 = 0.12;

/// Looks from one beat to the next: the distance at which the sound is most like itself, also twice and four times as far on.
/// Around 125 a minute is preferred, which settles whether a beat or every second one is meant.
fn tempo(v: &[f32]) -> Option<f64> {
    let (short, long) = ((FRAMES * 60.0 / 210.0) as usize, (FRAMES * 60.0 / 55.0) as usize);
    let n = v.len();
    // around its mean, or every distance would look a bit like a tempo
    let mean = v.iter().sum::<f32>() / n as f32;
    let v: Vec<f32> = v.iter().map(|x| x - mean).collect();
    let like: Vec<f32> = (0..=long * 4 + 4)
        .map(|lag| {
            if lag + 50 < n {
                v.iter().zip(&v[lag..]).map(|(a, b)| a * b).sum::<f32>() / (n - lag) as f32
            } else {
                0.0
            }
        })
        .collect();
    let around = |lag: usize, by: usize| like[lag - by..=lag + by].iter().copied().fold(0.0, f32::max);
    let score = |lag: usize| {
        let octaves = (lag as f64 / (FRAMES * 60.0 / 128.0)).log2();
        let same = like[lag] + around(lag * 2, 1) + around(lag * 4, 2);
        same * (-0.5 * (octaves / 0.9).powi(2)).exp() as f32
    };
    let best = (short..=long).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    let far = (best * 4 - 3..=best * 4 + 3).max_by(|&a, &b| like[a].total_cmp(&like[b]))?;
    log::debug!("beats: {best} looks, alike {:.2} and {:.2}", like[best] / like[0], like[far] / like[0]);
    if like[best].max(like[far]) < SURE * like[0] {
        return None;
    }
    if like[far] < 0.5 * like[best] {
        return Some(best as f64);
    }
    let (l, m, r) = (like[far - 1], like[far], like[far + 1]);
    let bend = l - 2.0 * m + r;
    let shift = if bend < 0.0 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    Some((far as f64 + shift as f64) / 4.0)
}

/// The chain of strong looks that keeps the distance best.
fn grid(v: &[f32], period: f64) -> Vec<usize> {
    let n = v.len();
    let (near, far) = ((period * 0.6) as usize, (period * 1.7) as usize);
    let cost: Vec<f32> = (0..=far).map(|d| 80.0 * ((d.max(1) as f64 / period).ln() as f32).powi(2)).collect();
    let (mut score, mut back) = (v.to_vec(), vec![usize::MAX; n]);
    for i in near..n {
        let mut best = (f32::MIN, usize::MAX);
        for d in near..=far.min(i) {
            let s = score[i - d] - cost[d];
            if s > best.0 {
                best = (s, i - d);
            }
        }
        if best.0 > 0.0 {
            score[i] += best.0;
            back[i] = best.1;
        }
    }
    let mut i =
        (n.saturating_sub(period as usize)..n).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap_or(0);
    let mut out = vec![i];
    while back[i] != usize::MAX {
        i = back[i];
        out.push(i);
    }
    out.reverse();
    out
}

/// Beats from the chain without its trembling: on one even grid if the song keeps its tempo, as nearly all that is made with
/// a computer does, else each on a line through its neighbours. With the mean distance.
fn settle(chain: &[usize], v: &[f32]) -> Option<(Vec<f64>, f64)> {
    let n = chain.len();
    if n < 4 {
        return None;
    }
    // the exact place of each peak, and how much it says
    let points: Vec<(f64, f64)> = chain
        .iter()
        .map(|&i| {
            let (a, b) = (i.saturating_sub(4), (i + 5).min(v.len()));
            let (mut sum, mut all) = (0.0, 0.0);
            for (k, &x) in v.iter().enumerate().take(b).skip(a) {
                (sum, all) = (sum + (x * x) as f64 * k as f64, all + (x * x) as f64);
            }
            if all > 1e-6 { (sum / all, all.sqrt().min(4.0)) } else { (i as f64, 0.0) }
        })
        .collect();
    // the straight line through points a..b, each with its own weight
    let line = |a: usize, b: usize, weight: &dyn Fn(usize) -> f64| -> Option<(f64, f64)> {
        let (mut w, mut x, mut y, mut xx, mut xy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, p) in points.iter().enumerate().take(b).skip(a) {
            let (k, i) = (p.1 * weight(i), i as f64);
            (w, x, y, xx, xy) = (w + k, x + k * i, y + k * p.0, xx + k * i * i, xy + k * i * p.0);
        }
        let d = w * xx - x * x;
        (d > 1e-6).then_some(((y * xx - x * xy) / d, (w * xy - x * y) / d))
    };
    let (mut at, mut step) = line(0, n, &|_| 1.0)?;
    for _ in 0..4 {
        // again without what is far off
        let far = |i: usize| (points[i].0 - at - step * i as f64).abs();
        let (a, s) = line(0, n, &|i| 1.0 / (1.0 + (far(i) / 3.0).powi(4)))?;
        (at, step) = (a, s);
    }
    let sure: Vec<f64> = points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.1 > 0.8)
        .map(|(i, p)| (p.0 - at - step * i as f64).abs())
        .collect();
    let off = sure.iter().filter(|d| **d > 0.022 * FRAMES).count();
    if off * 12 <= sure.len() {
        return Some(((0..n).map(|i| at + step * i as f64).collect(), step));
    }
    let own = |i: usize| {
        let (a, b) = (i.saturating_sub(5), (i + 6).min(n));
        let fit = line(a, b, &|k| 1.0 - k.abs_diff(i) as f64 / 6.0);
        fit.map_or(points[i].0, |(at, step)| at + step * i as f64)
    };
    let mut all: Vec<f64> = (0..n).map(own).collect();
    all.dedup_by(|b, a| *b - *a < 0.3 * step);
    Some((all, step))
}

/// Each value as a part of the strongest ones (few of them may be stronger still).
fn parts_of_most(v: &[f32]) -> Vec<f32> {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let top = s.get(s.len() * 9 / 10).copied().unwrap_or(0.0).max(1e-6);
    v.iter().map(|x| (x / top).min(1.0)).collect()
}

/// Which of the first four beats begins a bar. The bass drum is on the first and third, the snare on the others, whether
/// there is a bass drum with it or not; music without drums has its accents on the first. Drops nearly always come with a new
/// bar.
fn bar(strength: &[f32], bass: &[f32], drums: bool, drops: &[usize]) -> usize {
    // bar by bar, so that loud parts don't decide alone
    let every = |v: &[f32]| {
        let bars = v.as_chunks::<4>().0.iter().map(|b| (b, b.iter().sum::<f32>())).filter(|b| b.1 > 1.0);
        let (n, sum) =
            bars.fold((0, [0.0; 4]), |(n, s), (b, all)| (n + 1, std::array::from_fn(|k| s[k] + b[k] / all)));
        sum.map(|v| 4.0 * v / n.max(1) as f32)
    };
    let (s, b) = (every(strength), every(bass));
    let pair = |v: &[f32; 4], k: usize| (v[k] + v[(k + 2) % 4]) / 2.0;
    let score = |k: usize| {
        let snare = if drums { -0.4 } else { 0.5 };
        let own = 0.5 * (s[k] - pair(&s, k)) + 0.5 * (b[k] - pair(&b, k));
        let drops = drops.iter().filter(|&&d| d % 4 == k).count().min(2) as f32;
        pair(&b, k) + snare * pair(&s, k) + own + 0.3 * drops
    };
    // the first one unless another is clearly better
    (1..4).fold(0, |best, k| if score(k) > score(best) + 0.04 { k } else { best })
}

/// Places of peaks higher than `part` of the highest ones, at least `apart` from each other.
fn peaks(v: &[f32], part: f32, apart: usize) -> Vec<f64> {
    let mut all: Vec<usize> = (1..v.len().saturating_sub(1))
        .filter(|&i| v[i] > 0.0 && v[i] >= v[i - 1] && v[i] > v[i + 1])
        .collect();
    let mut heights: Vec<f32> = all.iter().map(|&i| v[i]).collect();
    heights.sort_by(f32::total_cmp);
    let top = heights.get(heights.len() * 95 / 100).copied().unwrap_or(0.0);
    all.retain(|&i| v[i] > part * top && v[i] > 0.05);
    all.retain(|&i| v[i.saturating_sub(apart)..(i + apart).min(v.len())].iter().all(|x| *x <= v[i]));
    all.into_iter().map(|i| i as f64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{ff, q};

    /// A song to test with, at the rate of the ear.
    struct Song {
        sound: Vec<f32>,
        seed: u32,
    }
    impl Song {
        fn new(secs: f64) -> Song {
            Song { sound: vec![0.0; (secs * RATE as f64) as usize], seed: 7 }
        }
        fn noise(&mut self) -> f32 {
            self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.seed >> 8) as f32 / (1 << 23) as f32 - 1.0
        }
        /// `tone` Hz (0 = noise), dying away within `long` seconds.
        fn hit(&mut self, at: f64, tone: f32, long: f32, level: f32) {
            let from = (at * RATE as f64).round() as usize;
            for i in 0..(long * 5.0 * RATE as f32) as usize {
                let t = i as f32 / RATE as f32;
                let v = if tone > 0.0 { (t * tone * std::f32::consts::TAU).sin() } else { self.noise() };
                if let Some(s) = self.sound.get_mut(from + i) {
                    *s += v * level * (-t / long).exp();
                }
            }
        }
        fn pad(&mut self, level: f32) {
            for i in 0..self.sound.len() {
                let t = i as f32 / RATE as f32;
                let v = [220.0f32, 277.2, 329.6]
                    .map(|f| (t * f * std::f32::consts::TAU).sin())
                    .iter()
                    .sum::<f32>();
                self.sound[i] += v / 3.0 * level;
            }
        }
        fn beats(&self) -> Beats {
            let mut ear = Ear::new();
            self.sound.chunks(5000).for_each(|c| ear.hear(c.iter().copied()));
            ear.beats()
        }
    }

    /// Every beat found is within 25 ms of a real one, and none of the real ones is missing.
    fn on_time(b: &Beats, bpm: f64, first: f64, last: f64) {
        assert!((b.bpm / bpm - 1.0).abs() < 0.01, "{} instead of {bpm}", b.bpm);
        let step = 60.0 / bpm;
        for t in &b.beats {
            let k = ((t.t.secs() - first) / step).round();
            assert!((t.t.secs() - first - k * step).abs() < 0.025, "{bpm}: {} is {k}", t.t.secs());
        }
        let n = b.beats.iter().filter(|t| t.t.secs() > first - 0.03 && t.t.secs() < last + 0.03).count();
        assert_eq!(n, ((last - first) / step + 1e-6) as usize + 1, "{bpm}: {:?}", b.beats.first());
    }

    #[test]
    fn clicks_at_any_tempo() {
        for (bpm, first) in [(90.0, 0.31), (128.0, 0.0), (174.0, 0.12)] {
            let mut s = Song::new(30.0);
            let n = ((29.5 - first) * bpm / 60.0) as usize;
            for i in 0..=n {
                s.hit(first + i as f64 * 60.0 / bpm, 1500.0, 0.02, 0.6);
            }
            let b = s.beats();
            on_time(&b, bpm, first, first + n as f64 * 60.0 / bpm);
            assert!(b.beats.iter().all(|b| b.strength > 0.5));
        }
    }

    #[test]
    fn a_song_with_a_drop() {
        // a calm start with pad and hats, then drums: a kick on every beat, hats between them, snares on 2 and 4
        for bpm in [90.0, 128.0, 174.0] {
            let step = 60.0 / bpm;
            let first = 0.4;
            let mut s = Song::new(first + 72.0 * step);
            s.pad(0.05);
            for i in 0..72 {
                let t = first + i as f64 * step;
                s.hit(t, 0.0, 0.01, 0.04);
                s.hit(t + step / 2.0, 0.0, 0.01, 0.03);
                if i >= 32 {
                    s.hit(t, 60.0, 0.09, if i % 4 == 0 { 0.7 } else { 0.5 });
                    s.hit(t + step / 2.0, 0.0, 0.02, 0.12);
                    if i % 2 == 1 {
                        s.hit(t, 0.0, 0.05, 0.25);
                    }
                }
            }
            let b = s.beats();
            on_time(&b, bpm, first, first + 71.0 * step);
            assert_eq!(b.drops.len(), 1, "{bpm}: {:?}", b.drops);
            assert!((b.drops[0].secs() - first - 32.0 * step).abs() < 0.03, "{bpm}: {:?}", b.drops);
            let bar = (b.beats[b.first].t.secs() - first) / (4.0 * step);
            assert!((bar - bar.round()).abs() < 0.05, "{bpm}: a bar at {bar}");
            assert_eq!(b.kicks.len(), 40, "{bpm}: {:?}", b.kicks);
            let mean = |r: std::ops::Range<usize>| {
                b.beats[r.clone()].iter().map(|b| b.strength).sum::<f32>() / r.len() as f32
            };
            assert!(mean(0..30) < 0.6 * mean(34..70), "{} {}", mean(0..30), mean(34..70));
        }
    }

    #[test]
    fn drums_that_are_not_on_every_beat() {
        // steps of a quarter beat: kick, snare, hats; a break at 174, trap at 140, a rock beat at 100, house at 124
        let kinds: [(f64, &[usize], &[usize], usize); 4] = [
            (174.0, &[0, 10], &[4, 12], 2),
            (140.0, &[0, 7, 10], &[8], 1),
            (100.0, &[0, 8, 10], &[4, 12], 2),
            (124.0, &[0, 4, 8, 12], &[4, 12], 2),
        ];
        for (bpm, kick, snare, hat) in kinds {
            let mut s = Song::new(40.0);
            s.pad(0.05);
            let step = 15.0 / bpm;
            for i in 0..(39.0 / step) as usize {
                let t = 0.2 + i as f64 * step;
                if kick.contains(&(i % 16)) {
                    s.hit(t, 55.0, 0.1, 0.6);
                }
                if snare.contains(&(i % 16)) {
                    s.hit(t, 0.0, 0.06, 0.3);
                    s.hit(t, 190.0, 0.05, 0.3);
                }
                if i % hat == 0 {
                    s.hit(t, 0.0, 0.015, 0.08);
                }
            }
            let b = s.beats();
            // half or twice of it is right as well
            let times = b.bpm / bpm;
            assert!(
                [0.5, 1.0, 2.0].iter().any(|x| (times / x - 1.0).abs() < 0.01),
                "{} instead of {bpm}",
                b.bpm
            );
            for t in &b.beats {
                let k = ((t.t.secs() - 0.2) / (2.0 * step)).round();
                assert!((t.t.secs() - 0.2 - k * 2.0 * step).abs() < 0.025, "{bpm}: {} is {k}", t.t.secs());
            }
            let bar = (b.beats[b.first].t.secs() - 0.2) / (4.0 * step);
            let even = (bar - bar.round()).abs() < 0.1 && bar.round() as i64 % 2 == 0;
            assert!(even || times < 0.9, "{bpm}: a bar at {bar}");
        }
    }

    #[test]
    fn a_band_that_gets_faster_is_followed() {
        let (mut t, mut real) = (0.5, vec![]);
        let mut s = Song::new(42.0);
        while t < 41.0 {
            real.push(t);
            s.hit(t, if real.len() % 2 == 1 { 70.0 } else { 0.0 }, 0.06, 0.5);
            t += 60.0 / (100.0 + 14.0 * t / 41.0);
        }
        let b = s.beats();
        for r in &real[1..real.len() - 1] {
            let off = b.beats.iter().map(|b| (b.t.secs() - r).abs()).fold(f64::MAX, f64::min);
            assert!(off < 0.03, "{r}: {off}");
        }
        assert!(b.beats.len().abs_diff(real.len()) <= 1);
    }

    #[test]
    fn nothing_in_silence() {
        assert_eq!(Song::new(8.0).beats(), Beats::default());
        assert_eq!(Song::new(0.5).beats(), Beats::default());
    }

    #[test]
    fn files_are_read_once_and_in_step() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("song.m4a");
        // 120 a minute, the sound beginning a quarter of a second after the picture
        let beep = "aevalsrc='if(lt(mod(t,0.5),0.04),sin(2*PI*900*t)*exp(-60*mod(t,0.5)),0)':s=48000:d=20";
        ff(&format!("-f lavfi -i {beep} -af adelay=250:all=1 -c:a aac {}", q(&file)));
        let media = crate::art::tests::media(&file);
        let b = find_beats(&media, 0, &Cancel::new(), |_| ()).unwrap();
        on_time(&b, 120.0, 0.25, 19.75);
        assert!(place(&media, "0.beats1").is_file());
        assert_eq!(find_beats(&media, 0, &Cancel::new(), |_| ()).unwrap(), b);
        fs::remove_file(place(&media, "0.beats1")).unwrap();
    }

    #[test]
    fn the_most_lively_part() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("v.mp4");
        // grey for 3 s, a cut, a pattern that moves for 2 s, then stands still
        ff(&format!(
            "-f lavfi -i color=gray:s=160x90:r=24:d=3 -f lavfi -i testsrc2=s=160x90:r=24:d=2,scroll=h=0.003 -filter_complex \
             [1:v]tpad=stop_mode=clone:stop_duration=3[b];[0:v][b]concat=n=2:v=1[v] -map [v] -pix_fmt yuv420p {}",
            q(&file)
        ));
        let media = crate::art::tests::media(&file);
        let l = lively(&media, &Cancel::new()).unwrap().unwrap();
        fs::remove_file(place(&media, "lively1")).unwrap();
        assert_eq!(l.rate, 8.0);
        assert_eq!(l.cuts.len(), 1, "{l:?}");
        assert!((l.cuts[0].secs() - 3.0).abs() < 0.13, "{l:?}");
        let mean = |a: f64, b: f64| {
            let s = &l.moves[(a * 8.0) as usize..(b * 8.0) as usize];
            s.iter().sum::<f32>() / s.len() as f32
        };
        assert!(mean(3.3, 4.8) > 0.4 && mean(0.0, 2.8) < 0.05 && mean(5.5, 7.8) < 0.05, "{l:?}");
    }
}
