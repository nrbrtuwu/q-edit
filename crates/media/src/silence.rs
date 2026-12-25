//! Pauses in speech (to cut them out) and beats in music (to cut to).
use crate::loudness::scan;
use crate::{RATE, Sound};
use anyhow::Result;
use qedit_core::{Fps, Time};
use std::sync::atomic::AtomicBool;

/// Loudness values per second in `levels`.
pub const LEVELS_PER_SEC: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PauseOptions {
    /// A pause stays under this, in dB of full scale (-48 to -6).
    pub quieter_than: f64,
    /// Shortest pause, in seconds.
    pub longer_than: f64,
    /// Seconds kept before and after speech.
    pub keep: f64,
}

impl Default for PauseOptions {
    fn default() -> PauseOptions {
        PauseOptions { quieter_than: -35.0, longer_than: 0.6, keep: 0.12 }
    }
}

/// The loudest sample (both channels mixed) of every 10 ms of a range, 0 to 255.
pub fn levels(sound: &dyn Sound, from: Time, to: Time, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let step = (RATE / LEVELS_PER_SEC) as usize;
    let (mut out, mut peak, mut n) = (Vec::new(), 0.0f32, 0);
    scan(sound, from, to, cancel, |block| {
        for s in block {
            peak = peak.max(((s[0] + s[1]) * 0.5).abs());
            n += 1;
            if n == step {
                out.push((peak * 255.0).min(255.0) as u8);
                (peak, n) = (0.0, 0);
            }
        }
    })?;
    Ok(out)
}

/// A threshold between the noise and the voice of these levels; None if they are less than 10 dB
/// apart (keep the default then).
pub fn suggested_threshold(levels: &[u8]) -> Option<f64> {
    let mut sorted = levels.to_vec();
    sorted.sort_unstable();
    let at = |q: f64| {
        let v = *sorted.get((sorted.len() as f64 * q) as usize)?;
        Some(20.0 * (f64::from(v.max(1)) / 255.0).log10())
    };
    let (low, high) = (at(0.1)?, at(0.9)?);
    (high - low > 10.0).then(|| (low + (high - low) * 0.35).clamp(-45.0, -12.0).round())
}

/// The ranges to cut, counted from the first level: where it stays quiet long enough, shortened by
/// `keep` where sound comes before or after. To leave a stretch alone (a gap between clips), give it
/// level 255.
pub fn quiet_parts(levels: &[u8], o: &PauseOptions) -> Vec<(Time, Time)> {
    let rate = f64::from(LEVELS_PER_SEC);
    let limit = 255.0 * 10f64.powf(o.quieter_than / 20.0);
    let least = (o.longer_than.max(2.0 * o.keep + 0.05) * rate).round().max(1.0) as usize;
    let mut out = vec![];
    let mut from = 0;
    for i in 0..=levels.len() {
        if i < levels.len() && f64::from(levels[i]) < limit {
            continue;
        }
        if i - from >= least {
            let a = from as f64 / rate + if from > 0 { o.keep } else { 0.0 };
            let b = i as f64 / rate - if i < levels.len() { o.keep } else { 0.0 };
            if b - a >= 0.05 {
                out.push((Time::from_secs(a), Time::from_secs(b)));
            }
        }
        from = i + 1;
    }
    out
}

/// Shrinks ranges (timeline time) to whole frames, so that picture and sound are cut alike.
pub fn on_frames(ranges: &[(Time, Time)], fps: Fps) -> Vec<(Time, Time)> {
    ranges
        .iter()
        .map(|&(a, b)| (fps.time(fps.frame(a - Time(1)) + 1), fps.floor(b + Time(1))))
        .filter(|(a, b)| b > a)
        .collect()
}

/// In-place radix 2 FFT; the length is a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (ws, wc) = (-std::f32::consts::TAU / len as f32).sin_cos();
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for a in start..start + len / 2 {
                let b = a + len / 2;
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
        }
        len *= 2;
    }
}

const WINDOW: usize = 1024;
const HOP: usize = 512;

/// The times of the beats of music, in the sound's own time: spectral flux, the tempo from its
/// autocorrelation (60 to 200 per minute), then the chain of strong onsets that best keeps it.
/// Empty for silence and for less than a few seconds.
pub fn beats(sound: &dyn Sound, cancel: &AtomicBool) -> Result<Vec<Time>> {
    let hann: Vec<f32> =
        (0..WINDOW).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()).collect();
    // half a window of silence in front, so that flux[i] belongs to sample i * HOP
    let mut mono = vec![0.0f32; WINDOW / 2];
    let (mut last, mut flux) = (vec![0.0f32; WINDOW / 2], Vec::new());
    scan(sound, Time::ZERO, Time::MAX, cancel, |block| {
        mono.extend(block.iter().map(|s| (s[0] + s[1]) * 0.5));
        let mut at = 0;
        while at + WINDOW <= mono.len() {
            let mut re: Vec<f32> = mono[at..at + WINDOW].iter().zip(&hann).map(|(a, b)| a * b).collect();
            let mut im = vec![0.0; WINDOW];
            fft(&mut re, &mut im);
            let mut rise = 0.0;
            for k in 0..WINDOW / 2 {
                let m = (1.0 + 10.0 * re[k].hypot(im[k])).ln();
                rise += (m - last[k]).max(0.0);
                last[k] = m;
            }
            flux.push(rise);
            at += HOP;
        }
        mono.drain(..at);
    })?;
    let frames = track(&flux, RATE as f32 / HOP as f32);
    Ok(frames.into_iter().map(|i| Time::from_samples((i * HOP) as i64, RATE)).collect())
}

