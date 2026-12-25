//! The colour settings of a clip and how they become numbers for the shader (shaders/draw.wgsl).
use qedit_core::{Prop, Props, Time};

const FIRST: usize = Prop::Exposure as usize;
const COUNT: usize = Prop::Grain as usize - FIRST + 1;

/// All colour, wheel and detail settings at one moment; 0 = untouched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade([f32; COUNT]);

impl Default for Grade {
    fn default() -> Grade {
        Grade([0.0; COUNT])
    }
}

/// What the shader gets, see `Draw` in draw.wgsl.
pub(crate) struct Numbers {
    pub flags: u32,
    pub gain: [f32; 3],
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub tone: [f32; 4],
    pub ends: [f32; 4],
    pub chroma: [f32; 4],
}

pub(crate) const GAINS: u32 = 2;
pub(crate) const CURVE: u32 = 4;
pub(crate) const CHROMA: u32 = 8;

impl Grade {
    pub fn of(props: &Props, t: Time) -> Grade {
        let mut g = Grade::default();
        for (p, x) in props.0.range(Prop::Exposure..=Prop::Grain) {
            g.0[*p as usize - FIRST] = x.at(t) as f32;
        }
        g
    }
    pub fn get(&self, p: Prop) -> f32 {
        self.0[p as usize - FIRST]
    }
    pub fn set(&mut self, p: Prop, v: f32) {
        self.0[p as usize - FIRST] = v;
    }

    /// Everything but sharpness, vignette and grain. Gains work on gamma encoded values, where
    /// doubling the light is a factor of 2^(1/2.2).
    pub(crate) fn numbers(&self) -> Numbers {
        let v = |p: Prop| self.get(p) / 100.0;
        // temperature and tint: a grey stays as bright as it was
        let (warm, tint) = (v(Prop::Temperature), v(Prop::Tint));
        let mut gain = [(0.22 * warm).exp2(), (-0.16 * tint).exp2(), (-0.34 * warm).exp2()];
        let grey = 0.2126 * gain[0] + 0.7152 * gain[1] + 0.0722 * gain[2];
        let light = (self.get(Prop::Exposure) / 2.2).exp2();
        gain = gain.map(|g| g / grey * light);

        let wheel = |y: Prop| {
            let at = y as usize - FIRST;
            [1, 2, 3].map(|c| self.0[at] + self.0[at + c])
        };
        let lift = wheel(Prop::LiftY).map(|x| 0.4 * x);
        let gamma = wheel(Prop::GammaY).map(|x| (-x).exp2());
        let up = wheel(Prop::GainY).map(f32::exp2);
        // gain * (x * white balance + lift * (1 - that)) as one factor and one offset
        let mut mul = [0.0; 3];
        let mut add = [0.0; 3];
        for c in 0..3 {
            mul[c] = up[c] * gain[c] * (1.0 - lift[c]);
            add[c] = up[c] * lift[c];
        }

        // where white ends up; when that is beyond white, light parts are rolled off instead of cut
        let whites = v(Prop::Whites);
        let white = (0..3).map(|c| (mul[c] + add[c]).max(0.0).powf(gamma[c])).fold(0.0, f32::max);
        let white = white * (1.0 + 0.3 * whites * white.min(1.2).powi(2));
        let (mut knee, mut roll) = (1e9, 0.0);
        if white > 1.0005 {
            knee = 1.0 - 0.35 * ((white - 1.0) * 1.2).min(1.0);
            roll = 1.0 / (1.0 - knee) - 1.0 / (white - knee);
        }

        let tone = [v(Prop::Brightness), v(Prop::Contrast), v(Prop::Highlights), v(Prop::Shadows)];
        let ends = [whites, v(Prop::Blacks), knee, roll];
        let (s, c) = self.get(Prop::Hue).to_radians().sin_cos();
        let chroma = [1.0 + v(Prop::Saturation), v(Prop::Vibrance), c, s];
        let mut flags = 0;
        if mul != [1.0; 3] || add != [0.0; 3] || gamma != [1.0; 3] {
            flags |= GAINS;
        }
        if tone != [0.0; 4] || ends[0] != 0.0 || ends[1] != 0.0 || knee < 1e9 {
            flags |= CURVE;
        }
        if chroma != [1.0, 0.0, 1.0, 0.0] {
            flags |= CHROMA;
        }
        Numbers { flags, gain: mul, lift: add, gamma, tone, ends, chroma }
    }
}
