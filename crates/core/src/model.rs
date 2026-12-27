//! What a project consists of. Times are ticks on the timeline unless said otherwise.
use crate::{Beats, Ease, Effect, Fps, Mask, Prop, Props, SpeedPoint, Time, Warp};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

macro_rules! ids {
    ($($name:ident)*) => {$(
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);
    )*};
}
ids!(MediaId BinId SeqId TrackId ClipId LinkId MarkerId MaskId);

/// Written as "#rrggbb" or "#rrggbbaa".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const WHITE: Color = Color::rgb(255, 255, 255);
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
    pub fn hex(text: &str) -> Option<Color> {
        let t = text.trim().trim_start_matches('#');
        if !t.is_ascii() {
            return None;
        }
        let part = |i: usize| u8::from_str_radix(t.get(i..i + 2)?, 16).ok();
        match t.len() {
            6 => Some(Color::rgb(part(0)?, part(2)?, part(4)?)),
            8 => Some(Color { r: part(0)?, g: part(2)?, b: part(4)?, a: part(6)? }),
            _ => None,
        }
    }
}
impl From<Color> for String {
    fn from(c: Color) -> String {
        let s = format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b);
        if c.a == 255 { s } else { format!("{s}{:02x}", c.a) }
    }
}
impl TryFrom<String> for Color {
    type Error = String;
    fn try_from(s: String) -> Result<Color, String> {
        Color::hex(&s).ok_or(format!("not a colour: {s}"))
    }
}

/// The colour people mark clips, media and markers with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    #[default]
    None,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
    Gray,
}

// ---------------------------------------------------------------- project and media

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Version of the file format; the Python versions (up to 2.x) wrote no such key.
    pub format: u32,
    /// The last id given out, see new_id().
    pub last_id: u64,
    #[serde(default)]
    pub media: Vec<Media>,
    #[serde(default)]
    pub bins: Vec<Bin>,
    pub sequences: Vec<Sequence>,
    /// The sequence (timeline) being edited.
    pub active: SeqId,
    /// The export settings last used, kept as the export page wrote them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<serde_json::Value>,
}

pub const FORMAT: u32 = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bin {
    pub id: BinId,
    pub name: String,
    #[serde(default)]
    pub parent: Option<BinId>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    #[default]
    Video,
    Image,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: MediaId,
    pub path: PathBuf,
    /// Path from the project file's folder, so a project can be moved together with its media.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
    pub name: String,
    pub kind: MediaKind,
    pub info: MediaInfo,
    #[serde(default)]
    pub bin: Option<BinId>,
    #[serde(default)]
    pub label: Label,
    /// In and out point set in the source viewer.
    #[serde(default)]
    pub mark_in: Option<Time>,
    #[serde(default)]
    pub mark_out: Option<Time>,
    /// Small, quick to decode copy for the preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<PathBuf>,
    /// Where the beats of its sound are, once somebody has looked for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<Beats>,
    /// The file is missing; found out on loading, not saved.
    #[serde(skip)]
    pub offline: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaInfo {
    /// Zero for images.
    pub dur: Time,
    /// Upright size: a rotation flag in the file is already applied.
    pub width: u32,
    pub height: u32,
    pub fps: Option<Fps>,
    /// The frame rate varies, as in many phone videos and screen recordings; fps is the usual one.
    pub vfr: bool,
    /// Every picture is made of two half pictures, as in old camcorder videos.
    pub interlaced: bool,
    /// The time stamp in the file that counts as zero: its first picture (or sound).
    pub start: Time,
    pub alpha: bool,
    pub codec: String,
    pub pix_fmt: String,
    /// ffprobe's names, e.g. "bt709", "smpte2084"; empty = the file doesn't say.
    pub matrix: String,
    pub transfer: String,
    pub primaries: String,
    pub range: String,
    pub audio: Vec<AudioStream>,
    pub bytes: u64,
    /// Seconds since 1970.
    pub modified: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioStream {
    pub codec: String,
    pub channels: u32,
    pub rate: u32,
    pub title: String,
}

// ---------------------------------------------------------------- sequences and tracks

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub id: SeqId,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: Fps,
    /// The first real video added still decides the frame rate.
    #[serde(default)]
    pub fps_open: bool,
    /// V1 first; higher ones cover lower ones.
    pub video: Vec<Track>,
    /// A1 first; all are mixed.
    pub audio: Vec<Track>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// Marked part: what is exported and looped. None = from the start / to the end.
    #[serde(default)]
    pub mark_in: Option<Time>,
    #[serde(default)]
    pub mark_out: Option<Time>,
    /// The part of the picture that is exported.
    #[serde(default)]
    pub crop: Option<Rect>,
    /// Size of the exported picture if it isn't that of the frame (or crop).
    #[serde(default)]
    pub out_size: Option<(u32, u32)>,
    #[serde(default = "black")]
    pub background: Color,
}

fn black() -> Color {
    Color::BLACK
}

/// In pixels of the sequence, from its top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: MarkerId,
    pub t: Time,
    /// Zero = a point in time, else a range.
    #[serde(default)]
    pub dur: Time,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub label: Label,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
}

