//! How loud sound is (ITU-R BS.1770 / EBU R128) and the gain that brings it to a target.
use crate::{RATE, Sound};
use anyhow::{Result, bail};
use qedit_core::Time;
use std::sync::atomic::{AtomicBool, Ordering};

/// What "auto volume" aims for, in LUFS: as loud as speech in most online videos.
pub const TARGET: f64 = -16.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    /// Gated integrated loudness in LUFS. None for silence and for less than 0.4 s.
    pub integrated: Option<f64>,
    /// Estimated true peak (4x oversampled) in dBTP; negative infinity for digital silence.
    pub true_peak: f64,
}

/// Hands the samples of a range to `f` in blocks, waiting for what is still being decoded. The range
/// is clipped to the file.
pub(crate) fn scan(
    sound: &dyn Sound,
    from: Time,
    to: Time,
    cancel: &AtomicBool,
    mut f: impl FnMut(&[[f32; 2]]),
) -> Result<()> {
    let mut buf = vec![[0.0f32; 2]; RATE as usize];
    let (mut at, mut to) = (from.samples(RATE).max(0), to.samples(RATE));
    while at < to {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        let mut end = to.min(at + buf.len() as i64);
        sound.wait(end);
        if let Some(e) = sound.error() {
            bail!("The sound could not be read: {e}");
        }
        if let Some(n) = sound.len() {
            to = to.min(n);
            end = end.min(n);
        }
        if end <= at {
            break;
        }
        let block = &mut buf[..(end - at) as usize];
        sound.read(at, block);
        f(block);
        at = end;
    }
    Ok(())
}

/// One second order filter stage (transposed direct form II).
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The K weighting of BS.1770 at 48 kHz: a high shelf, then a high pass.
fn k_weighting() -> [Biquad; 2] {
    [
        Biquad {
            b: [1.53512485958697, -2.69169618940638, 1.19839281085285],
            a: [-1.69065929318241, 0.73248077421585],
            z: [0.0; 2],
        },
        Biquad { b: [1.0, -2.0, 1.0], a: [-1.99004745483398, 0.99007225036621], z: [0.0; 2] },
    ]
}

const TAPS: usize = 12;

/// Windowed sinc filters for the three points between two samples.
fn interpolators() -> [[f32; TAPS]; 3] {
    std::array::from_fn(|p| {
        let frac = (p + 1) as f64 / 4.0;
        let mut h: [f64; TAPS] = std::array::from_fn(|i| {
            let x = i as f64 - (TAPS / 2 - 1) as f64 - frac;
            let px = std::f64::consts::PI * x;
            px.sin() / px * (0.5 + 0.5 * (px / (TAPS / 2) as f64).cos())
        });
        let sum: f64 = h.iter().sum();
        h.iter_mut().for_each(|v| *v /= sum);
        h.map(|v| v as f32)
    })
}

fn lufs(energy: f64) -> f64 {
    -0.691 + 10.0 * energy.log10()
}

/// Integrated loudness from the mean square of every 100 ms: 400 ms blocks overlapping by 75 %, an
/// absolute gate at -70 LUFS and a relative one 10 LU under what is left.
fn gated(steps: &[f64]) -> Option<f64> {
    let blocks: Vec<f64> = steps.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
    let above = |gate: f64| {
        let (sum, n) = blocks.iter().filter(|&&e| lufs(e) > gate).fold((0.0, 0), |(s, n), e| (s + e, n + 1));
        (n > 0).then(|| lufs(sum / n as f64))
    };
    above((above(-70.0)? - 10.0).max(-70.0))
}

