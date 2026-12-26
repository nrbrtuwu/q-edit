//! Effects, colours and movement of a clip under a name, to put on other clips: what people save themselves, and
//! ready-made looks.
use crate::{Clip, Color, Ease, Effect, EffectKind, Group, Key, Param, Prop, Props, Time};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Keyframe times count from the clip's start, in time of the timeline: a hit that takes 0.2 s does so on any clip,
/// whatever its speed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    #[serde(skip_serializing_if = "is_empty")]
    pub props: Props,
    /// Size of the frame it was made in; positions are scaled to that of the clip's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<(u32, u32)>,
    /// A look: takes the place of the colours and the look before, instead of adding to them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub look: bool,
}

fn is_empty(p: &Props) -> bool {
    p.0.is_empty()
}

/// What a preset takes over from a clip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub effects: bool,
    pub colour: bool,
    /// Place, size, rotation, crop and opacity.
    pub motion: bool,
}

/// Whether a number is one of the colours: these are always replaced together.
pub fn is_colour(p: Prop) -> bool {
    matches!(p.group(), Group::Color | Group::Wheels | Group::Detail)
}

fn is_motion(p: Prop) -> bool {
    matches!(p.group(), Group::Transform | Group::Crop | Group::Composite)
}

impl Parts {
    /// What there is to save on a clip.
    pub fn of(c: &Clip) -> Parts {
        let any = |f: fn(Prop) -> bool| c.props.0.keys().any(|p| f(*p));
        Parts { effects: !c.effects.is_empty(), colour: any(is_colour), motion: any(is_motion) }
    }
    pub fn any(self) -> bool {
        self.effects || self.colour || self.motion
    }
}

/// The same curve run through backwards.
fn turned(ease: Ease) -> Ease {
    match ease {
        Ease::In => Ease::Out,
        Ease::Out => Ease::In,
        Ease::Bezier([a, b, c, d]) => Ease::Bezier([1.0 - c, 1.0 - d, 1.0 - a, 1.0 - b]),
        e => e,
    }
}

/// Moves the keyframes to other times; `f` may turn their order around.
fn retime(p: &mut Param, f: impl Fn(Time) -> Time) {
    p.keys.iter_mut().for_each(|k| k.t = f(k.t));
    if p.keys.windows(2).any(|k| k[0].t > k[1].t) {
        // an ease belongs to the first of two keyframes
        let old: Vec<Ease> = p.keys.iter().rev().map(|k| k.ease).collect();
        p.keys.reverse();
        for (i, k) in p.keys.iter_mut().enumerate() {
            k.ease = turned(old.get(i + 1).copied().unwrap_or_default());
        }
    }
    p.keys.sort_by_key(|k| k.t);
    p.keys.dedup_by_key(|k| k.t);
}

fn scaled(p: &mut Param, k: f64) {
    p.value = (p.value * k).round();
    p.keys.iter_mut().for_each(|x| x.v = (x.v * k).round());
}

/// `strength` 0..1 of the way from `none`.
fn weaker(p: &mut Param, none: f64, strength: f64) {
    p.value = none + (p.value - none) * strength;
    p.keys.iter_mut().for_each(|x| x.v = none + (x.v - none) * strength);
}

impl Preset {
    /// What `parts` says of a clip in a sequence of this size.
    pub fn of(name: &str, c: &Clip, frame: (u32, u32), parts: Parts) -> Preset {
        let mut out = Preset { name: name.into(), ..Preset::default() };
        let wanted = |p: Prop| parts.colour && is_colour(p) || parts.motion && is_motion(p);
        if parts.effects {
            out.effects = c.effects.iter().cloned().map(|e| Effect { look: false, ..e }).collect();
        }
        out.props =
            Props(c.props.0.iter().filter(|(p, _)| wanted(**p)).map(|(p, v)| (*p, v.clone())).collect());
        let places = [Prop::PosX, Prop::PosY];
        out.frame = places.iter().any(|p| out.props.0.contains_key(p)).then_some(frame);
        out.params(|p| retime(p, |t| c.timeline_time(t) - c.start));
        out
    }

    /// One effect of a clip.
    pub fn effect(name: &str, c: &Clip, i: usize) -> Option<Preset> {
        let mut out =
            Preset { name: name.into(), effects: vec![c.effects.get(i)?.clone()], ..Preset::default() };
        out.effects[0].look = false;
        out.params(|p| retime(p, |t| c.timeline_time(t) - c.start));
        Some(out)
    }

