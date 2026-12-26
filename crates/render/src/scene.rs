//! What is to be seen at one moment of a sequence, with all numbers worked out: which clips, where,
//! how strong, which frame of which file. No pictures and no graphics card in here.
use crate::geometry::{Motion, Place, fit};
use crate::grade::Grade;
use qedit_core::{
    Backdrop, Blend, Clip, ClipId, Color, EffectKind, Fps, HideStyle, MOST_PARAMS, Media, MediaId, MediaKind,
    Project, Prop, Rect, SeqId, Sequence, Source, Text, TextAnim, Time, Track, TrackRef, TransitionKind,
};
use std::path::PathBuf;
use std::sync::Arc;

/// Sequences can contain each other this deep; also stops one that contains itself.
const DEEPEST: usize = 8;

/// A frame of a file that a scene shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Need {
    pub clip: ClipId,
    pub media: MediaId,
    /// Time in the file: 0 for pictures, never past the last frame. A reversed clip shows the same
    /// frames as it does forwards, so this is already right for it, too.
    pub source: Time,
    /// How large the whole picture is shown, in pixels of the sequence being rendered.
    pub size: (f64, f64),
}

/// One moment of a sequence.
#[derive(Clone, Debug)]
pub struct Scene {
    /// Size of the sequence.
    pub width: u32,
    pub height: u32,
    /// The part of it that fills the output. All of it, unless somebody changes this: exporting a
    /// cropped frame, or a viewer that is zoomed in.
    pub view: Rect,
    /// None = transparent where there is nothing.
    pub background: Option<Color>,
    /// From bottom to top.
    pub items: Vec<Item>,
    needs: Vec<Need>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Layer(Box<Layer>),
    /// `at` goes from 0 (only `from`) to 1 (only `to`), its ease already applied.
    Transition {
        from: Option<Box<Item>>,
        to: Option<Box<Item>>,
        kind: TransitionKind,
        at: f64,
    },
}

/// A clip as it is at this moment.
#[derive(Clone, Debug)]
pub struct Layer {
    pub clip: ClipId,
    pub content: Content,
    /// Size at zoom 100 %, in pixels of the sequence; not known here for texts.
    pub size: (f64, f64),
    pub motion: Motion,
    /// Nothing moves it at the moment, so it may be put on whole pixels to be sharp.
    pub still: bool,
    pub mask: Mask,
    pub flip: (bool, bool),
    /// 0..1, with fades.
    pub opacity: f64,
    pub blend: Blend,
    pub backdrop: Backdrop,
    pub grade: Grade,
    pub effects: Vec<Fx>,
    /// Source time in seconds: what animated effects and grain depend on.
    pub time: f64,
}

#[derive(Clone, Debug)]
pub enum Content {
    /// `alpha`: parts of it may be transparent.
    Media {
        need: Need,
        alpha: bool,
    },
    /// The file is missing.
    Offline,
    Text {
        text: Arc<Text>,
        source: Time,
        clip: (Time, Time),
    },
    Solid(Color),
    /// `strength` 0..1
    Hide {
        style: HideStyle,
        ellipse: bool,
        color: Color,
        strength: f64,
    },
    Adjustment,
    Nested(Box<Scene>),
}

/// The visible part of a picture. The sides are the ones seen on screen (before turning), also when
/// the picture is flipped.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mask {
    /// Shares of the picture that are cut away.
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    /// 0..1. Soft are the cropped sides, or all when none is cropped.
    pub soft: f64,
    /// 0..1, 1 = as round as possible.
    pub round: f64,
}

/// An effect with the values it has now, in the order of `EffectMeta::params`.
#[derive(Clone, Debug, PartialEq)]
pub struct Fx {
    pub kind: EffectKind,
    pub v: [f64; MOST_PARAMS],
    pub color: Color,
    pub file: Option<PathBuf>,
}

impl Fx {
    /// It wouldn't change anything.
    pub fn idle(&self) -> bool {
        match self.kind {
            EffectKind::Posterize | EffectKind::ChromaKey | EffectKind::LumaKey | EffectKind::Mirror => false,
            EffectKind::MotionTile | EffectKind::Kaleidoscope => false,
            // the clip shows other frames, that is all
            EffectKind::FewerPictures => true,
            EffectKind::ZoomBlur => self.v[0] == 0.0 && self.v[3] == 0.0,
            EffectKind::FilmDust => self.v[..3] == [0.0; 3],
            EffectKind::StickerOutline => self.v[0] == 0.0 && self.v[2] == 0.0,
            EffectKind::Pixelate => self.v[0] <= 1.0,
            EffectKind::Scanlines => self.v[0] == 0.0 && self.v[1] == 0.0,
            EffectKind::Halftone => self.v[1] == 0.0,
            EffectKind::DropShadow => self.v[3] == 0.0,
            EffectKind::Lut => self.v[0] == 0.0 || self.file.is_none(),
            _ => self.v[0] == 0.0,
        }
    }
}

