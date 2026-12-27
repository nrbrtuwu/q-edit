//! The numbers of a clip that the inspector shows and keyframes can animate. One table describes
//! them all: names, ranges, defaults. The UI, the renderer, copy & paste and project files use it.
use crate::Time;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    None,
    Px,
    Percent,
    Degrees,
    Decibel,
    Times,
    Stops,
    Semitones,
    Seconds,
    /// 0 = off, 1 = on.
    Switch,
}

/// How a number is shown and limited. The slider covers soft_min..soft_max, typing min..max.
#[derive(Clone, Copy, Debug)]
pub struct Meta {
    pub name: &'static str,
    pub unit: Unit,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub soft_min: f64,
    pub soft_max: f64,
    pub step: f64,
    pub decimals: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Transform,
    Crop,
    Composite,
    Color,
    Wheels,
    Detail,
    Sound,
    Equalizer,
    HideBox,
    Treat,
    Motion,
    /// Of a mask, not of the clip: see mask.rs.
    Mask,
}

#[derive(Clone, Copy, Debug)]
pub struct PropMeta {
    pub prop: Prop,
    pub group: Group,
    pub meta: Meta,
}

macro_rules! props {
    ($($id:ident $group:ident $name:literal $unit:ident = $def:literal, $min:literal..$max:literal,
       slider $smin:literal..$smax:literal, step $step:literal, $dec:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Prop { $($id),* }

        /// In the order of the enum.
        pub const PROPS: &[PropMeta] = &[$(PropMeta {
            prop: Prop::$id, group: Group::$group,
            meta: Meta { name: $name, unit: Unit::$unit, default: $def, min: $min, max: $max,
                         soft_min: $smin, soft_max: $smax, step: $step, decimals: $dec },
        }),*];
    };
}

props! {
    // x to the right, y up, in pixels of the sequence, from its centre
    PosX Transform "Position X" Px = 0.0, -20000.0..20000.0, slider -1920.0..1920.0, step 1.0, 0;
    PosY Transform "Position Y" Px = 0.0, -20000.0..20000.0, slider -1080.0..1080.0, step 1.0, 0;
    // 100 % = fitted into the frame
    Zoom Transform "Zoom" Percent = 100.0, 1.0..5000.0, slider 10.0..400.0, step 1.0, 1;
    ScaleX Transform "Width" Percent = 100.0, 1.0..1000.0, slider 10.0..300.0, step 1.0, 1;
    ScaleY Transform "Height" Percent = 100.0, 1.0..1000.0, slider 10.0..300.0, step 1.0, 1;
    Rotation Transform "Rotation" Degrees = 0.0, -3600.0..3600.0, slider -180.0..180.0, step 0.5, 1;
    // point the clip turns and grows around, in % of its size from its centre
    AnchorX Transform "Anchor X" Percent = 0.0, -200.0..200.0, slider -50.0..50.0, step 1.0, 1;
    AnchorY Transform "Anchor Y" Percent = 0.0, -200.0..200.0, slider -50.0..50.0, step 1.0, 1;
    // grows by this much from the clip's start to its end
    SlowZoom Transform "Slow zoom" Percent = 0.0, -90.0..200.0, slider -50.0..50.0, step 1.0, 0;
    CropL Crop "Left" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 0.5, 1;
    CropR Crop "Right" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 0.5, 1;
    CropT Crop "Top" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 0.5, 1;
    CropB Crop "Bottom" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 0.5, 1;
    CropSoft Crop "Softness" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Round Crop "Round corners" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Opacity Composite "Opacity" Percent = 100.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Exposure Color "Exposure" Stops = 0.0, -8.0..8.0, slider -3.0..3.0, step 0.05, 2;
    Brightness Color "Brightness" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Contrast Color "Contrast" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Highlights Color "Highlights" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Shadows Color "Shadows" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Whites Color "Whites" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Blacks Color "Blacks" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Saturation Color "Saturation" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Vibrance Color "Vibrance" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Temperature Color "Temperature" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Tint Color "Tint" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Hue Color "Hue" Degrees = 0.0, -180.0..180.0, slider -180.0..180.0, step 1.0, 0;
    // colour wheels: brightness and a push towards red, green, blue; all -1..1, 0 = untouched
    LiftY Wheels "Lift" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    LiftR Wheels "Lift red" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    LiftG Wheels "Lift green" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    LiftB Wheels "Lift blue" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GammaY Wheels "Gamma" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GammaR Wheels "Gamma red" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GammaG Wheels "Gamma green" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GammaB Wheels "Gamma blue" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GainY Wheels "Gain" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GainR Wheels "Gain red" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GainG Wheels "Gain green" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    GainB Wheels "Gain blue" None = 0.0, -1.0..1.0, slider -1.0..1.0, step 0.01, 2;
    Sharpen Detail "Sharpen" None = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Vignette Detail "Vignette" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    Grain Detail "Film grain" None = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Gain Sound "Volume" Decibel = 0.0, -96.0..30.0, slider -40.0..12.0, step 0.5, 1;
    Pan Sound "Pan" None = 0.0, -100.0..100.0, slider -100.0..100.0, step 1.0, 0;
    EqLow Equalizer "Low" Decibel = 0.0, -24.0..24.0, slider -12.0..12.0, step 0.5, 1;
    EqMid Equalizer "Mid" Decibel = 0.0, -24.0..24.0, slider -12.0..12.0, step 0.5, 1;
    EqHigh Equalizer "High" Decibel = 0.0, -24.0..24.0, slider -12.0..12.0, step 0.5, 1;
    // what is done to a sound for edits, see core/treat.rs and audio/treat.rs
    Muffle Treat "Muffled" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Thin Treat "Thin" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Bass Treat "Bass boost" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Reverb Treat "Reverb" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Room Treat "Room size" Percent = 50.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    Echo Treat "Echo" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    EchoTime Treat "Echo every" Seconds = 0.3, 0.02..2.0, slider 0.05..1.0, step 0.01, 2;
    EchoBack Treat "Repeats" Percent = 40.0, 0.0..85.0, slider 0.0..85.0, step 1.0, 0;
    BoxW HideBox "Width" Percent = 30.0, 1.0..100.0, slider 1.0..100.0, step 0.5, 1;
    BoxH HideBox "Height" Percent = 20.0, 1.0..100.0, slider 1.0..100.0, step 0.5, 1;
    Strength HideBox "Strength" Percent = 50.0, 1.0..100.0, slider 1.0..100.0, step 1.0, 0;
    // how long the shutter is open, in % of a frame of the timeline
    MotionBlur Motion "Motion blur" Percent = 0.0, 0.0..400.0, slider 0.0..200.0, step 5.0, 0;
    // of a mask: place and size in % of the picture, from its middle, y up; a path at 100 % is as it was drawn
    MaskX Mask "Position X" Percent = 0.0, -500.0..500.0, slider -50.0..50.0, step 0.1, 1;
    MaskY Mask "Position Y" Percent = 0.0, -500.0..500.0, slider -50.0..50.0, step 0.1, 1;
    MaskW Mask "Width" Percent = 100.0, 0.1..2000.0, slider 1.0..200.0, step 0.5, 1;
    MaskH Mask "Height" Percent = 100.0, 0.1..2000.0, slider 1.0..200.0, step 0.5, 1;
    MaskTurn Mask "Rotation" Degrees = 0.0, -3600.0..3600.0, slider -180.0..180.0, step 0.5, 1;
    MaskRound Mask "Round corners" Percent = 0.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
    MaskFeather Mask "Feather" Px = 0.0, 0.0..2000.0, slider 0.0..200.0, step 1.0, 1;
    MaskExpand Mask "Expand" Px = 0.0, -2000.0..2000.0, slider -100.0..100.0, step 1.0, 1;
    MaskOpacity Mask "Opacity" Percent = 100.0, 0.0..100.0, slider 0.0..100.0, step 1.0, 0;
}

impl Prop {
    pub fn meta(self) -> &'static Meta {
        &PROPS[self as usize].meta
    }
    pub fn group(self) -> Group {
        PROPS[self as usize].group
    }
    pub fn default(self) -> f64 {
        self.meta().default
    }
    pub fn in_group(group: Group) -> impl Iterator<Item = Prop> {
        PROPS.iter().filter(move |p| p.group == group).map(|p| p.prop)
    }
}