/// V1 is (Video, 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackRef {
    pub kind: TrackKind,
    pub index: usize,
}

impl TrackRef {
    pub const fn video(index: usize) -> TrackRef {
        TrackRef { kind: TrackKind::Video, index }
    }
    pub const fn audio(index: usize) -> TrackRef {
        TrackRef { kind: TrackKind::Audio, index }
    }
    /// "V1", "A2"
    pub fn code(self) -> String {
        format!("{}{}", if self.kind == TrackKind::Video { 'V' } else { 'A' }, self.index + 1)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: TrackId,
    pub name: Option<String>,
    /// Shown / heard.
    pub on: bool,
    pub solo: bool,
    pub lock: bool,
    /// Decibels.
    pub gain: f64,
    /// -100 left .. 100 right
    pub pan: f64,
    /// Music: gets quieter while the other audio tracks are heard.
    pub duck: bool,
    /// How much quieter, in % of the usual.
    pub duck_by: f64,
    /// Colour of its header, and of its clips for those who like it that way.
    #[serde(skip_serializing_if = "is_default")]
    pub label: Label,
    /// Height on the timeline, in points.
    pub height: f32,
    /// Sorted by start; two clips never overlap.
    pub clips: Vec<Clip>,
}

impl Default for Track {
    fn default() -> Track {
        Track {
            id: TrackId::default(),
            name: None,
            on: true,
            solo: false,
            lock: false,
            gain: 0.0,
            pan: 0.0,
            duck: false,
            duck_by: 100.0,
            label: Label::None,
            height: 56.0,
            clips: vec![],
        }
    }
}

// ---------------------------------------------------------------- clips

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub source: Source,
    /// Place on the timeline.
    pub start: Time,
    pub dur: Time,
    /// Time in the source at the clip's start (for a reversed clip: at its end). Pictures, text and
    /// so on have a source without beginning or end, for keyframes and timed words.
    #[serde(default)]
    pub offset: Time,
    /// 1.0 = normal, 2.0 = twice as fast. With a ramp: the factor for all of it.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f64,
    /// Time remapping: how fast it goes where, sorted by time in the source. Empty = the same everywhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ramp: Vec<SpeedPoint>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reversed: bool,
    /// What is shown between two pictures of a file that plays slower than the timeline runs.
    #[serde(default, skip_serializing_if = "is_default")]
    pub between: Between,
    /// Which movement Prop::MotionBlur smears.
    #[serde(default, skip_serializing_if = "is_default")]
    pub blur_of: BlurOf,
    /// Another speed doesn't change the pitch of the sound.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub keep_pitch: bool,
    /// Clips with the same link (a video and its sound) are selected and moved together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub label: Label,
    /// Off: stays on the timeline, but isn't seen or heard.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub on: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub props: Props,
    #[serde(default, skip_serializing_if = "is_default")]
    pub flip_h: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub flip_v: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: Blend,
    /// What fills the frame around a picture of another shape.
    #[serde(default, skip_serializing_if = "is_default")]
    pub backdrop: Backdrop,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// Shapes that say which part of the picture is seen, the first one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<Mask>,
    /// They cut nothing away: they say where the clip's colours and effects work.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mask_effects: bool,
    /// Fades of picture or sound at the clip's ends, on top of everything else.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fade_in: Time,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fade_out: Time,
    /// How the clip comes in. When another clip ends right where this one starts, that one goes on
    /// underneath for as long (its last frame stays if its file has no more). Sound: a crossfade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trans_in: Option<Transition>,
    /// How the clip leaves when no clip with a trans_in follows directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trans_out: Option<Transition>,
    /// Sound: hum, hiss and noise between the words are taken out.
    #[serde(default, skip_serializing_if = "is_default")]
    pub clean_voice: bool,
    /// Sound: how many semitones higher or lower it is, without getting shorter or longer.
    #[serde(default, skip_serializing_if = "is_default")]
    pub pitch: f64,
    /// From a template: always as long as the other clips together.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fill: bool,
}

