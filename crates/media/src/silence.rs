//! Pauses in speech, to cut them out.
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
}