    fn params(&mut self, f: impl Fn(&mut Param)) {
        self.props.0.values_mut().chain(self.effects.iter_mut().flat_map(|e| &mut e.params)).for_each(f);
    }

    /// A look that does only this much, in percent. Other presets stay as they are.
    pub fn at(&self, strength: f64) -> Preset {
        let mut out = self.clone();
        if !self.look || strength == 100.0 {
            return out;
        }
        let k = strength / 100.0;
        out.props.0.iter_mut().for_each(|(p, v)| weaker(v, p.default(), k));
        for e in &mut out.effects {
            if let (Some(p), Some(m)) = (e.params.first_mut(), e.kind.meta().params.first()) {
                weaker(p, 0.0, k);
                p.value = p.value.clamp(m.min, m.max);
            }
        }
        out
    }

    /// Whether a clip has exactly this look now.
    pub fn is_on(&self, c: &Clip) -> bool {
        let look = |c: &Clip| {
            let props = c.props.0.iter().filter(|(p, _)| is_colour(**p));
            let props: Vec<(Prop, Param)> = props.map(|(p, v)| (*p, v.clone())).collect();
            (props, c.effects.iter().filter(|e| e.look).cloned().collect::<Vec<Effect>>())
        };
        let mut same = c.clone();
        self.put(&mut same, (1, 1));
        self.look && look(&same) == look(c)
    }

    /// Puts it on a clip of a sequence of this size.
    pub fn put(&self, c: &mut Clip, frame: (u32, u32)) {
        let mut new = self.clone();
        if let Some((w, h)) = self.frame.filter(|f| *f != frame) {
            for (p, to, from) in [(Prop::PosX, frame.0, w), (Prop::PosY, frame.1, h)] {
                if let Some(v) = new.props.0.get_mut(&p) {
                    scaled(v, to as f64 / from.max(1) as f64);
                }
            }
        }
        if self.look {
            new.effects.iter_mut().for_each(|e| e.look = true);
            c.effects.retain(|e| !e.look);
        }
        new.params(|p| retime(p, |t| c.source_time(c.start + t)));
        // colours replace those before; sharpness, grain and vignette only if there are new ones
        let has = |detail: bool| {
            let mut all = new.props.0.keys().filter(|p| is_colour(**p));
            self.look || all.any(|p| (p.group() == Group::Detail) == detail)
        };
        let (colour, detail) = (has(false), has(true));
        c.props.0.retain(|p, _| !is_colour(*p) || !if p.group() == Group::Detail { detail } else { colour });
        for (p, v) in new.props.0 {
            c.props.0.insert(p, v);
            c.props.tidy(p);
        }
        c.effects.extend(new.effects);
    }
}

/// Presets in one file, to give to others. Tables of colours (.cube) are inside, so it works on other computers, and
/// no name of a folder gets out.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Shared {
    /// Version of the format.
    qedit_presets: u32,
    presets: Vec<Preset>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    luts: BTreeMap<String, String>,
}

/// What a file of presets is called at the end.
pub const PRESET_FILE: &str = "qpresets";

pub fn write_presets(path: &Path, presets: &[Preset]) -> Result<()> {
    let mut out = Shared { qedit_presets: 1, presets: presets.to_vec(), ..Shared::default() };
    let mut names: BTreeMap<PathBuf, String> = BTreeMap::new();
    for e in out.presets.iter_mut().flat_map(|p| &mut p.effects) {
        let Some(file) = e.file.take() else { continue };
        if !names.contains_key(&file) {
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let free = |n: &String| !out.luts.contains_key(n);
            let more = (2..).map(|i| format!("{stem} {i}.cube"));
            let name = [format!("{stem}.cube")].into_iter().chain(more).find(free).unwrap_or_default();
            out.luts.insert(name.clone(), text);
            names.insert(file.clone(), name);
        }
        e.file = names.get(&file).map(PathBuf::from);
    }
    Ok(crate::paths::write_file(path, &serde_json::to_vec_pretty(&out)?)?)
}