fn one() -> f64 {
    1.0
}
fn yes() -> bool {
    true
}
fn is_one(v: &f64) -> bool {
    *v == 1.0
}
fn is_true(v: &bool) -> bool {
    *v
}
fn is_false(v: &bool) -> bool {
    !*v
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// On a video track the picture, on an audio track the file's audio stream number `stream`.
    Media {
        id: MediaId,
        #[serde(default)]
        stream: u32,
    },
    Text(Box<Text>),
    Solid {
        color: Color,
    },
    /// Blurs or covers what is under it; its size and strength are the HideBox props.
    Hide {
        style: HideStyle,
        #[serde(default)]
        ellipse: bool,
        color: Color,
    },
    /// Its colours and effects apply to everything under it.
    Adjustment,
    /// Another sequence of the project.
    Sequence {
        id: SeqId,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HideStyle {
    #[default]
    Blur,
    Pixels,
    Solid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    #[default]
    None,
    /// The picture itself, filling the frame, blurred.
    Blur,
    Color(Color),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    #[default]
    Normal,
    Add,
    Screen,
    Lighten,
    Multiply,
    Darken,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
}

impl Blend {
    pub const ALL: [(Blend, &str); 10] = [
        (Blend::Normal, "Normal"),
        (Blend::Add, "Add"),
        (Blend::Screen, "Screen"),
        (Blend::Lighten, "Lighten"),
        (Blend::Multiply, "Multiply"),
        (Blend::Darken, "Darken"),
        (Blend::Overlay, "Overlay"),
        (Blend::SoftLight, "Soft light"),
        (Blend::HardLight, "Hard light"),
        (Blend::Difference, "Difference"),
    ];
}

/// How slow motion gets the pictures that the file doesn't have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Between {
    /// None: every picture of the file stays until the next one.
    #[default]
    Nearest,
    /// One picture fades into the next.
    Blend,
    /// What moves is found and put where it is at that moment.
    Motion,
}

impl Between {
    pub const ALL: [(Between, &str); 3] =
        [(Between::Nearest, "Off"), (Between::Blend, "Blend"), (Between::Motion, "Optical flow")];
}

/// The movement that motion blur is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlurOf {
    /// Made in the editor: keyframes, transitions, shaking, animated text.
    #[default]
    Made,
    /// What moves in the video itself.
    Picture,
    Both,
}