impl Scene {
    pub fn blank(width: u32, height: u32) -> Scene {
        let view = Rect { x: 0.0, y: 0.0, w: width as f64, h: height as f64 };
        Scene { width, height, view, background: Some(Color::BLACK), items: vec![], needs: vec![] }
    }
    /// The frames it shows, also those of nested sequences. Clips that are completely covered by
    /// others are left out.
    pub fn needs(&self) -> &[Need] {
        &self.needs
    }
    /// For scenes put together by hand (tests, previews of effects).
    pub fn with(mut self, items: Vec<Item>) -> Scene {
        self.needs.clear();
        items.iter().for_each(|i| gather(i, &mut self.needs));
        self.items = items;
        self
    }
}

fn gather(item: &Item, to: &mut Vec<Need>) {
    match item {
        Item::Layer(l) => match &l.content {
            Content::Media { need, .. } => to.push(*need),
            Content::Nested(s) => to.extend(s.needs()),
            _ => {}
        },
        Item::Transition { from, to: next, .. } => {
            from.iter().chain(next).for_each(|i| gather(i, to));
        }
    }
}

impl Item {
    /// Nothing under it can be seen.
    pub fn covers(&self, frame: (f64, f64)) -> bool {
        let Item::Layer(l) = self else { return false };
        if l.opacity < 1.0 || l.blend != Blend::Normal {
            return false;
        }
        let solid = match &l.content {
            Content::Media { alpha, .. } => !alpha,
            Content::Solid(c) => c.a == 255,
            _ => false,
        };
        match l.backdrop {
            Backdrop::Color(c) if c.a == 255 => {
                return !matches!(l.content, Content::Hide { .. } | Content::Adjustment);
            }
            Backdrop::Blur if solid && !matches!(l.content, Content::Solid(_)) => return true,
            _ => {}
        }
        let keyed = |f: &Fx| matches!(f.kind, EffectKind::ChromaKey | EffectKind::LumaKey);
        let tiled = l.effects.iter().any(|f| f.kind == EffectKind::MotionTile);
        if solid && tiled && !l.effects.iter().any(keyed) {
            return true;
        }
        let place = l.motion.place(frame, l.size);
        let grown = Place { w: place.w + 0.02, h: place.h + 0.02, ..place };
        let corners = [(0.0, 0.0), (frame.0, 0.0), (0.0, frame.1), frame];
        solid
            && l.mask == Mask::default()
            && !l.effects.iter().any(keyed)
            && corners.iter().all(|&(x, y)| grown.contains(x, y))
    }
}

/// What is to be seen of a sequence at t.
pub fn scene(p: &Project, seq: SeqId, t: Time) -> Scene {
    build(p, seq, t, 1.0, 0)
}

/// The frames that will be needed for the first time in the next `ahead`, and when: those of clips
/// that come into view in that time. For opening files early.
pub fn scene_needs_soon(p: &Project, seq: SeqId, t: Time, ahead: Time) -> Vec<(Time, Need)> {
    let mut seen: Vec<ClipId> = scene(p, seq, t).needs().iter().map(|n| n.clip).collect();
    let mut cuts = vec![];
    find_cuts(p, seq, t, t + ahead, 0, &mut cuts);
    cuts.sort();
    cuts.dedup();
    let mut soon = vec![];
    for at in cuts {
        for n in scene(p, seq, at).needs() {
            if !seen.contains(&n.clip) {
                seen.push(n.clip);
                soon.push((at, *n));
            }
        }
    }
    soon
}