/// The way from one keyframe to the next; belongs to the first of the two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    #[default]
    Linear,
    In,
    Out,
    InOut,
    Hold,
    /// Like CSS cubic-bezier: x1, y1, x2, y2.
    Bezier([f32; 4]),
}

impl Ease {
    pub fn apply(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Ease::Linear => x,
            Ease::In => x * x * x,
            Ease::Out => 1.0 - (1.0 - x).powi(3),
            Ease::InOut if x < 0.5 => 4.0 * x * x * x,
            Ease::InOut => 1.0 - (2.0 - 2.0 * x).powi(3) / 2.0,
            Ease::Hold => f64::from(x >= 1.0),
            Ease::Bezier([x1, y1, x2, y2]) => {
                let curve = |a: f32, b: f32, t: f64| {
                    let (a, b, u) = (a as f64, b as f64, 1.0 - t);
                    3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
                };
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..30 {
                    let mid = (lo + hi) / 2.0;
                    if curve(x1, x2, mid) < x { lo = mid } else { hi = mid }
                }
                curve(y1, y2, (lo + hi) / 2.0)
            }
        }
    }
}

/// `t` is a time in the clip's source, so keyframes stay with the content when the clip is moved,
/// trimmed, split or played at another speed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub t: Time,
    pub v: f64,
    #[serde(default)]
    pub ease: Ease,
}

/// A number, or a curve once it has keyframes (sorted by time, no two at the same time).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub value: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Key>,
}