/// Measures a range of a sound (times in the sound's own time).
pub fn measure(sound: &dyn Sound, from: Time, to: Time, cancel: &AtomicBool) -> Result<Loudness> {
    let step = RATE as usize / 10;
    let mut filters = [k_weighting(), k_weighting()];
    let (mut steps, mut sum, mut n) = (Vec::new(), 0.0, 0);
    let fir = interpolators();
    // each sample is written twice, so that the latest TAPS always lie in one piece
    let mut hist = [[0.0f32; TAPS * 2]; 2];
    let (mut pos, mut peak) = (0, 0.0f32);
    scan(sound, from, to, cancel, |block| {
        for s in block {
            for ch in 0..2 {
                let [shelf, high] = &mut filters[ch];
                let y = high.run(shelf.run(f64::from(s[ch])));
                sum += y * y;
                hist[ch][pos] = s[ch];
                hist[ch][pos + TAPS] = s[ch];
                peak = peak.max(s[ch].abs());
                let last = &hist[ch][pos + 1..pos + 1 + TAPS];
                for h in &fir {
                    peak = peak.max(h.iter().zip(last).map(|(a, b)| a * b).sum::<f32>().abs());
                }
            }
            pos = (pos + 1) % TAPS;
            n += 1;
            if n == step {
                steps.push(sum / step as f64);
                (sum, n) = (0.0, 0);
            }
        }
    })?;
    Ok(Loudness { integrated: gated(&steps), true_peak: 20.0 * f64::from(peak).log10() })
}

/// The volume in dB (one decimal, -60 to +12) that brings this to `target` LUFS. None if it is too
/// quiet (under -60 LUFS) or too short to tell.
pub fn auto_gain(loudness: &Loudness, target: f64) -> Option<f64> {
    let i = loudness.integrated.filter(|&i| i > -60.0)?;
    Some(((target - i).clamp(-60.0, 12.0) * 10.0).round() / 10.0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Tools, command};

    /// Sound that is already all in memory.
    pub(crate) struct Mem(pub Vec<[f32; 2]>);
    impl Sound for Mem {
        fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool {
            for (i, o) in out.iter_mut().enumerate() {
                *o = *self.0.get((at + i as i64) as usize).unwrap_or(&[0.0; 2]);
            }
            true
        }
        fn wait(&self, _: i64) {}
        fn len(&self) -> Option<i64> {
            Some(self.0.len() as i64)
        }
    }

    #[test]
    fn agrees_with_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("a.f32");
        // loud, quiet (under the relative gate) and silent stretches, different in both channels
        let mut seed = 1u32;
        let sound: Vec<[f32; 2]> = (0..RATE * 20)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let t = i as f32 / RATE as f32;
                let level = [0.5, 0.02, 0.0, 0.2][(t / 3.0) as usize % 4];
                let noise = (seed >> 8) as f32 / (1 << 23) as f32 - 1.0;
                [level * (t * 6283.0).sin(), level * 0.4 * noise]
            })
            .collect();
        let bytes: Vec<u8> = sound.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(&raw, bytes).unwrap();
        let out = command(&Tools::get().unwrap().ffmpeg, false)
            .args(["-hide_banner", "-nostats", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i"])
            .arg(&raw)
            .args(["-af", "ebur128=framelog=quiet:peak=true", "-f", "null", "-"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        let value = |key: &str| -> f64 {
            log.rsplit_once(key).unwrap().1.split_whitespace().next().unwrap().parse().unwrap()
        };
        let got = measure(&Mem(sound), Time::ZERO, Time::MAX, &AtomicBool::new(false)).unwrap();
        let i = got.integrated.unwrap();
        assert!((i - value("I:")).abs() < 0.2, "{i} {log}");
        assert!((got.true_peak - value("Peak:")).abs() < 0.3, "{} {log}", got.true_peak);
        assert_eq!(auto_gain(&got, TARGET), Some(((TARGET - i).min(12.0) * 10.0).round() / 10.0));
    }

    #[test]
    fn silence_has_no_loudness_and_cancel_stops() {
        let quiet = Mem(vec![[0.0; 2]; RATE as usize]);
        let got = measure(&quiet, Time::ZERO, Time::SECOND, &AtomicBool::new(false)).unwrap();
        assert_eq!((got.integrated, auto_gain(&got, TARGET)), (None, None));
        assert!(measure(&quiet, Time::ZERO, Time::SECOND, &AtomicBool::new(true)).is_err());
    }
}
