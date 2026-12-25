//! Effects that can be added to a clip, in any number and order. The table is all the inspector
//! needs; how they look is in crates/render.
use crate::{Color, Meta, Param, Unit};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    #[serde(default = "yes")]
    pub on: bool,
    /// In the order of EffectMeta::params.
    pub params: Vec<Param>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// The .cube file of a LUT.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

fn yes() -> bool {
    true
}

impl Effect {
    pub fn new(kind: EffectKind) -> Effect {
        let m = kind.meta();
        let params = m.params.iter().map(|p| Param::new(p.default)).collect();
        Effect { kind, on: true, params, color: m.color, file: None }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EffectMeta {
    pub kind: EffectKind,
    pub group: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    /// Its colour to begin with, for effects that have one.
    pub color: Option<Color>,
    pub file: bool,
    pub params: &'static [Meta],
}

macro_rules! effects {
    ($($id:ident $group:literal $name:literal $hint:literal $color:expr, $file:literal {
        $($p:literal $unit:ident = $def:literal, $min:literal..$max:literal, step $step:literal, $dec:literal;)*
    })*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum EffectKind { $($id),* }
        /// In the order of the enum.
        pub const EFFECTS: &[EffectMeta] = &[$(EffectMeta {
            kind: EffectKind::$id, group: $group, name: $name, hint: $hint, color: $color, file: $file,
            params: &[$(Meta { name: $p, unit: Unit::$unit, default: $def, min: $min, max: $max,
                               soft_min: $min, soft_max: $max, step: $step, decimals: $dec }),*],
        }),*];
    };
}

effects! {
    Blur "Blur" "Gaussian blur" "Soft, even blur" None, false {
        "Radius" Px = 20.0, 0.0..200.0, step 1.0, 0;
    }
    MotionBlur "Blur" "Directional blur" "Blur along one direction" None, false {
        "Length" Px = 40.0, 0.0..400.0, step 1.0, 0;
        "Angle" Degrees = 0.0, -180.0..180.0, step 1.0, 0;
    }
    ZoomBlur "Blur" "Zoom blur" "Rushes towards the centre" None, false {
        "Amount" Percent = 20.0, 0.0..100.0, step 1.0, 0;
        "Centre X" Percent = 0.0, -50.0..50.0, step 1.0, 0;
        "Centre Y" Percent = 0.0, -50.0..50.0, step 1.0, 0;
    }
    Pixelate "Blur" "Pixelate" "Big square pixels" None, false {
        "Size" Px = 24.0, 1.0..300.0, step 1.0, 0;
    }
    Glow "Light" "Glow" "Bright parts shine" None, false {
        "Amount" Percent = 60.0, 0.0..200.0, step 1.0, 0;
        "Radius" Px = 40.0, 0.0..200.0, step 1.0, 0;
        "Threshold" Percent = 60.0, 0.0..100.0, step 1.0, 0;
    }
    LightLeak "Light" "Light leak" "Warm light moves over the picture" Some(Color::rgb(255, 140, 60)), false {
        "Amount" Percent = 60.0, 0.0..100.0, step 1.0, 0;
        "Speed" Percent = 50.0, 0.0..200.0, step 1.0, 0;
    }
    BlackWhite "Colour" "Black and white" "Takes the colour out" None, false {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
    }
    Sepia "Colour" "Sepia" "Old brown photo" None, false {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
    }
    Invert "Colour" "Invert" "Negative" None, false {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
    }
    Duotone "Colour" "Colour wash" "Everything in shades of one colour" Some(Color::rgb(80, 120, 255)), false {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
    }
    Posterize "Colour" "Posterize" "Only a few steps of each colour" None, false {
        "Steps" None = 5.0, 2.0..32.0, step 1.0, 0;
    }
    Lut "Colour" "LUT" "A look from a .cube file" None, true {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
    }
    ChromaKey "Keying" "Green screen" "Makes one colour transparent" Some(Color::rgb(0, 200, 60)), false {
        "Tolerance" Percent = 30.0, 0.0..100.0, step 1.0, 0;
        "Softness" Percent = 15.0, 0.0..100.0, step 1.0, 0;
        "Colour spill" Percent = 60.0, 0.0..100.0, step 1.0, 0;
    }
    LumaKey "Keying" "Brightness key" "Makes dark or bright parts transparent" None, false {
        "From" Percent = 15.0, 0.0..100.0, step 1.0, 0;
        "To" Percent = 100.0, 0.0..100.0, step 1.0, 0;
        "Softness" Percent = 10.0, 0.0..100.0, step 1.0, 0;
    }
    RgbSplit "Stylize" "RGB split" "Colours drift apart" None, false {
        "Distance" Px = 12.0, 0.0..200.0, step 1.0, 0;
        "Angle" Degrees = 0.0, -180.0..180.0, step 1.0, 0;
    }
    Glitch "Stylize" "Glitch" "Broken signal" None, false {
        "Amount" Percent = 40.0, 0.0..100.0, step 1.0, 0;
        "Speed" Percent = 50.0, 0.0..200.0, step 1.0, 0;
    }
    Scanlines "Stylize" "Old screen" "Scan lines of a tube screen" None, false {
        "Amount" Percent = 40.0, 0.0..100.0, step 1.0, 0;
        "Bend" Percent = 20.0, 0.0..100.0, step 1.0, 0;
    }
    Halftone "Stylize" "Halftone" "Dots like in a printed comic" None, false {
        "Size" Px = 10.0, 3.0..100.0, step 1.0, 0;
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
    }
    Edges "Stylize" "Edges" "Only outlines" None, false {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
    }
    Mirror "Distort" "Mirror" "One half reflects the other" None, false {
        "Angle" Degrees = 0.0, -180.0..180.0, step 1.0, 0;
        "Centre" Percent = 0.0, -50.0..50.0, step 1.0, 0;
    }
    Fisheye "Distort" "Lens" "Bulges out or in" None, false {
        "Amount" Percent = 40.0, -100.0..100.0, step 1.0, 0;
    }
    Shake "Distort" "Camera shake" "Hand-held movement" None, false {
        "Amount" Percent = 30.0, 0.0..100.0, step 1.0, 0;
        "Speed" Percent = 50.0, 0.0..200.0, step 1.0, 0;
    }
    Border "Frame" "Border" "A line around the picture" Some(Color::WHITE), false {
        "Width" Px = 8.0, 0.0..200.0, step 1.0, 0;
    }
    DropShadow "Frame" "Drop shadow" "Lifts the picture off the background" Some(Color::BLACK), false {
        "Distance" Px = 12.0, 0.0..300.0, step 1.0, 0;
        "Angle" Degrees = 135.0, -180.0..180.0, step 1.0, 0;
        "Softness" Px = 24.0, 0.0..200.0, step 1.0, 0;
        "Opacity" Percent = 60.0, 0.0..100.0, step 1.0, 0;
    }
}

impl EffectKind {
    pub fn meta(self) -> &'static EffectMeta {
        &EFFECTS[self as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_in_order() {
        for (i, e) in EFFECTS.iter().enumerate() {
            assert_eq!(e.kind as usize, i);
            assert_eq!(Effect::new(e.kind).params.len(), e.params.len());
            assert!(e.params.iter().all(|p| (p.min..=p.max).contains(&p.default)), "{}", e.name);
        }
    }
}