impl Param {
    pub fn new(value: f64) -> Param {
        Param { value, keys: vec![] }
    }
    pub fn animated(&self) -> bool {
        !self.keys.is_empty()
    }
    pub fn at(&self, t: Time) -> f64 {
        let i = self.keys.partition_point(|k| k.t <= t);
        match (i.checked_sub(1).map(|i| self.keys[i]), self.keys.get(i)) {
            (Some(a), Some(b)) => {
                let x = (t - a.t).0 as f64 / (b.t - a.t).0 as f64;
                a.v + (b.v - a.v) * a.ease.apply(x)
            }
            (Some(k), None) => k.v,
            (None, Some(k)) => k.v,
            (None, None) => self.value,
        }
    }
    /// Sets the number; with keyframes: the one at t (a new one if there is none).
    pub fn set(&mut self, t: Time, v: f64) {
        if self.animated() { self.set_key(t, v) } else { self.value = v }
    }
    pub fn set_key(&mut self, t: Time, v: f64) {
        match self.keys.binary_search_by_key(&t, |k| k.t) {
            Ok(i) => self.keys[i].v = v,
            Err(i) => {
                let ease = i.checked_sub(1).map(|i| self.keys[i].ease).unwrap_or_default();
                self.keys.insert(i, Key { t, v, ease });
            }
        }
    }
    pub fn key_at(&self, t: Time) -> Option<usize> {
        self.keys.binary_search_by_key(&t, |k| k.t).ok()
    }
    /// Without keyframes left, the number stays what it was there.
    pub fn remove_key(&mut self, i: usize) {
        let k = self.keys.remove(i);
        if self.keys.is_empty() {
            self.value = k.v;
        }
    }
}

/// The numbers of a clip that differ from their defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Props(pub BTreeMap<Prop, Param>);

impl Props {
    pub fn at(&self, p: Prop, t: Time) -> f64 {
        self.0.get(&p).map_or(p.default(), |x| x.at(t))
    }
    pub fn param(&self, p: Prop) -> Param {
        self.0.get(&p).cloned().unwrap_or(Param::new(p.default()))
    }
    pub fn param_mut(&mut self, p: Prop) -> &mut Param {
        self.0.entry(p).or_insert(Param::new(p.default()))
    }
    /// Sets a value (limited to its range) at source time t, see Param::set.
    pub fn set(&mut self, p: Prop, t: Time, v: f64) {
        let m = p.meta();
        self.param_mut(p).set(t, if v.is_finite() { v.clamp(m.min, m.max) } else { m.default });
        self.tidy(p);
    }
    pub fn reset(&mut self, p: Prop) {
        self.0.remove(&p);
    }
    pub fn animated(&self, p: Prop) -> bool {
        self.0.get(&p).is_some_and(Param::animated)
    }
    pub fn is_default(&self, p: Prop) -> bool {
        !self.0.contains_key(&p)
    }
    pub fn any(&self, group: Group) -> bool {
        self.0.keys().any(|p| p.group() == group)
    }
    pub fn tidy(&mut self, p: Prop) {
        if self.0.get(&p).is_some_and(|x| !x.animated() && x.value == p.default()) {
            self.0.remove(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_in_order_and_sane() {
        for (i, p) in PROPS.iter().enumerate() {
            let m = p.meta;
            assert_eq!(p.prop as usize, i);
            assert!(m.min <= m.soft_min && m.soft_min < m.soft_max && m.soft_max <= m.max, "{p:?}");
            assert!((m.min..=m.max).contains(&m.default), "{p:?}");
        }
    }

    #[test]
    fn keyframes() {
        let s = Time::from_secs;
        let mut p = Param::new(5.0);
        assert_eq!(p.at(s(3.0)), 5.0);
        p.set_key(s(2.0), 10.0);
        p.set_key(s(1.0), 0.0);
        assert_eq!((p.at(s(0.0)), p.at(s(1.5)), p.at(s(9.0))), (0.0, 5.0, 10.0));
        p.keys[0].ease = Ease::Hold;
        assert_eq!((p.at(s(1.99)), p.at(s(2.0))), (0.0, 10.0));
        p.keys[0].ease = Ease::Bezier([0.42, 0.0, 0.58, 1.0]);
        assert!((p.at(s(1.5)) - 5.0).abs() < 1e-6 && p.at(s(1.2)) < 2.0);
        p.remove_key(0);
        p.remove_key(0);
        assert_eq!(p, Param::new(10.0));
    }

    #[test]
    fn props_keep_only_what_differs() {
        let mut p = Props::default();
        p.set(Prop::Opacity, Time::ZERO, 250.0);
        assert!(p.0.is_empty());
        p.set(Prop::Zoom, Time::ZERO, 150.0);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(json, r#"{"zoom":{"value":150.0}}"#);
        assert_eq!(serde_json::from_str::<Props>(&json).unwrap(), p);
    }
}