/// Times in (from, to] at which other clips come into view, also inside nested sequences.
fn find_cuts(p: &Project, seq: SeqId, from: Time, to: Time, depth: usize, cuts: &mut Vec<Time>) {
    let Some(s) = p.sequence(seq).filter(|_| depth < DEEPEST) else { return };
    for track in &s.video {
        let first = track.clips.partition_point(|c| c.end() <= from);
        for c in track.clips[first..].iter().take_while(|c| c.start <= to) {
            // something it covered may be seen again after its end
            cuts.extend([c.start, c.end()]);
            if let Source::Sequence { id } = c.source {
                let (a, b) = (c.source_time(from.max(c.start)), c.source_time(to.min(c.end())));
                let mut inner = vec![];
                find_cuts(p, id, a.min(b), a.max(b), depth + 1, &mut inner);
                // the first frame on which it is seen
                let frame = s.fps.frame_dur() - Time(1);
                cuts.extend(inner.into_iter().map(|x| s.fps.floor(c.timeline_time(x) + frame)));
            }
        }
    }
    cuts.retain(|x| *x > from && *x <= to);
}

/// The clip at t, whatever its opacity. None when t is outside of it, or it is off or no picture.
pub(crate) fn layer_of(p: &Project, seq: SeqId, clip: ClipId, t: Time) -> Option<Layer> {
    let s = p.sequence(seq)?;
    let c = s.video.iter().find_map(|t| t.clips.iter().find(|c| c.id == clip))?;
    if !c.covers(t) {
        return None;
    }
    let frame = (s.width as f64, s.height as f64);
    // what is inside a nested sequence doesn't matter for its place
    Builder { p, s, frame, scale: 1.0, depth: DEEPEST }.layer(c, t, true)
}

fn build(p: &Project, seq: SeqId, t: Time, scale: f64, depth: usize) -> Scene {
    let Some(s) = p.sequence(seq) else { return Scene::blank(1920, 1080) };
    let frame = (s.width as f64, s.height as f64);
    let b = Builder { p, s, frame, scale, depth };
    let mut items: Vec<Item> = vec![];
    for (i, track) in s.video.iter().enumerate() {
        if !s.audible(TrackRef::video(i)) {
            continue;
        }
        let Some(n) = track.clips.partition_point(|c| c.start <= t).checked_sub(1) else { continue };
        if !track.clips[n].covers(t) {
            continue;
        }
        let Some(item) = b.item(track, n, t) else { continue };
        if item.covers(frame) {
            items.clear();
        }
        items.push(item);
    }
    let mut scene = Scene::blank(s.width, s.height).with(items);
    scene.background = (depth == 0).then_some(s.background);
    scene
}

struct Builder<'a> {
    p: &'a Project,
    s: &'a Sequence,
    frame: (f64, f64),
    /// How large this sequence is shown in the outermost one.
    scale: f64,
    depth: usize,
}

/// 0 at the end of something that lasts `dur`, 1 from `dur` before it on.
fn ramp(left: Time, dur: Time) -> f64 {
    if dur <= Time::ZERO { 1.0 } else { (left.0 as f64 / dur.0 as f64).clamp(0.0, 1.0) }
}

