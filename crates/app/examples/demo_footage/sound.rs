//! The sound of the demo footage: wind, waves, a city, and a small piece of music.

use std::f32::consts::{PI, TAU};
use std::path::Path;

use anyhow::Result;

use crate::draw::{Rng, fft, smooth};

const RATE: usize = 48000;

type Stereo = Vec<[f32; 2]>;

/// A WAV file with 16 bits.
pub fn write(to: &Path, sound: &Stereo) -> Result<()> {
    let size = sound.len() as u32 * 4;
    let mut out = Vec::with_capacity(size as usize + 44);
    out.extend(b"RIFF");
    out.extend((size + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    for v in [1u16, 2] {
        out.extend(v.to_le_bytes());
    }
    for v in [RATE as u32, RATE as u32 * 4] {
        out.extend(v.to_le_bytes());
    }
    for v in [4u16, 16] {
        out.extend(v.to_le_bytes());
    }
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for v in sound.iter().flatten() {
        out.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    Ok(std::fs::write(to, out)?)
}

fn time(i: usize) -> f32 {
    i as f32 / RATE as f32
}

/// Noise between two frequencies that gets quieter upwards by `tilt`; its peak is 1.
fn noise(n: usize, seed: u64, low: f32, high: f32, tilt: f32) -> Vec<f32> {
    let mut r = Rng::new(seed);
    let size = n.next_power_of_two();
    let mut a: Vec<[f32; 2]> = (0..size)
        .map(|k| {
            let f = k.min(size - k) as f32 * RATE as f32 / size as f32 + 1e-6;
            let v = smooth(low * 0.6, low, f) * (1.0 - smooth(high, high * 1.6, f)) / (f / low).powf(tilt);
            [r.normal() * v, r.normal() * v]
        })
        .collect();
    fft(&mut a);
    let peak = a[..n].iter().fold(1e-9f32, |m, v| m.max(v[0].abs()));
    a[..n].iter().map(|v| v[0] / peak).collect()
}

pub fn ambient(name: &str, secs: u32) -> Stereo {
    let n = secs as usize * RATE;
    let side = |ch: u64| -> Vec<f32> {
        let c = ch as f32;
        let mut r = Rng::new(5 + ch);
        let mut a: Vec<f32> = match name {
            "sunset_ocean" => {
                let (low, high) =
                    (noise(n, 1 + ch, 70.0, 1400.0, 0.6), noise(n, 3 + ch, 1500.0, 7000.0, 0.5));
                let swell = |i| 0.3 + 0.7 * (time(i) * TAU / 4.6 + c * 0.3).sin().max(0.0).powi(2);
                (0..n).map(|i| low[i] * swell(i) + high[i] * swell(i).powi(3) * 0.35).collect()
            }
            "city_night" => {
                let (low, high) = (noise(n, 1 + ch, 40.0, 500.0, 0.9), noise(n, 3 + ch, 500.0, 2500.0, 0.5));
                (0..n).map(|i| low[i] + high[i] * 0.12 + (TAU * 110.0 * time(i)).sin() * 0.04).collect()
            }
            _ => {
                let gust = |t: f32| 0.6 + 0.4 * (t * 0.9 + c).sin() * (t * 0.37 + 1.0).sin();
                noise(n, 1 + ch, 60.0, 800.0, 0.8)
                    .iter()
                    .enumerate()
                    .map(|(i, v)| v * gust(time(i)))
                    .collect()
            }
        };
        if name == "forest_fog" {
            a.iter_mut().for_each(|v| *v *= 0.55);
            for _ in 0..secs {
                let at = (r.range(0.3, secs as f32 - 1.0) * RATE as f32) as usize;
                let len = (r.range(0.07, 0.16) * RATE as f32) as usize;
                let (f, bend, loud) = (r.range(2600.0, 4600.0), r.range(-6000.0, 9000.0), r.range(0.08, 0.3));
                for i in 0..len {
                    let s = time(i);
                    let shape = 0.5 - 0.5 * (TAU * i as f32 / len as f32).cos();
                    a[at + i] += (TAU * (f * s + bend * s * s)).sin() * shape * loud;
                }
            }
        }
        if name == "northern_lights" {
            for f in [146.8, 220.0, 293.7] {
                for (i, v) in a.iter_mut().enumerate() {
                    let t = time(i);
                    *v += (TAU * (f + c * 0.4) * t).sin() * 0.07 * (1.0 + (t * 0.5 + f).sin());
                }
            }
        }
        let fade = |t: f32| smooth(0.0, 0.8, t) * smooth(0.0, 0.8, secs as f32 - t) * 0.22;
        a.iter().enumerate().map(|(i, v)| v * fade(time(i))).collect()
    };
    side(0).into_iter().zip(side(1)).map(|(l, r)| [l, r]).collect()
}

/// A note: its harmonics, how fast it comes and how fast it fades.
fn tone(midi: f32, secs: f32, attack: f32, decay: f32, harmonics: &[f32]) -> Vec<f32> {
    let f = 440.0 * 2f32.powf((midi - 69.0) / 12.0);
    let at = |i: usize| {
        let s = time(i);
        let a: f32 =
            harmonics.iter().enumerate().map(|(k, h)| h * (TAU * f * (k + 1) as f32 * s).sin()).sum();
        a * (s / attack).min(1.0) * (-s / decay).exp() * ((secs - s) / 0.05).min(1.0)
    };
    (0..(secs * RATE as f32) as usize).map(at).collect()
}

/// Four chords over a light beat, 96 beats a minute.
pub fn music(secs: usize) -> Stereo {
    let n = secs * RATE;
    let mut out: Stereo = vec![[0.0; 2]; n + RATE * 3];
    let mut put = |at: f32, sound: &[f32], pan: f32, gain: f32| {
        let at = (at * RATE as f32) as usize;
        for (to, v) in out.iter_mut().skip(at).zip(sound) {
            to[0] += v * gain * (1.0 - pan.max(0.0));
            to[1] += v * gain * (1.0 + pan.min(0.0));
        }
    };
    let fading = |a: Vec<f32>, over: f32| -> Vec<f32> {
        a.iter().enumerate().map(|(i, v)| v * (-time(i) / over).exp()).collect()
    };
    let drum = |i| TAU * (48.0 * time(i) + 55.0 * 0.04 * (1.0 - (-time(i) / 0.04).exp()));
    let kick = fading((0..RATE / 3).map(|i| drum(i).sin()).collect(), 0.13);
    let snare = fading(noise(RATE / 3, 7, 900.0, 6000.0, 0.1), 0.07);
    let hat = fading(noise(RATE / 12, 8, 7000.0, 15000.0, 0.0), 0.018);
    let chords: [(f32, [f32; 4]); 4] = [
        (48.0, [60.0, 64.0, 67.0, 71.0]),
        (45.0, [57.0, 60.0, 64.0, 67.0]),
        (41.0, [57.0, 60.0, 65.0, 69.0]),
        (43.0, [59.0, 62.0, 67.0, 69.0]),
    ];
    let full = [1.0, 0.35, 0.12];
    let beat = 60.0 / 96.0;
    let bar = beat * 4.0;
    for b in 0..(secs as f32 / bar) as usize + 1 {
        let at = b as f32 * bar;
        let (root, notes) = chords[b % 4];
        for note in notes {
            for (detune, pan) in [(-0.07, -0.5), (0.07, 0.5)] {
                put(at, &tone(note + detune, bar + 0.4, 0.45, 3.5, &full), pan, 0.045);
            }
        }
        for (k, i) in [0, 1, 2, 3, 2, 1, 2, 3].into_iter().enumerate() {
            let when = at + k as f32 * beat / 2.0;
            let pan = 0.35 * ((k + b) as f32).sin();
            put(when, &tone(notes[i] + 12.0, 0.6, 0.005, 0.16, &full), pan, if b > 0 { 0.09 } else { 0.05 });
            if b > 0 {
                put(when, &hat, 0.3, if k % 2 == 1 { 0.07 } else { 0.035 });
            }
        }
        for k in [0.0, 1.5, 2.0, 3.5] {
            put(at + k * beat, &tone(root - 12.0, beat * 0.9, 0.01, 0.5, &[1.0, 0.2]), 0.0, 0.17);
        }
        if b > 0 {
            for k in [0.0, 2.0, if b % 2 == 1 { 2.75 } else { 2.0 }] {
                put(at + k * beat, &kick, 0.0, 0.34);
            }
            for k in [1.0, 3.0] {
                put(at + k * beat, &snare, 0.1, 0.13);
            }
        }
    }
    out.truncate(n);
    let peak = out.iter().flatten().fold(1e-9f32, |m, v| m.max(v.abs()));
    for (i, v) in out.iter_mut().enumerate() {
        let t = time(i);
        let end = 0.5 + 0.5 * (PI * smooth(secs as f32 - 2.5, secs as f32, t)).cos();
        *v = v.map(|v| v / peak * 0.8 * smooth(0.0, 1.0, t) * end);
    }
    out
}