/// Beat positions (indices) in an onset strength curve with `rate` values per second.
fn track(flux: &[f32], rate: f32) -> Vec<usize> {
    let n = flux.len();
    let (short, long) = ((rate * 60.0 / 200.0) as usize, (rate * 60.0 / 60.0) as usize);
    if n < long * 3 {
        return vec![];
    }
    // onsets stand out from their surroundings
    let half = (rate * 0.5) as usize;
    let mut sum = vec![0.0f64];
    for &v in flux {
        sum.push(sum[sum.len() - 1] + f64::from(v));
    }
    let mut on: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
            (flux[i] - ((sum[b] - sum[a]) / (b - a) as f64) as f32).max(0.0)
        })
        .collect();
    let dev = (on.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
    if dev < 1e-3 {
        return vec![];
    }
    on.iter_mut().for_each(|v| *v /= dev);
    let like = |lag: usize| (lag..n).map(|i| on[i] * on[i - lag]).sum::<f32>() / (n - lag) as f32;
    let scores: Vec<f32> = (short - 1..=long + 1).map(like).collect();
    // around 120 per minute is preferred, which settles the half / double tempo question
    let weighted = |i: usize| {
        let octaves = ((short - 1 + i) as f32 / (rate * 0.5)).log2();
        scores[i] * (-0.5 * (octaves / 0.9).powi(2)).exp()
    };
    let best = (1..scores.len() - 1).max_by(|&a, &b| weighted(a).total_cmp(&weighted(b))).unwrap_or(1);
    let (l, m, r) = (scores[best - 1], scores[best], scores[best + 1]);
    let bend = l - 2.0 * m + r;
    let shift = if bend < 0.0 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    let period = (short - 1 + best) as f32 + shift;

    let (mut score, mut back) = (on.clone(), vec![usize::MAX; n]);
    for i in 0..n {
        let from = i.saturating_sub((period * 2.0) as usize);
        let to = i.saturating_sub((period * 0.5) as usize);
        let mut prev: Option<(f32, usize)> = None;
        for (j, &before) in score.iter().enumerate().take(to).skip(from) {
            let v = before - 100.0 * ((i - j) as f32 / period).ln().powi(2);
            if prev.is_none_or(|p| v > p.0) {
                prev = Some((v, j));
            }
        }
        if let Some((v, j)) = prev.filter(|p| p.0 > 0.0) {
            score[i] += v;
            back[i] = j;
        }
    }
    let tail = n.saturating_sub(period as usize);
    let mut i = (tail..n).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap_or(n - 1);
    let mut out = vec![i];
    while back[i] != usize::MAX {
        i = back[i];
        out.push(i);
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loudness::tests::Mem;

    fn tone(sound: &mut [[f32; 2]], from: f64, to: f64, level: f32) {
        let (a, b) = ((from * 48000.0) as usize, (to * 48000.0) as usize);
        for (i, s) in sound[a..b].iter_mut().enumerate() {
            *s = [level * (i as f32 * 0.13).sin(); 2];
        }
    }

    #[test]
    fn pauses_keep_a_margin_around_speech() {
        let mut s = vec![[0.0; 2]; 48000 * 6];
        tone(&mut s, 1.0, 2.0, 0.5);
        tone(&mut s, 2.3, 3.0, 0.5);
        tone(&mut s, 5.0, 6.0, 0.5);
        let l = levels(&Mem(s), Time::ZERO, Time::MAX, &AtomicBool::new(false)).unwrap();
        assert_eq!(l.len(), 600);
        let t = Time::from_secs;
        let o = PauseOptions::default();
        assert_eq!(quiet_parts(&l, &o), [(t(0.0), t(0.88)), (t(3.12), t(4.88))]);
        assert_eq!(suggested_threshold(&l), Some(-33.0));
        assert_eq!(on_frames(&quiet_parts(&l, &o), Fps::new(25, 1)), [(t(0.0), t(0.88)), (t(3.12), t(4.88))]);
        assert_eq!(on_frames(&[(t(0.01), t(0.99))], Fps::new(10, 1)), [(t(0.1), t(0.9))]);
    }

    #[test]
    fn beats_follow_a_click_track() {
        // 100 per minute, the first click at 0.25 s
        let mut s = vec![[0.0; 2]; 48000 * 12];
        for k in 0..19 {
            let at = 0.25 + 0.6 * f64::from(k);
            // a drum-like hit: sudden start, dying away
            let first = (at * 48000.0).round() as usize;
            for (i, v) in s[first..first + 9600].iter_mut().enumerate() {
                *v = [0.8 * (i as f32 * 0.13).sin() * (-(i as f32) / 1200.0).exp(); 2];
            }
        }
        let found = beats(&Mem(s), &AtomicBool::new(false)).unwrap();
        assert!(found.len() >= 18, "{found:?}");
        for b in found {
            let k = ((b.secs() - 0.25) / 0.6).round();
            assert!((b.secs() - 0.25 - 0.6 * k).abs() < 0.03, "{}", b.secs());
        }
        assert!(beats(&Mem(vec![[0.0; 2]; 48000 * 8]), &AtomicBool::new(false)).unwrap().is_empty());
    }
}