impl Builder<'_> {
    /// Clip i of a track with the transitions it is in.
    fn item(&self, track: &Track, i: usize, t: Time) -> Option<Item> {
        let c = &track.clips[i];
        let mut item = self.layer(c, t, false).map(|l| Item::Layer(Box::new(l)));
        let taken = |n: &Clip| n.on && n.start == c.end() && n.trans_in.is_some();
        if let Some(tr) = c.trans_out.filter(|_| !track.clips.get(i + 1).is_some_and(taken))
            && t < c.end()
            && c.end() - t <= tr.dur
        {
            let at = tr.ease.apply(1.0 - ramp(c.end() - t, tr.dur));
            item = Some(Item::Transition { from: item.map(Box::new), to: None, kind: tr.kind, at });
        }
        if let Some(tr) = c.trans_in
            && t < c.start + tr.dur
        {
            let before = i.checked_sub(1).filter(|&b| track.clips[b].on && track.clips[b].end() == c.start);
            let from = before.and_then(|b| self.item(track, b, t)).map(Box::new);
            let at = tr.ease.apply(ramp(t - c.start, tr.dur));
            item = Some(Item::Transition { from, to: item.map(Box::new), kind: tr.kind, at });
        }
        item.filter(|i| !matches!(i, Item::Transition { from: None, to: None, .. }))
    }

    /// `always`: also when it can't be seen at the moment (faded out).
    fn layer(&self, c: &Clip, t: Time, always: bool) -> Option<Layer> {
        if !c.on || c.dur <= Time::ZERO {
            return None;
        }
        let src = c.source_time(t);
        let get = |p: Prop| c.props.at(p, src);
        let fades = ramp(t - c.start, c.fade_in) * ramp(c.end() - t, c.fade_out);
        let mut opacity = get(Prop::Opacity) / 100.0 * fades;

        // from normal to larger, or from larger to normal, so the frame stays filled
        let slow = get(Prop::SlowZoom) / 100.0;
        let at = (t - c.start).0 as f64 / c.dur.0 as f64;
        let mut zoom = get(Prop::Zoom) / 100.0;
        zoom *= if slow >= 0.0 {
            1.0 + slow * at.clamp(0.0, 1.5)
        } else {
            1.0 - slow * (1.0 - at.clamp(0.0, 1.0))
        };
        let mut pos = (get(Prop::PosX), -get(Prop::PosY));

        let mut effects: Vec<Fx> = c
            .effects
            .iter()
            .filter(|e| e.on)
            .map(|e| {
                let new = |i: usize| e.kind.meta().params.get(i).map_or(0.0, |m| m.default);
                let mut v = std::array::from_fn(|i| e.params.get(i).map_or(new(i), |p| p.at(src)));
                self.now(e.kind, &mut v, t - c.start);
                let color = e.color.or(e.kind.meta().color).unwrap_or(Color::WHITE);
                Fx { kind: e.kind, v, color, file: e.file.clone() }
            })
            .filter(|f| !f.idle())
            .collect();

        let moving = |p: &Prop| c.props.animated(*p);
        let mut still = slow == 0.0 && !Prop::in_group(qedit_core::Group::Transform).any(|p| moving(&p));

        let (content, size) = match &c.source {
            Source::Media { id, .. } => {
                let m = self.p.media(*id).filter(|m| m.kind != MediaKind::Audio)?;
                let size = fit((m.info.width as f64, m.info.height as f64), self.frame);
                let need = Need { clip: c.id, media: *id, source: self.file_time(c, t, m), size: (0.0, 0.0) };
                let alpha = m.info.alpha;
                (if m.offline { Content::Offline } else { Content::Media { need, alpha } }, size)
            }
            Source::Text(text) => {
                let ends = (c.source_time(c.start), c.source_time(c.end()));
                let a = animate(text, (t - c.start).secs(), (c.end() - t).secs(), c.dur.secs());
                opacity *= a.alpha;
                zoom *= a.scale;
                pos.1 += a.down * self.frame.1;
                still &= a.scale == 1.0 && a.down == 0.0;
                if a.blur > 0.0 {
                    let mut v = [0.0; MOST_PARAMS];
                    v[0] = a.blur * self.frame.0.min(self.frame.1);
                    effects.push(Fx { kind: EffectKind::Blur, v, color: Color::WHITE, file: None });
                }
                (Content::Text { text: Arc::new((**text).clone()), source: src, clip: ends }, (0.0, 0.0))
            }
            Source::Solid { color } => (Content::Solid(*color), self.frame),
            Source::Hide { style, ellipse, color } => {
                let strength = get(Prop::Strength) / 100.0;
                let size = (get(Prop::BoxW) / 100.0 * self.frame.0, get(Prop::BoxH) / 100.0 * self.frame.1);
                (Content::Hide { style: *style, ellipse: *ellipse, color: *color, strength }, size)
            }
            Source::Adjustment => (Content::Adjustment, self.frame),
            Source::Sequence { id } => {
                let inner = self.p.sequence(*id)?;
                let size = fit((inner.width as f64, inner.height as f64), self.frame);
                let shown = self.scale * zoom * size.0 / inner.width.max(1) as f64;
                let last = inner.end() - inner.fps.frame_dur();
                let at = inner.fps.floor(self.source_frame(c, t).min(last).max(Time::ZERO));
                let deeper = if self.depth < DEEPEST {
                    build(self.p, *id, at, shown, self.depth + 1)
                } else {
                    Scene { background: None, ..Scene::blank(inner.width, inner.height) }
                };
                (Content::Nested(Box::new(deeper)), size)
            }
        };

        let part = |p: Prop| get(p) / 100.0;
        let mask = Mask {
            left: part(Prop::CropL),
            top: part(Prop::CropT),
            right: part(Prop::CropR),
            bottom: part(Prop::CropB),
            soft: part(Prop::CropSoft),
            round: part(Prop::Round),
        };
        let gone = opacity <= 0.0 || mask.left + mask.right >= 1.0 || mask.top + mask.bottom >= 1.0;
        if gone && !always {
            return None;
        }
        let motion = Motion {
            pos,
            scale: (zoom * part(Prop::ScaleX), zoom * part(Prop::ScaleY)),
            turn: get(Prop::Rotation),
            anchor: (part(Prop::AnchorX), -part(Prop::AnchorY)),
        };
        let mut l = Layer {
            clip: c.id,
            content,
            size,
            motion,
            still,
            mask,
            flip: (c.flip_h, c.flip_v),
            opacity,
            blend: c.blend,
            backdrop: c.backdrop,
            grade: Grade::of(&c.props, src),
            effects,
            time: src.secs(),
        };
        if let Content::Media { need, .. } = &mut l.content {
            need.size = (size.0 * motion.scale.0 * self.scale, size.1 * motion.scale.1 * self.scale);
        }
        Some(l)
    }

    /// Effects that count from the clip's start: how strong they are `into` it.
    fn now(&self, kind: EffectKind, v: &mut [f64; MOST_PARAMS], into: Time) {
        let secs = into.secs();
        match kind {
            EffectKind::Flash if v[1] > 0.0 => {
                let (x, fade) = ((secs * v[1] + 1e-6).fract(), v[2] / 100.0);
                let left = 1.0 - (x - 0.5 * (1.0 - fade)).max(0.0) / fade.max(1e-3);
                v[0] *= left.clamp(0.0, 1.0).powf(1.5);
            }
            EffectKind::Flicker => {
                // an exposure: mostly a little darker, now and then a jump
                let at = 46.2 + secs * (3.0 + 15.0 * v[1] / 100.0);
                let (n, x) = (at.floor(), at.fract());
                let one = |i: f64| ((i * 127.1 + 11.7).sin() * 43758.547).rem_euclid(1.0);
                let slow = one(n) + (one(n + 1.0) - one(n)) * x * x * (3.0 - 2.0 * x);
                let jump = if one(n + 0.5) > 0.8 { -0.5 } else { 0.0 };
                v[0] *= 0.9 * slow - 0.6 + jump;
            }
            EffectKind::ImpactFrame => {
                let frame = self.s.fps.frame(into);
                if v[1] >= 1.0 && frame >= v[1].round() as i64 {
                    v[0] = 0.0;
                }
                if v[5] > 0.5 && frame % 2 == 1 {
                    v[4] = 1.0 - v[4];
                }
            }
            _ => {}
        }
    }

    /// With fewer pictures a second, each stays for several frames.
    fn held(&self, c: &Clip, t: Time) -> Time {
        let few = c.effects.iter().find(|e| e.on && e.kind == EffectKind::FewerPictures);
        let Some(p) = few.and_then(|e| e.params.first()) else { return t };
        let rate = p.at(c.source_time(t)).max(0.1);
        if rate >= self.s.fps.as_f64() {
            return t;
        }
        let one = Time::from_secs(1.0 / rate);
        let n = ((t - c.start).0 as f64 / one.0 as f64 + 1e-6).floor();
        c.start + self.s.fps.floor(one.scale(n) + Time(self.s.fps.frame_dur().0 / 100))
    }

    /// Source time of the frame at t; for a reversed clip that of the frame which ends there.
    fn source_frame(&self, c: &Clip, t: Time) -> Time {
        let t = self.held(c, t);
        c.source_time(if c.reversed { t + self.s.fps.frame_dur() } else { t })
    }
    fn file_time(&self, c: &Clip, t: Time, m: &Media) -> Time {
        if m.kind == MediaKind::Image {
            return Time::ZERO;
        }
        let at = self.source_frame(c, t);
        let last = m.info.dur - m.info.fps.unwrap_or(self.s.fps).frame_dur();
        let at = if m.info.dur > Time::ZERO { at.min(last) } else { at };
        at.max(Time::ZERO)
    }
}

