//! Effects that can be added to a clip, in any number and order. The table is all the inspector
//! needs; how they look is in crates/render.
use crate::{Color, Meta, Param, Unit};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Saved")]
pub struct Effect {
    pub kind: EffectKind,
    pub on: bool,
    /// In the order of EffectMeta::params.
    pub params: Vec<Param>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// The .cube file of a LUT.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// It came with a ready-made look; the next look takes its place.
    #[serde(skip_serializing_if = "is_false")]
    pub look: bool,
}

/// As it is in files. Those of older versions may lack numbers that an effect has got since.
#[derive(Deserialize)]
struct Saved {
    kind: EffectKind,
    #[serde(default = "yes")]
    on: bool,
    #[serde(default)]
    params: Vec<Param>,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    file: Option<PathBuf>,
    #[serde(default)]
    look: bool,
}

impl From<Saved> for Effect {
    fn from(s: Saved) -> Effect {
        let mut params = s.params;
        let new = s.kind.meta().params.iter().skip(params.len());
        params.extend(new.map(|m| Param::new(m.default)));
        Effect { kind: s.kind, on: s.on, params, color: s.color, file: s.file, look: s.look }
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn yes() -> bool {
    true
}

impl Effect {
    pub fn new(kind: EffectKind) -> Effect {
        let m = kind.meta();
        let params = m.params.iter().map(|p| Param::new(p.default)).collect();
        Effect { kind, on: true, params, color: m.color, file: None, look: false }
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

/// The most numbers an effect has.
pub const MOST_PARAMS: usize = 10;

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
        "Colour fringes" Percent = 0.0, 0.0..100.0, step 1.0, 0;
    }
    Pixelate "Blur" "Pixelate" "Big square pixels" None, false {
        "Size" Px = 24.0, 1.0..300.0, step 1.0, 0;
    }
    SpinBlur "Blur" "Spin blur" "Everything turns around a point" None, false {
        "Amount" Degrees = 14.0, 0.0..180.0, step 1.0, 0;
        "Centre X" Percent = 0.0, -50.0..50.0, step 1.0, 0;
        "Centre Y" Percent = 0.0, -50.0..50.0, step 1.0, 0;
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
    DeepGlow "Light" "Deep glow" "Soft light that reaches far, as through a real lens" Some(Color::rgb(255, 170, 110)), false {
        "Amount" Percent = 70.0, 0.0..300.0, step 1.0, 0;
        "Radius" Px = 300.0, 10.0..1000.0, step 5.0, 0;
        "Threshold" Percent = 55.0, 0.0..100.0, step 1.0, 0;
        "Tint" Percent = 0.0, 0.0..100.0, step 1.0, 0;
    }
    LightStreaks "Light" "Light streaks" "Long flares beside bright lights, as film lenses make them" Some(Color::rgb(90, 160, 255)), false {
        "Amount" Percent = 60.0, 0.0..300.0, step 1.0, 0;
        "Length" Px = 600.0, 20.0..2000.0, step 10.0, 0;
        "Threshold" Percent = 75.0, 0.0..100.0, step 1.0, 0;
        "Angle" Degrees = 0.0, -90.0..90.0, step 1.0, 0;
    }
    NeonEdges "Light" "Neon lines" "Outlines glow like neon tubes" Some(Color::rgb(70, 200, 255)), false {
        "Amount" Percent = 100.0, 0.0..200.0, step 1.0, 0;
        "Width" Px = 3.0, 1.0..20.0, step 0.5, 1;
        "Detail" Percent = 50.0, 0.0..100.0, step 1.0, 0;
        "Darken" Percent = 60.0, 0.0..100.0, step 1.0, 0;
    }
    Flash "Light" "Flash" "Flashes of light from the clip's start on, or a steady one: animate its strength" Some(Color::WHITE), false {
        "Strength" Percent = 90.0, 0.0..100.0, step 1.0, 0;
        "Flashes a second" None = 4.0, 0.0..30.0, step 0.5, 1;
        "Fading" Percent = 60.0, 0.0..100.0, step 1.0, 0;
    }
    Flicker "Light" "Flicker" "The brightness trembles like that of an old lamp" None, false {
        "Amount" Percent = 40.0, 0.0..100.0, step 1.0, 0;
        "Speed" Percent = 50.0, 0.0..200.0, step 1.0, 0;
    }
    FilmBurn "Light" "Film burn" "Glowing patches wander in from the edges, like on burnt film" Some(Color::rgb(255, 96, 24)), false {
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
    Vhs "Stylize" "VHS tape" "Bleeding colours, noise and lines that jump" None, false {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
        "Colour bleed" Percent = 50.0, 0.0..100.0, step 1.0, 0;
        "Noise" Percent = 40.0, 0.0..100.0, step 1.0, 0;
        "Tracking lines" Percent = 40.0, 0.0..100.0, step 1.0, 0;
        "Wobble" Percent = 30.0, 0.0..100.0, step 1.0, 0;
    }
    FilmDust "Stylize" "Dust and scratches" "Dirt of an old film" None, false {
        "Dust" Percent = 50.0, 0.0..100.0, step 1.0, 0;
        "Scratches" Percent = 40.0, 0.0..100.0, step 1.0, 0;
        "Trembling" Percent = 20.0, 0.0..100.0, step 1.0, 0;
    }
    SpeedLines "Stylize" "Speed lines" "Lines rush towards the middle, as in an anime" Some(Color::WHITE), false {
        "Amount" Percent = 85.0, 0.0..100.0, step 1.0, 0;
        "Reach" Percent = 50.0, 0.0..100.0, step 1.0, 0;
        "Density" Percent = 50.0, 0.0..100.0, step 1.0, 0;
        "Speed" Percent = 50.0, 0.0..200.0, step 1.0, 0;
        "Centre X" Percent = 0.0, -50.0..50.0, step 1.0, 0;
        "Centre Y" Percent = 0.0, -50.0..50.0, step 1.0, 0;
    }
    ImpactFrame "Stylize" "Impact frame" "Hard black and white for the first frames of the clip, for a hit" None, false {
        "Amount" Percent = 100.0, 0.0..100.0, step 1.0, 0;
        "Frames (0 = all)" None = 3.0, 0.0..60.0, step 1.0, 0;
        "Threshold" Percent = 50.0, 0.0..100.0, step 1.0, 0;
        "Softness" Percent = 15.0, 0.0..100.0, step 1.0, 0;
        "Inverted" Switch = 1.0, 0.0..1.0, step 1.0, 0;
        "Turn over every frame" Switch = 1.0, 0.0..1.0, step 1.0, 0;
    }
    FewerPictures "Stylize" "Fewer pictures" "Choppy movement, like drawn animation or stop motion" None, false {
        "Pictures a second" None = 12.0, 1.0..60.0, step 1.0, 0;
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
        "Sideways" Percent = 100.0, 0.0..500.0, step 1.0, 0;
        "Up and down" Percent = 100.0, 0.0..500.0, step 1.0, 0;
        "Turning" Percent = 100.0, 0.0..500.0, step 1.0, 0;
        "Zooming" Percent = 0.0, 0.0..500.0, step 1.0, 0;
        "Jerky" Percent = 0.0, 0.0..100.0, step 1.0, 0;
        "Motion blur" Percent = 0.0, 0.0..200.0, step 1.0, 0;
        "Mirrored edges" Switch = 0.0, 0.0..1.0, step 1.0, 0;
    }
    MotionTile "Distort" "Motion tile" "Mirrored copies all around: no black edge shows when the clip moves, turns or shrinks" None, false {
        "Size" Percent = 100.0, 5.0..400.0, step 1.0, 0;
        "Shift X" Percent = 0.0, -1000.0..1000.0, step 1.0, 0;
        "Shift Y" Percent = 0.0, -1000.0..1000.0, step 1.0, 0;
        "Mirrored" Switch = 1.0, 0.0..1.0, step 1.0, 0;
    }
    Wave "Distort" "Wave" "Waves run through the picture" None, false {
        "Amount" Px = 30.0, 0.0..300.0, step 1.0, 0;
        "Length" Px = 300.0, 20.0..2000.0, step 5.0, 0;
        "Speed" Percent = 50.0, 0.0..400.0, step 1.0, 0;
        "Angle" Degrees = 0.0, -180.0..180.0, step 1.0, 0;
    }
    Swirl "Distort" "Swirl" "Turns the middle more than the edges" None, false {
        "Turn" Degrees = 120.0, -1080.0..1080.0, step 1.0, 0;
        "Radius" Percent = 100.0, 5.0..300.0, step 1.0, 0;
        "Centre X" Percent = 0.0, -50.0..50.0, step 1.0, 0;
        "Centre Y" Percent = 0.0, -50.0..50.0, step 1.0, 0;
    }
    Warp "Distort" "Warp" "The picture flows like a liquid" None, false {
        "Amount" Px = 60.0, 0.0..400.0, step 1.0, 0;
        "Size" Px = 400.0, 20.0..2000.0, step 5.0, 0;
        "Speed" Percent = 50.0, 0.0..400.0, step 1.0, 0;
    }
    Kaleidoscope "Distort" "Kaleidoscope" "A slice of the picture, mirrored round and round" None, false {
        "Slices" None = 6.0, 2.0..32.0, step 1.0, 0;
        "Turn" Degrees = 0.0, -1080.0..1080.0, step 1.0, 0;
        "Zoom" Percent = 100.0, 20.0..400.0, step 1.0, 0;
        "Centre X" Percent = 0.0, -50.0..50.0, step 1.0, 0;
        "Centre Y" Percent = 0.0, -50.0..50.0, step 1.0, 0;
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
    StickerOutline "Frame" "Sticker outline" "A line and a glow around cut-out people, logos and texts" Some(Color::WHITE), false {
        "Width" Px = 10.0, 0.0..200.0, step 1.0, 0;
        "Softness" Percent = 0.0, 0.0..100.0, step 1.0, 0;
        "Glow" Percent = 40.0, 0.0..200.0, step 1.0, 0;
        "Glow size" Px = 50.0, 0.0..400.0, step 1.0, 0;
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
            assert!(e.params.len() <= MOST_PARAMS);
            assert!(e.params.iter().all(|p| (p.min..=p.max).contains(&p.default)), "{}", e.name);
        }
    }

    #[test]
    fn numbers_that_came_later_get_their_defaults() {
        let old = r#"{"kind":"shake","params":[{"value":70.0},{"value":20.0}]}"#;
        let e: Effect = serde_json::from_str(old).unwrap();
        assert_eq!((e.params[0].value, e.params[1].value, e.on, e.look), (70.0, 20.0, true, false));
        assert_eq!(e.params[2..], Effect::new(EffectKind::Shake).params[2..]);
        assert_eq!(serde_json::from_str::<Effect>(&serde_json::to_string(&e).unwrap()).unwrap(), e);
    }
}
