//! The maths of grading: looks, copying a grade, automatic balance and matching two pictures.
use qedit_core::{Effect, EffectKind, Group, Prop, Props, Time};
use serde::{Deserialize, Serialize};

/// A ready-made look: its name and the numbers it sets.
pub type Look = (&'static str, &'static [(Prop, f64)]);

use Prop::*;

/// The built-in looks, also listed in the effects library.
pub const LOOKS: &[Look] = &[
    ("Vivid", &[(Contrast, 12.0), (Saturation, 22.0), (Vibrance, 18.0)]),
    ("Warm", &[(Temperature, 28.0), (Tint, 6.0), (Saturation, 8.0)]),
    ("Cold", &[(Temperature, -30.0), (Contrast, 6.0)]),
    ("Black and white", &[(Saturation, -100.0), (Contrast, 10.0)]),
    ("Faded", &[(Contrast, -25.0), (Exposure, 0.15), (Saturation, -20.0)]),
    ("Night", &[(Exposure, -0.6), (Contrast, 10.0), (Temperature, -30.0)]),
    ("Old film", &[(Saturation, -65.0), (Temperature, 55.0), (Contrast, -8.0), (Grain, 30.0), (Vignette, 25.0)]),
    ("Cinematic", &[(Contrast, 18.0), (Highlights, -20.0), (Shadows, -8.0), (Saturation, -8.0), (LiftB, 0.05), (GainR, 0.04), (Vignette, 18.0)]),
    ("Teal and orange", &[(LiftB, 0.12), (LiftG, 0.02), (LiftR, -0.08), (GainR, 0.12), (GainB, -0.1), (Contrast, 10.0)]),
    ("Faded film", &[(Contrast, -18.0), (Blacks, 25.0), (Saturation, -20.0), (Grain, 18.0), (LiftG, 0.02)]),
    ("Noir", &[(Saturation, -100.0), (Contrast, 38.0), (Blacks, -15.0), (Vignette, 40.0), (Grain, 12.0)]),
    ("Warm evening", &[(Temperature, 35.0), (Tint, 10.0), (GammaR, 0.05), (Highlights, -15.0), (Vibrance, 15.0)]),
    ("Cold morning", &[(Temperature, -24.0), (Shadows, 15.0), (Contrast, -6.0), (Saturation, -10.0), (GainB, 0.05)]),
    ("Punchy", &[(Contrast, 28.0), (Vibrance, 35.0), (Blacks, -12.0), (Sharpen, 20.0)]),
    ("Bright and airy", &[(Exposure, 0.35), (Shadows, 28.0), (Contrast, -10.0), (Highlights, -10.0)]),
    ("Moody", &[(Exposure, -0.35), (Saturation, -20.0), (Contrast, 12.0), (LiftB, 0.04), (Vignette, 30.0)]),
    ("Bleach bypass", &[(Saturation, -55.0), (Contrast, 40.0), (Highlights, -10.0)]),
    ("Golden hour", &[(Temperature, 22.0), (GainR, 0.06), (GainG, 0.02), (LiftR, 0.03), (Saturation, 10.0)]),
];

/// A look somebody saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnLook {
    pub name: String,
    pub values: Vec<(Prop, f64)>,
}

/// Whether a setting belongs to the grade (colour, wheels, detail).
pub fn graded(p: Prop) -> bool {
    matches!(p.group(), Group::Color | Group::Wheels | Group::Detail)
}

/// Replaces the grade of `props` by a look at `strength` percent.
pub fn apply_look(props: &mut Props, look: &[(Prop, f64)], strength: f64) {
    props.0.retain(|p, _| !graded(*p));
    for &(p, v) in look {
        let d = p.default();
        props.set(p, Time::ZERO, d + (v - d) * strength / 100.0);
    }
}

/// Everything that makes up the colour of a clip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grading {
    pub props: Props,
    pub luts: Vec<Effect>,
}

impl Grading {
    pub fn of(props: &Props, effects: &[Effect]) -> Grading {
        let mut own = props.clone();
        own.0.retain(|p, _| graded(*p));
        let luts = effects.iter().filter(|e| e.kind == EffectKind::Lut).cloned().collect();
        Grading { props: own, luts }
    }