/// How a text differs from its place and look while it comes in or leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub alpha: f64,
    pub scale: f64,
    /// Share of the frame's height it is too low.
    pub down: f64,
    /// Radius as a share of the frame's shorter side.
    pub blur: f64,
}

/// `into` and `left`: seconds since the clip's start and until its end. Typewriter and word by word
/// are done by the text engine.
pub fn animate(text: &Text, into: f64, left: f64, dur: f64) -> Move {
    let mut m = Move { alpha: 1.0, scale: 1.0, down: 0.0, blur: 0.0 };
    for (kind, secs, leaving) in [(text.anim_in, into, false), (text.anim_out, left, true)] {
        let long: f64 = match kind {
            TextAnim::Fade => 0.3,
            TextAnim::Pop => 0.2,
            TextAnim::SlideUp | TextAnim::SlideDown => 0.25,
            TextAnim::Blur => 0.35,
            TextAnim::None | TextAnim::Typewriter | TextAnim::WordByWord => continue,
        };
        let x = (secs / long.min(dur * 0.45).max(1e-6)).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - x).powi(3);
        // "Slide up" comes from below and leaves upwards
        let way = if (kind == TextAnim::SlideUp) != leaving { 0.05 } else { -0.05 };
        match kind {
            TextAnim::Fade => m.alpha *= x,
            TextAnim::Pop => {
                m.scale *= if x < 0.6 { 0.6 + 0.5 * x / 0.6 } else { 1.1 - 0.1 * (x - 0.6) / 0.4 };
                m.alpha *= (x * 3.0).min(1.0);
            }
            TextAnim::Blur => {
                m.blur += 0.03 * (1.0 - e);
                m.alpha *= x;
            }
            _ => {
                m.down += way * (1.0 - e);
                m.alpha *= (x * 1.5).min(1.0);
            }
        }
    }
    m
}