impl BlurOf {
    pub const ALL: [(BlurOf, &str); 3] =
        [(BlurOf::Made, "Animation"), (BlurOf::Picture, "Video"), (BlurOf::Both, "Both")];
    pub fn made(self) -> bool {
        self != BlurOf::Picture
    }
    pub fn picture(self) -> bool {
        self != BlurOf::Made
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    pub dur: Time,
    #[serde(default)]
    pub ease: Ease,
}

macro_rules! transitions {
    ($($id:ident $group:literal $name:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum TransitionKind { $($id),* }
        impl TransitionKind {
            /// (kind, group, name)
            pub const ALL: &[(TransitionKind, &str, &str)] = &[$((TransitionKind::$id, $group, $name)),*];
            pub fn name(self) -> &'static str { Self::ALL[self as usize].2 }
        }
    };
}
transitions! {
    Dissolve "Dissolve" "Cross dissolve";
    DipBlack "Dissolve" "Dip to black";
    DipWhite "Dissolve" "Dip to white";
    BlurOver "Dissolve" "Blur over";
    Flash "Dissolve" "Flash";
    LumaFade "Dissolve" "Luma fade";
    Ink "Dissolve" "Ink";
    FilmBurn "Dissolve" "Film burn";
    RgbSplit "Dissolve" "RGB split";
    SlideLeft "Slide" "Slide left";
    SlideRight "Slide" "Slide right";
    SlideUp "Slide" "Slide up";
    SlideDown "Slide" "Slide down";
    PushLeft "Push" "Push left";
    PushRight "Push" "Push right";
    PushUp "Push" "Push up";
    PushDown "Push" "Push down";
    WipeLeft "Wipe" "Wipe left";
    WipeRight "Wipe" "Wipe right";
    WipeUp "Wipe" "Wipe up";
    WipeDown "Wipe" "Wipe down";
    Iris "Wipe" "Iris";
    Clock "Wipe" "Clock wipe";
    Shutter "Wipe" "Shutter";
    ZoomIn "Motion" "Zoom in";
    ZoomOut "Motion" "Zoom out";
    Spin "Motion" "Spin";
    Glitch "Motion" "Glitch";
    WhipLeft "Motion" "Whip left";
    WhipRight "Motion" "Whip right";
    WhipUp "Motion" "Whip up";
    WhipDown "Motion" "Whip down";
    ThroughIn "Motion" "Zoom through";
    ThroughOut "Motion" "Zoom through, out";
    Whirl "Motion" "Whirl";
    ShakeCut "Motion" "Shake cut";
    Stretch "Motion" "Stretch";
    Elastic "Motion" "Elastic push";
    Flip "Motion" "3D flip";
    Cube "Motion" "3D cube";
}

impl TransitionKind {
    /// The movement a new one starts with. Those made for fast cuts speed up and slow down by themselves.
    pub fn ease(self) -> Ease {
        use TransitionKind::*;
        match self {
            WhipLeft | WhipRight | WhipUp | WhipDown | ThroughIn | ThroughOut | Whirl | ShakeCut
            | Stretch | Elastic | Flip | Cube | Flash | FilmBurn | RgbSplit | Shutter => Ease::Linear,
            _ => Ease::InOut,
        }
    }
}

// ---------------------------------------------------------------- text and captions

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Text {
    pub text: String,
    /// When each word is spoken, in the clip's source time; empty for typed text.
    pub words: Vec<Word>,
    /// Made from speech or a subtitle file: listed in the captions panel, exported as subtitles.
    pub caption: bool,
    /// Full font name, e.g. "Montserrat SemiBold".
    pub font: String,
    /// Height of a line in % of the frame's shorter side.
    pub size: f64,
    pub color: Color,
    pub align: Align,
    /// % of the font's own line height.
    pub line_height: f64,
    /// Extra space between letters, % of the size.
    pub spacing: f64,
    pub upper: bool,
    pub underline: bool,
    /// % of the size.
    pub outline: f64,
    pub outline_color: Color,
    /// % of the size; 0 = none.
    pub shadow: f64,
    pub shadow_color: Color,
    /// Opacity of a box behind the text, in %.
    pub box_opacity: f64,
    pub box_color: Color,
    /// Roundness of the box corners, in %.
    pub box_round: f64,
    /// Lines break to stay within this many % of the frame's width; 0 = only where they are typed.
    pub wrap: f64,
    /// The word being spoken is shown in highlight_color.
    pub highlight: bool,
    pub highlight_color: Color,
    /// The highlight is a box behind the word instead of its colour.
    pub highlight_box: bool,
    pub anim_in: TextAnim,
    pub anim_out: TextAnim,
    /// How fast it comes and goes, in %. Words that follow speech keep to it.
    pub in_speed: f64,
    pub out_speed: f64,
}

impl Default for Text {
    fn default() -> Text {
        Text {
            text: String::new(),
            words: vec![],
            caption: false,
            font: "Montserrat SemiBold".into(),
            size: 8.5,
            color: Color::WHITE,
            align: Align::Center,
            line_height: 100.0,
            spacing: 0.0,
            upper: false,
            underline: false,
            outline: 8.0,
            outline_color: Color::BLACK,
            shadow: 0.0,
            shadow_color: Color::BLACK,
            box_opacity: 0.0,
            box_color: Color::BLACK,
            box_round: 20.0,
            wrap: 0.0,
            highlight: false,
            highlight_color: Color::rgb(255, 214, 10),
            highlight_box: false,
            anim_in: TextAnim::None,
            anim_out: TextAnim::None,
            in_speed: 100.0,
            out_speed: 100.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub start: Time,
    pub end: Time,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAnim {
    #[default]
    None,
    Fade,
    Pop,
    SlideUp,
    SlideDown,
    Typewriter,
    WordByWord,
    Blur,
}

impl TextAnim {
    pub const ALL: [(TextAnim, &str); 8] = [
        (TextAnim::None, "None"),
        (TextAnim::Fade, "Fade"),
        (TextAnim::Pop, "Pop"),
        (TextAnim::SlideUp, "Slide up"),
        (TextAnim::SlideDown, "Slide down"),
        (TextAnim::Typewriter, "Typewriter"),
        (TextAnim::WordByWord, "Word by word"),
        (TextAnim::Blur, "Blur"),
    ];
}

// ---------------------------------------------------------------- helpers

impl Clip {
    pub fn new(id: ClipId, source: Source, start: Time, dur: Time) -> Clip {
        Clip {
            id,
            source,
            start,
            dur,
            offset: Time::ZERO,
            speed: 1.0,
            ramp: vec![],
            reversed: false,
            between: Between::Nearest,
            blur_of: BlurOf::Made,
            keep_pitch: true,
            link: None,
            name: None,
            label: Label::None,
            on: true,
            props: Props::default(),
            flip_h: false,
            flip_v: false,
            blend: Blend::Normal,
            backdrop: Backdrop::None,
            effects: vec![],
            masks: vec![],
            mask_effects: false,
            fade_in: Time::ZERO,
            fade_out: Time::ZERO,
            trans_in: None,
            trans_out: None,
            clean_voice: false,
            pitch: 0.0,
            fill: false,
        }
    }
    pub fn end(&self) -> Time {
        self.start + self.dur
    }
    pub fn covers(&self, t: Time) -> bool {
        self.start <= t && t < self.end()
    }
    pub fn warp(&self) -> Warp {
        Warp::new(&self.ramp, self.speed)
    }
    /// Time in the source, `d` of the timeline after the source was at `from` (both may be before the clip's start or
    /// after its end). Played forwards.
    pub fn source_after(&self, from: Time, d: Time) -> Time {
        if self.ramp.is_empty() {
            return from + d.scale(self.speed);
        }
        let w = self.warp();
        Time(w.source(w.timeline(from.0 as f64) + d.0 as f64).round() as i64)
    }
    /// How long the clip takes for its source from `from` to `to`.
    pub fn timeline_len(&self, from: Time, to: Time) -> Time {
        if self.ramp.is_empty() {
            return (to - from).scale(1.0 / self.speed);
        }
        let w = self.warp();
        Time((w.timeline(to.0 as f64) - w.timeline(from.0 as f64)).round() as i64)
    }
    /// The time in the source after the last one the clip shows (reversed: at its start).
    pub fn source_end(&self) -> Time {
        self.source_after(self.offset, self.dur)
    }
    /// Time in the source at timeline time t (also before the start and after the end).
    pub fn source_time(&self, t: Time) -> Time {
        let into = t - self.start;
        if self.reversed && self.ramp.is_empty() {
            return self.source_end() - into.scale(self.speed);
        }
        self.source_after(self.offset, if self.reversed { self.dur - into } else { into })
    }
    /// The other way round.
    pub fn timeline_time(&self, source: Time) -> Time {
        let into = if self.reversed {
            self.timeline_len(source, self.source_end())
        } else {
            self.timeline_len(self.offset, source)
        };
        self.start + into
    }
    /// How fast it goes at timeline time t.
    pub fn speed_at(&self, t: Time) -> f64 {
        if self.ramp.is_empty() { self.speed } else { self.warp().speed(self.source_time(t).0 as f64) }
    }
    /// Its usual speed: how much of the source is shown in how much time.
    pub fn mean_speed(&self) -> f64 {
        if self.ramp.is_empty() || self.dur <= Time::ZERO {
            return self.speed;
        }
        (self.source_end() - self.offset).0 as f64 / self.dur.0 as f64
    }
    /// Whether its sound and pictures are neither faster nor slower than in the source.
    pub fn plain_speed(&self) -> bool {
        self.speed == 1.0 && self.ramp.is_empty()
    }
    /// A number of the clip at timeline time t.
    pub fn get(&self, p: Prop, t: Time) -> f64 {
        self.props.at(p, self.source_time(t))
    }
    pub fn media(&self) -> Option<MediaId> {
        match self.source {
            Source::Media { id, .. } => Some(id),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&Text> {
        match &self.source {
            Source::Text(t) => Some(t),
            _ => None,
        }
    }
    pub fn text_mut(&mut self) -> Option<&mut Text> {
        match &mut self.source {
            Source::Text(t) => Some(t),
            _ => None,
        }
    }
    pub fn mask(&self, id: MaskId) -> Option<&Mask> {
        self.masks.iter().find(|m| m.id == id)
    }
    pub fn mask_mut(&mut self, id: MaskId) -> Option<&mut Mask> {
        self.masks.iter_mut().find(|m| m.id == id)
    }
    pub fn is_caption(&self) -> bool {
        self.text().is_some_and(|t| t.caption)
    }
}

impl Track {
    pub fn at(&self, t: Time) -> Option<&Clip> {
        let i = self.clips.partition_point(|c| c.start <= t);
        self.clips[..i].last().filter(|c| c.covers(t))
    }
    pub fn end(&self) -> Time {
        self.clips.last().map_or(Time::ZERO, Clip::end)
    }
}

impl Sequence {
    pub fn tracks(&self, kind: TrackKind) -> &Vec<Track> {
        if kind == TrackKind::Video { &self.video } else { &self.audio }
    }
    pub fn tracks_mut(&mut self, kind: TrackKind) -> &mut Vec<Track> {
        if kind == TrackKind::Video { &mut self.video } else { &mut self.audio }
    }
    pub fn track(&self, r: TrackRef) -> Option<&Track> {
        self.tracks(r.kind).get(r.index)
    }
    pub fn track_mut(&mut self, r: TrackRef) -> Option<&mut Track> {
        self.tracks_mut(r.kind).get_mut(r.index)
    }
    /// All tracks with their place, V1 first, then A1.
    pub fn all_tracks(&self) -> impl Iterator<Item = (TrackRef, &Track)> {
        let v = self.video.iter().enumerate().map(|(i, t)| (TrackRef::video(i), t));
        v.chain(self.audio.iter().enumerate().map(|(i, t)| (TrackRef::audio(i), t)))
    }
    pub fn all_tracks_mut(&mut self) -> impl Iterator<Item = (TrackRef, &mut Track)> {
        let v = self.video.iter_mut().enumerate().map(|(i, t)| (TrackRef::video(i), t));
        v.chain(self.audio.iter_mut().enumerate().map(|(i, t)| (TrackRef::audio(i), t)))
    }
    pub fn clips(&self) -> impl Iterator<Item = (TrackRef, &Clip)> {
        self.all_tracks().flat_map(|(r, t)| t.clips.iter().map(move |c| (r, c)))
    }
    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips().find(|(_, c)| c.id == id).map(|(_, c)| c)
    }
    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        self.all_tracks_mut().find_map(|(_, t)| t.clips.iter_mut().find(|c| c.id == id))
    }
    /// Track and position in it.
    pub fn find(&self, id: ClipId) -> Option<(TrackRef, usize)> {
        self.all_tracks().find_map(|(r, t)| Some((r, t.clips.iter().position(|c| c.id == id)?)))
    }
    pub fn end(&self) -> Time {
        self.all_tracks().map(|(_, t)| t.end()).max().unwrap_or_default()
    }
    /// What is exported and looped: the marked part, else everything.
    pub fn range(&self) -> (Time, Time) {
        let end = self.end();
        let from = self.mark_in.unwrap_or_default().min(end);
        (from, self.mark_out.unwrap_or(end).clamp(from, end.max(from)))
    }
    /// Whether a track is seen / heard: switched on, and if any of its kind is solo, solo too.
    pub fn audible(&self, r: TrackRef) -> bool {
        let solo = self.tracks(r.kind).iter().any(|t| t.solo);
        self.track(r).is_some_and(|t| t.on && (!solo || t.solo))
    }
}

impl Project {
    /// An empty project with one sequence of `video` + `audio` empty tracks.
    pub fn new(width: u32, height: u32, fps: Fps, video: usize, audio: usize) -> Project {
        let mut p = Project {
            format: FORMAT,
            last_id: 0,
            media: vec![],
            bins: vec![],
            sequences: vec![],
            active: SeqId(0),
            export: None,
        };
        p.active = p.add_sequence("Sequence 1", width, height, fps, video, audio);
        p
    }
    pub fn add_sequence(
        &mut self,
        name: &str,
        width: u32,
        height: u32,
        fps: Fps,
        video: usize,
        audio: usize,
    ) -> SeqId {
        let id = SeqId(self.new_id());
        let mut tracks =
            |n| (0..n).map(|_| Track { id: TrackId(self.new_id()), ..Track::default() }).collect();
        let (video, audio) = (tracks(video), tracks(audio));
        self.sequences.push(Sequence {
            id,
            name: name.into(),
            width,
            height,
            fps,
            fps_open: true,
            video,
            audio,
            markers: vec![],
            mark_in: None,
            mark_out: None,
            crop: None,
            out_size: None,
            background: Color::BLACK,
        });
        id
    }
    /// A number no other clip, track, media ... of the project has.
    pub fn new_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }
    /// The sequence being edited.
    pub fn seq(&self) -> &Sequence {
        self.sequence(self.active).unwrap_or(&self.sequences[0])
    }
    pub fn seq_mut(&mut self) -> &mut Sequence {
        let i = self.sequences.iter().position(|s| s.id == self.active).unwrap_or(0);
        &mut self.sequences[i]
    }
    pub fn sequence(&self, id: SeqId) -> Option<&Sequence> {
        self.sequences.iter().find(|s| s.id == id)
    }
    pub fn media(&self, id: MediaId) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn media_mut(&mut self, id: MediaId) -> Option<&mut Media> {
        self.media.iter_mut().find(|m| m.id == id)
    }
    pub fn media_of(&self, clip: &Clip) -> Option<&Media> {
        self.media(clip.media()?)
    }
    /// What a clip is called on the timeline.
    pub fn clip_name(&self, clip: &Clip) -> String {
        if let Some(n) = &clip.name {
            return n.clone();
        }
        match &clip.source {
            Source::Media { id, .. } => self.media(*id).map_or("Missing".into(), |m| m.name.clone()),
            Source::Text(t) if t.text.trim().is_empty() => "Text".into(),
            Source::Text(t) => t.text.split_whitespace().collect::<Vec<_>>().join(" "),
            Source::Solid { .. } => "Colour".into(),
            Source::Hide { .. } => "Blur box".into(),
            Source::Adjustment => "Adjustment layer".into(),
            Source::Sequence { id } => self.sequence(*id).map_or("Missing".into(), |s| s.name.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_time_and_back() {
        let s = Time::from_secs;
        let mut c = Clip::new(ClipId(1), Source::Adjustment, s(10.0), s(4.0));
        (c.offset, c.speed) = (s(2.0), 2.0);
        assert_eq!((c.source_time(s(10.0)), c.source_time(s(13.0))), (s(2.0), s(8.0)));
        assert_eq!(c.timeline_time(s(8.0)), s(13.0));
        c.reversed = true;
        assert_eq!((c.source_time(s(10.0)), c.source_time(s(14.0))), (s(10.0), s(2.0)));
        assert_eq!(c.timeline_time(s(4.0)), s(13.0));
    }

    #[test]
    fn a_ramp_keeps_everything_in_place() {
        let s = Time::from_secs;
        let mut c = Clip::new(ClipId(1), Source::Adjustment, s(10.0), s(4.0));
        c.offset = s(2.0);
        c.ramp =
            vec![SpeedPoint::new(s(3.0), 1.0), SpeedPoint::new(s(5.0), 0.5), SpeedPoint::new(s(6.0), 3.0)];
        for reversed in [false, true] {
            c.reversed = reversed;
            let (a, b) = (c.source_time(c.start), c.source_time(c.end()));
            assert_eq!((a.min(b), a.max(b)), (s(2.0), c.source_end()));
            for i in 0..=40 {
                let t = c.start + s(i as f64 / 10.0);
                assert!((c.timeline_time(c.source_time(t)) - t).abs() <= Time(4), "{i} {reversed}");
            }
        }
        c.reversed = false;
        assert!((c.speed_at(c.timeline_time(s(5.0))) - 0.5).abs() < 1e-6);
        assert_eq!(c.source_time(s(11.0)), s(3.0));
        assert!((c.mean_speed() - (c.source_end() - s(2.0)).secs() / 4.0).abs() < 1e-9);
    }

    #[test]
    fn projects_survive_saving() {
        let mut p = Project::new(1920, 1080, Fps::new(60, 1), 2, 2);
        let id = ClipId(p.new_id());
        let text = Text { text: "Hi".into(), ..Text::default() };
        let mut c = Clip::new(id, Source::Text(Box::new(text)), Time::ZERO, Time::SECOND);
        c.props.set(Prop::Zoom, Time::ZERO, 120.0);
        c.effects.push(Effect::new(crate::EffectKind::Glow));
        c.trans_in = Some(Transition { kind: TransitionKind::Iris, dur: Time::SECOND, ease: Ease::InOut });
        p.seq_mut().video[0].clips.push(c);
        let json = serde_json::to_string_pretty(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), p);
        assert_eq!(p.clip_name(p.seq().clip(id).unwrap()), "Hi");
        assert_eq!(p.seq().find(id), Some((TrackRef::video(0), 0)));
        assert_eq!(p.seq().end(), Time::SECOND);
        for (i, t) in TransitionKind::ALL.iter().enumerate() {
            assert_eq!(t.0 as usize, i);
        }
    }

    #[test]
    fn colours() {
        assert_eq!(Color::hex("#ff8000"), Some(Color::rgb(255, 128, 0)));
        assert_eq!(String::from(Color { a: 128, ..Color::WHITE }), "#ffffff80");
        assert_eq!(Color::hex("é12345"), None);
    }
}