    /// Puts it on a clip in place of what it had.
    pub fn put(&self, props: &mut Props, effects: &mut Vec<Effect>) {
        props.0.retain(|p, _| !graded(*p));
        props.0.extend(self.props.0.clone());
        effects.retain(|e| e.kind != EffectKind::Lut);
        effects.extend(self.luts.iter().cloned());
    }
}

/// What is measured of a picture: per channel, 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub mean: [f64; 3],
    pub spread: [f64; 3],
    /// Brightness below which 0.5 % and 99.5 % of the pixels are.
    pub low: f64,
    pub high: f64,
}

impl Stats {
    /// Of RGBA pixels; transparent ones don't count.
    pub fn of(rgba: &[u8]) -> Stats {
        let (mut sum, mut square, mut n) = ([0.0f64; 3], [0.0f64; 3], 0.0f64);
        let mut histogram = [0u32; 256];
        for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 127) {
            for c in 0..3 {
                let v = p[c] as f64 / 255.0;
                sum[c] += v;
                square[c] += v * v;
            }
            let y = 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
            histogram[(y.round() as usize).min(255)] += 1;
            n += 1.0;
        }
        if n == 0.0 {
            return Stats::default();
        }
        let at = |share: f64| {
            let mut seen = 0.0;
            let found = histogram.iter().position(|&c| {
                seen += c as f64;
                seen >= share * n
            });
            found.unwrap_or(255) as f64 / 255.0
        };
        let mean = sum.map(|s| s / n);
        let spread = [0, 1, 2].map(|c| (square[c] / n - mean[c] * mean[c]).max(0.0).sqrt());
        Stats { mean, spread, low: at(0.005), high: at(0.995) }
    }
}

/// Wheel settings that make every channel `a * x + b` (see `Grade::numbers` in the renderer).
pub fn linear(a: [f64; 3], b: [f64; 3]) -> Props {
    let mut props = Props::default();
    let lifts = [LiftR, LiftG, LiftB];
    let gains = [GainR, GainG, GainB];
    for c in 0..3 {
        let up = (a[c] + b[c]).max(0.05);
        props.set(gains[c], Time::ZERO, up.log2());
        props.set(lifts[c], Time::ZERO, b[c] / up / 0.4);
    }
    props
}

/// A gentle automatic grade: black and white points towards the ends, a colour cast half removed.
pub fn auto(s: &Stats) -> Props {
    let stretch = (0.93 / (s.high - s.low).max(0.05)).clamp(0.9, 1.35);
    let offset = (0.03 - stretch * s.low).clamp(-0.1, 0.05);
    let grey = 0.2126 * s.mean[0] + 0.7152 * s.mean[1] + 0.0722 * s.mean[2];
    let cast = s.mean.map(|m| (grey.max(0.01) / m.max(0.01)).sqrt().clamp(0.88, 1.12));
    linear(cast.map(|g| stretch * g), cast.map(|g| offset * g))
}

/// The grade that brings a picture measured as `from` close to one measured as `to`.
pub fn matching(from: &Stats, to: &Stats) -> Props {
    let a = [0, 1, 2].map(|c| (to.spread[c].max(0.02) / from.spread[c].max(0.02)).clamp(0.6, 1.6));
    let b = [0, 1, 2].map(|c| (to.mean[c] - a[c] * from.mean[c]).clamp(-0.3, 0.3));
    linear(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(colors: &[[u8; 3]]) -> Vec<u8> {
        colors.iter().flat_map(|c| [c[0], c[1], c[2], 255].repeat(100)).collect()
    }

    #[test]
    fn stats_and_auto() {
        let s = Stats::of(&flat(&[[60, 50, 40], [180, 150, 120]]));
        assert!((s.mean[0] - 120.0 / 255.0).abs() < 1e-9 && s.low < s.high);
        let p = auto(&s);
        // warm picture: blue is raised more than red
        assert!(p.at(GainB, Time::ZERO) > p.at(GainR, Time::ZERO));
    }

    #[test]
    fn matching_itself_changes_nothing_and_strength_scales() {
        let s = Stats::of(&flat(&[[20, 90, 40], [200, 150, 220]]));
        let p = matching(&s, &s);
        for prop in [LiftR, GainG, GainB] {
            assert!(p.at(prop, Time::ZERO).abs() < 1e-6);
        }
        let mut q = Props::default();
        apply_look(&mut q, &[(Saturation, -100.0)], 40.0);
        assert_eq!(q.at(Saturation, Time::ZERO), -40.0);
    }
}