/// The presets of a file; its tables of colours are written into the folder `luts`.
pub fn read_presets(path: &Path, luts: &Path) -> Result<Vec<Preset>> {
    let data = std::fs::read(path)?;
    let mut all: Shared = serde_json::from_slice(&data).context("This isn't a file of presets.")?;
    ensure!(all.qedit_presets > 0, "This isn't a file of presets.");
    ensure!(all.qedit_presets == 1, "These presets were made by a newer version of q-edit.");
    let mut there: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (name, text) in &all.luts {
        // only a plain name: the file must not say where to write
        let plain =
            Path::new(name).file_name().filter(|n| *n == std::ffi::OsStr::new(name) && !name.contains(':'));
        let Some(stem) = plain.map(|n| Path::new(n).file_stem().unwrap_or_default().to_string_lossy()) else {
            continue;
        };
        let same = |p: &PathBuf| std::fs::read_to_string(p).map_or(!p.exists(), |t| t == *text);
        let names =
            std::iter::once(format!("{stem}.cube")).chain((2..100).map(|i| format!("{stem} {i}.cube")));
        let Some(to) = names.map(|n| luts.join(n)).find(same) else { continue };
        if !to.exists() {
            std::fs::create_dir_all(luts)?;
            crate::paths::write_file(&to, text.as_bytes())?;
        }
        there.insert(name.clone(), to);
    }
    for e in all.presets.iter_mut().flat_map(|p| &mut p.effects) {
        e.file = e.file.take().and_then(|f| there.get(f.to_str()?).cloned());
        for (p, m) in e.params.iter_mut().zip(e.kind.meta().params) {
            tame(p, m.min, m.max);
        }
    }
    for (p, v) in all.presets.iter_mut().flat_map(|p| &mut p.props.0) {
        tame(v, p.meta().min, p.meta().max);
    }
    Ok(all.presets)
}

/// Numbers from outside stay within their range.
fn tame(p: &mut Param, min: f64, max: f64) {
    p.value = p.value.clamp(min, max);
    p.keys.iter_mut().for_each(|k: &mut Key| k.v = k.v.clamp(min, max));
    p.keys.sort_by_key(|k| k.t);
    p.keys.dedup_by_key(|k| k.t);
}