/// The rate at which film grain changes, whatever that of the sequence is.
pub(crate) const GRAIN_FPS: Fps = Fps::new(24, 1);

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::{Ease, MediaInfo, Transition};

    fn s(x: f64) -> Time {
        Time::from_secs(x)
    }

    /// V1: two videos a (0-4 s) and b (4-8 s) of 10 s, V2 empty.
    fn project() -> (Project, ClipId, ClipId) {
        let mut p = Project::new(1920, 1080, Fps::new(25, 1), 2, 0);
        let mut clip = |start: f64, offset: f64| {
            let id = MediaId(p.new_id());
            let info = MediaInfo { dur: s(10.0), width: 1920, height: 1080, ..MediaInfo::default() };
            p.media.push(Media {
                id,
                path: "x.mp4".into(),
                rel: None,
                name: "x".into(),
                kind: MediaKind::Video,
                info,
                bin: None,
                label: Default::default(),
                mark_in: None,
                mark_out: None,
                proxy: None,
                offline: false,
            });
            let mut c = Clip::new(ClipId(p.new_id()), Source::Media { id, stream: 0 }, s(start), s(4.0));
            c.offset = s(offset);
            let c_id = c.id;
            p.seq_mut().video[0].clips.push(c);
            c_id
        };
        let (a, b) = (clip(0.0, 1.0), clip(4.0, 2.0));
        (p, a, b)
    }

    #[test]
    fn frames_of_plain_reversed_and_fast_clips() {
        let (mut p, a, b) = project();
        let need = |p: &Project, t: f64| scene(p, p.active, s(t)).needs()[0];
        assert_eq!((need(&p, 1.0).clip, need(&p, 1.0).source), (a, s(2.0)));
        assert_eq!((need(&p, 4.0).clip, need(&p, 4.0).source), (b, s(2.0)));
        p.seq_mut().clip_mut(a).unwrap().reversed = true;
        // the last of its frames first: 1 s + 4 s - one frame
        assert_eq!(need(&p, 0.0).source, s(4.96));
        assert_eq!(need(&p, 3.96).source, s(1.0));
        let c = p.seq_mut().clip_mut(b).unwrap();
        (c.speed, c.offset) = (2.0, s(5.0));
        assert_eq!(need(&p, 5.0).source, s(7.0));
        // the file ends at 10 s; its last frame stays
        assert_eq!(need(&p, 7.9).source, s(9.96));
    }

    #[test]
    fn fewer_pictures_stay_longer() {
        let (mut p, a, _) = project();
        let mut e = qedit_core::Effect::new(EffectKind::FewerPictures);
        e.params[0].value = 10.0;
        p.seq_mut().clip_mut(a).unwrap().effects.push(e);
        let need = |p: &Project, frame: i64| {
            let now = scene(p, p.active, p.seq().fps.time(frame));
            assert!(matches!(&now.items[..], [Item::Layer(l)] if l.effects.is_empty()));
            p.seq().fps.frame(now.needs()[0].source) - 25
        };
        let shown: Vec<i64> = (0..11).map(|n| need(&p, n)).collect();
        assert_eq!(shown, [0, 0, 0, 2, 2, 5, 5, 5, 7, 7, 10]);
        p.seq_mut().clip_mut(a).unwrap().effects[0].params[0].value = 30.0;
        assert_eq!((need(&p, 1), need(&p, 7)), (1, 7));
    }

    #[test]
    fn transitions_keep_the_clip_before() {
        let (mut p, a, b) = project();
        let tr = Transition { kind: TransitionKind::Dissolve, dur: s(1.0), ease: Ease::Linear };
        p.seq_mut().clip_mut(b).unwrap().trans_in = Some(tr);
        p.seq_mut().clip_mut(a).unwrap().trans_out = Some(tr);
        assert!(matches!(scene(&p, p.active, s(3.5)).items[..], [Item::Layer(_)]));
        let now = scene(&p, p.active, s(4.4));
        let [Item::Transition { from: Some(_), to: Some(_), at, .. }] = &now.items[..] else { panic!() };
        assert!((at - 0.4).abs() < 1e-9);
        let needs: Vec<_> = now.needs().iter().map(|n| (n.clip, n.source)).collect();
        assert_eq!(needs, [(a, s(5.4)), (b, s(2.4))]);
        assert!(matches!(scene(&p, p.active, s(5.0)).items[..], [Item::Layer(_)]));
        // with nothing after it, its own way out counts
        p.seq_mut().video[0].clips.pop();
        let now = scene(&p, p.active, s(3.75));
        let [Item::Transition { from: Some(_), to: None, at, .. }] = &now.items[..] else { panic!() };
        assert!((at - 0.75).abs() < 1e-9);
    }

    #[test]
    fn covered_clips_need_no_frames() {
        let (mut p, a, b) = project();
        let mut top = p.seq_mut().video[0].clips.remove(1);
        top.start = Time::ZERO;
        p.seq_mut().video[1].clips.push(top);
        let clips =
            |p: &Project| scene(p, p.active, s(1.0)).needs().iter().map(|n| n.clip).collect::<Vec<_>>();
        let set = |p: &mut Project, prop, v| p.seq_mut().clip_mut(b).unwrap().props.set(prop, Time::ZERO, v);
        assert_eq!(clips(&p), [b]);
        set(&mut p, Prop::Opacity, 50.0);
        assert_eq!(clips(&p), [a, b]);
        set(&mut p, Prop::Opacity, 100.0);
        set(&mut p, Prop::Rotation, 3.0);
        assert_eq!(clips(&p), [a, b]);
        set(&mut p, Prop::Zoom, 200.0);
        assert_eq!(clips(&p), [b]);
        p.seq_mut().video[1].on = false;
        assert_eq!(clips(&p), [a]);
    }

    #[test]
    fn frames_to_come() {
        let (p, _, b) = project();
        assert!(scene_needs_soon(&p, p.active, s(1.0), s(2.0)).is_empty());
        let soon = scene_needs_soon(&p, p.active, s(3.0), s(2.0));
        assert_eq!(
            soon.iter().map(|(t, n)| (*t, n.clip, n.source)).collect::<Vec<_>>(),
            [(s(4.0), b, s(2.0))]
        );
    }

    #[test]
    fn nested_sequences_and_loops() {
        let (mut p, a, b) = project();
        let inner = p.active;
        let outer = p.add_sequence("Outer", 1080, 1920, Fps::new(25, 1), 1, 0);
        let mut c = Clip::new(ClipId(p.new_id()), Source::Sequence { id: inner }, s(10.0), s(4.0));
        c.offset = s(1.0);
        p.sequences[1].video[0].clips.push(c);
        let now = scene(&p, outer, s(10.0));
        assert_eq!((now.needs()[0].clip, now.needs()[0].source), (a, s(2.0)));
        assert!((now.needs()[0].size.0 - 1080.0).abs() < 1e-6);
        // the cut inside it is seen coming: 4 s in there is 13 s out here
        let soon = scene_needs_soon(&p, outer, s(12.0), s(2.0));
        assert_eq!(soon.iter().map(|(t, n)| (*t, n.clip)).collect::<Vec<_>>(), [(s(13.0), b)]);
        // a sequence inside itself must not hang
        let me = Clip::new(ClipId(p.new_id()), Source::Sequence { id: outer }, s(0.0), s(4.0));
        p.sequences[1].video[0].clips.insert(0, me);
        scene(&p, outer, s(1.0));
    }
}