/// The numbers of an effect that aren't as they come: which, and what.
type Set = (EffectKind, &'static [(usize, f64)], Option<Color>);

/// Name, what it is like, colours, effects.
type Look = (&'static str, &'static str, &'static [(Prop, f64)], &'static [Set]);

const EDIT_LOOKS: &[Look] = {
    use EffectKind as E;
    use Prop::*;
    &[
        (
            "Dark teal",
            "Deep blue green shadows, warm skin, a soft shine.",
            &[
                (Exposure, -0.25),
                (Contrast, 24.0),
                (Saturation, -12.0),
                (LiftB, 0.10),
                (LiftG, 0.03),
                (LiftR, -0.08),
                (GainR, 0.10),
                (GainB, -0.06),
                (Vignette, 28.0),
            ],
            &[(E::DeepGlow, &[(0, 35.0), (1, 260.0), (2, 62.0)], None)],
        ),
        (
            "Warm glow",
            "Golden light that spreads.",
            &[(Temperature, 26.0), (Tint, 5.0), (Contrast, 6.0), (Shadows, 10.0), (Vibrance, 14.0)],
            &[(E::DeepGlow, &[(0, 85.0), (1, 380.0), (2, 48.0), (3, 55.0)], Some(Color::rgb(255, 176, 96)))],
        ),
        (
            "Cold night",
            "Dark and blue, with flares beside the lights.",
            &[
                (Exposure, -0.4),
                (Contrast, 18.0),
                (Temperature, -34.0),
                (Saturation, -14.0),
                (LiftB, 0.06),
                (Vignette, 30.0),
            ],
            &[(E::LightStreaks, &[(0, 55.0), (1, 700.0), (2, 70.0)], Some(Color::rgb(110, 170, 255)))],
        ),
        (
            "Anime bright",
            "Clear, strong colours and a light bloom.",
            &[
                (Exposure, 0.18),
                (Contrast, 12.0),
                (Shadows, 24.0),
                (Saturation, 18.0),
                (Vibrance, 34.0),
                (Sharpen, 25.0),
            ],
            &[(E::DeepGlow, &[(0, 45.0), (1, 220.0), (2, 66.0)], None)],
        ),
        (
            "Neon city",
            "Purple and cyan with lit outlines.",
            &[
                (Contrast, 20.0),
                (Exposure, -0.2),
                (Vibrance, 30.0),
                (LiftB, 0.14),
                (LiftR, 0.05),
                (GainG, -0.06),
                (GainB, 0.08),
            ],
            &[
                (E::NeonEdges, &[(0, 45.0), (1, 2.0), (2, 35.0), (3, 10.0)], Some(Color::rgb(230, 70, 255))),
                (E::DeepGlow, &[(0, 60.0), (1, 320.0), (2, 58.0)], None),
            ],
        ),
        (
            "Black and white punch",
            "Hard contrast without colour.",
            &[
                (Saturation, -100.0),
                (Contrast, 52.0),
                (Blacks, -22.0),
                (Whites, 18.0),
                (Sharpen, 35.0),
                (Vignette, 24.0),
                (Grain, 14.0),
            ],
            &[],
        ),
        (
            "VHS",
            "A tape from the nineties.",
            &[(Contrast, -10.0), (Blacks, 14.0), (Saturation, 14.0), (Temperature, 6.0)],
            &[(E::Vhs, &[(1, 60.0), (2, 45.0), (3, 45.0), (4, 35.0)], None)],
        ),
        (
            "Dream",
            "Soft, bright and a little faded.",
            &[
                (Contrast, -16.0),
                (Exposure, 0.2),
                (Shadows, 18.0),
                (Saturation, -6.0),
                (Tint, 8.0),
                (GammaB, 0.04),
            ],
            &[(
                E::DeepGlow,
                &[(0, 130.0), (1, 460.0), (2, 38.0), (3, 25.0)],
                Some(Color::rgb(255, 190, 220)),
            )],
        ),
        (
            "Red rage",
            "Only shades of red and black.",
            &[(Contrast, 42.0), (Blacks, -16.0), (Exposure, -0.1), (Vignette, 34.0)],
            &[
                (E::Duotone, &[(0, 88.0)], Some(Color::rgb(214, 18, 28))),
                (E::DeepGlow, &[(0, 50.0), (1, 260.0), (2, 58.0)], None),
            ],
        ),
        (
            "Old film",
            "Brown, scratched and flickering.",
            &[
                (Saturation, -58.0),
                (Temperature, 48.0),
                (Contrast, 8.0),
                (Blacks, 12.0),
                (Grain, 34.0),
                (Vignette, 36.0),
            ],
            &[(E::FilmDust, &[(0, 60.0), (1, 55.0), (2, 30.0)], None), (E::Flicker, &[(0, 26.0)], None)],
        ),
        (
            "Glitch core",
            "Colours apart, a broken signal.",
            &[(Contrast, 26.0), (Saturation, 16.0), (Blacks, -10.0), (Sharpen, 30.0)],
            &[(E::RgbSplit, &[(0, 8.0)], None), (E::Glitch, &[(0, 24.0), (1, 60.0)], None)],
        ),
        (
            "Clean and sharp",
            "Crisp detail and rich colours, as in car and sport edits.",
            &[
                (Contrast, 24.0),
                (Highlights, -14.0),
                (Shadows, 12.0),
                (Blacks, -10.0),
                (Vibrance, 32.0),
                (Sharpen, 60.0),
                (Vignette, 12.0),
            ],
            &[],
        ),
    ]
};

/// Ready-made looks for edits: each with a sentence about it.
pub fn edit_looks() -> &'static [(Preset, &'static str)] {
    static ALL: std::sync::LazyLock<Vec<(Preset, &str)>> = std::sync::LazyLock::new(|| {
        let make = |(name, about, props, effects): &Look| {
            let mut out = Preset { name: (*name).into(), look: true, ..Preset::default() };
            props.iter().for_each(|(p, v)| out.props.set(*p, Time::ZERO, *v));
            for (kind, values, color) in *effects {
                let mut e = Effect::new(*kind);
                values.iter().for_each(|(i, v)| e.params[*i] = Param::new(*v));
                e.color = color.or(e.color);
                out.effects.push(e);
            }
            (out, *about)
        };
        EDIT_LOOKS.iter().map(make).collect()
    });
    &ALL
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClipId, Source};

    fn s(x: f64) -> Time {
        Time::from_secs(x)
    }

    /// Shown from 10 to 14 s at double speed, 3 s into its source.
    fn clip(reversed: bool) -> Clip {
        let mut c = Clip::new(ClipId(1), Source::Adjustment, s(10.0), s(4.0));
        (c.speed, c.offset, c.reversed) = (2.0, s(3.0), reversed);
        c
    }

    /// A zoom from 130 to 100 % in the first half second, quick at first.
    fn punch(c: &mut Clip) {
        let (a, b) = (c.source_time(s(10.0)), c.source_time(s(10.5)));
        let p = c.props.param_mut(Prop::Zoom);
        for (t, v) in [(a, 130.0), (b, 100.0)] {
            p.set_key(t, v);
        }
        p.keys[0].ease = if c.reversed { Ease::In } else { Ease::Out };
    }

    #[test]
    fn keyframes_keep_their_time_from_the_start() {
        let all = Parts { effects: true, colour: true, motion: true };
        for (from, to) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut a = clip(from);
            punch(&mut a);
            a.props.set(Prop::PosX, Time::ZERO, 192.0);
            a.effects.push(Effect::new(EffectKind::Shake));
            let preset = Preset::of("Punch", &a, (1920, 1080), all);
            let mut b = clip(to);
            (b.start, b.speed, b.offset) = (s(50.0), 0.5, s(1.0));
            preset.put(&mut b, (1080, 1920));
            for x in [0.0, 0.1, 0.25, 0.4, 0.5, 2.0] {
                let (want, is) = (a.get(Prop::Zoom, s(10.0 + x)), b.get(Prop::Zoom, s(50.0 + x)));
                assert!((want - is).abs() < 0.01, "{from} {to} at {x}: {is}, not {want}");
            }
            assert_eq!((b.get(Prop::PosX, s(50.0)), b.effects.len()), (108.0, 1));
        }
    }

    #[test]
    fn a_look_replaces_the_one_before() {
        let mut c = clip(false);
        c.effects.push(Effect::new(EffectKind::Shake));
        c.props.set(Prop::Zoom, Time::ZERO, 120.0);
        c.props.set(Prop::Hue, Time::ZERO, 20.0);
        for (look, _) in edit_looks() {
            look.put(&mut c, (1920, 1080));
            assert_eq!(c.effects.len(), 1 + look.effects.len(), "{}", look.name);
            assert_eq!(c.props.0.len(), 1 + look.props.0.len(), "{}", look.name);
        }
        let teal = &edit_looks()[0].0;
        teal.at(50.0).put(&mut c, (1920, 1080));
        assert_eq!((c.get(Prop::Contrast, s(10.0)), c.effects[1].params[0].value), (12.0, 17.5));
        teal.at(0.0).put(&mut c, (1920, 1080));
        assert_eq!(c.props.0.len(), 1);
    }

    #[test]
    fn presets_can_be_shared() {
        let dir = tempfile::tempdir().unwrap();
        let cube = dir.path().join("private").join("mine.cube");
        std::fs::create_dir_all(cube.parent().unwrap()).unwrap();
        std::fs::write(&cube, "LUT_3D_SIZE 2\n").unwrap();
        let mut c = clip(false);
        punch(&mut c);
        c.effects =
            vec![Effect::new(EffectKind::Glow), Effect { file: Some(cube), ..Effect::new(EffectKind::Lut) }];
        let mine = vec![Preset::of("Mine", &c, (1920, 1080), Parts::of(&c))];
        let file = dir.path().join("a.qpresets");
        write_presets(&file, &mine).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("private"));
        let luts = dir.path().join("luts");
        for _ in 0..2 {
            let got = read_presets(&file, &luts).unwrap();
            assert_eq!(got[0].effects[1].file, Some(luts.join("mine.cube")));
            assert_eq!((&got[0].props, &got[0].name), (&mine[0].props, &mine[0].name));
        }
        assert_eq!(std::fs::read_dir(&luts).unwrap().count(), 1);
        std::fs::write(&file, "{}").unwrap();
        assert!(read_presets(&file, &luts).is_err());
    }

    #[test]
    fn a_file_cannot_write_outside_of_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.qpresets");
        std::fs::write(
            &file,
            r#"{"qedit_presets":1,"presets":[],"luts":{"../bad.cube":"x","C:bad.cube":"x"}}"#,
        )
        .unwrap();
        read_presets(&file, &dir.path().join("luts")).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
