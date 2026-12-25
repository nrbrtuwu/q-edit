//! What an export makes: format, size, quality, and the presets people choose from.
use qedit_core::{ClipId, Fps, Rect, Sequence, TICKS, Time};
use qedit_media::{AudioCodec, Container, Effort, Encoder, Rate, VideoCodec, VideoSettings, encoders};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Kinds of files that can be made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Mp4,
    Mov,
    Mkv,
    Webm,
    Gif,
    Webp,
    /// A folder with a PNG for every frame.
    Png,
    Mp3,
    M4a,
    Wav,
    Flac,
}

impl Format {
    pub const ALL: &[(Format, &'static str)] = &[
        (Format::Mp4, "MP4"),
        (Format::Mov, "MOV (QuickTime)"),
        (Format::Mkv, "MKV (Matroska)"),
        (Format::Webm, "WebM"),
        (Format::Gif, "GIF"),
        (Format::Webp, "Animated WebP"),
        (Format::Png, "PNG pictures"),
        (Format::Mp3, "MP3 (sound only)"),
        (Format::M4a, "M4A (sound only)"),
        (Format::Wav, "WAV (sound only)"),
        (Format::Flac, "FLAC (sound only)"),
    ];
    pub fn name(self) -> &'static str {
        Format::ALL[self as usize].1
    }
    /// None for those FFmpeg writes in a way of their own.
    pub fn container(self) -> Option<Container> {
        Some(match self {
            Format::Mp4 => Container::Mp4,
            Format::Mov => Container::Mov,
            Format::Mkv => Container::Mkv,
            Format::Webm => Container::Webm,
            Format::Gif => Container::Gif,
            Format::Mp3 => Container::Mp3,
            Format::M4a => Container::M4a,
            Format::Wav => Container::Wav,
            Format::Flac => Container::Flac,
            Format::Webp | Format::Png => return None,
        })
    }
    /// The ending of its files; the PNG pictures lie in a folder without one.
    pub fn ext(self) -> &'static str {
        match self {
            Format::Webp => "webp",
            Format::Png => "",
            f => f.container().map_or("", Container::ext),
        }
    }
    pub fn from_ext(ext: &str) -> Option<Format> {
        let all = Format::ALL.iter().map(|f| f.0);
        all.filter(|f| !f.ext().is_empty()).find(|f| f.ext().eq_ignore_ascii_case(ext))
    }
    /// What the pictures can be, the usual first; empty when there is nothing to choose.
    pub fn video(self) -> &'static [VideoCodec] {
        self.container().map_or(&[], Container::video)
    }
    /// What the sound can be, the usual first; empty without sound.
    pub fn audio(self) -> &'static [AudioCodec] {
        self.container().map_or(&[], Container::audio)
    }
    pub fn sound_only(self) -> bool {
        self.container().is_some_and(Container::sound_only)
    }
}

/// What decides about quality and size of the file.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// 0 to 100, see [`Rate::Quality`].
    Quality(u32),
    /// Kilobits a second for the pictures.
    Kbps(u32),
    /// The file must not be larger than this many megabytes (millions of bytes).
    Megabytes(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    /// That of the frame, its crop, or what the project settings say. Smaller if the file could not
    /// look good in the megabytes it may have.
    #[default]
    Same,
    /// Pixels of the shorter side: 1080 for "1080p", whatever the shape.
    Short(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameRate {
    #[default]
    Same,
    /// The timeline's, or an even part of it, so that nothing stutters.
    AtMost(u32),
    Exactly(Fps),
}

/// What becomes of the captions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Captions {
    #[default]
    Burnt,
    /// An .srt file beside the video, and the pictures without them.
    File,
    Both,
    None,
}

impl Captions {
    pub const ALL: &[(Captions, &'static str)] = &[
        (Captions::Burnt, "In the picture"),
        (Captions::File, "As an .srt file"),
        (Captions::Both, "Both"),
        (Captions::None, "Leave them out"),
    ];
    pub fn in_picture(self) -> bool {
        matches!(self, Captions::Burnt | Captions::Both)
    }
    pub fn as_file(self) -> bool {
        matches!(self, Captions::File | Captions::Both)
    }
}

/// Which part of the timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    All,
    /// Between the marks; everything if there are none.
    #[default]
    Marked,
    /// From the start of the first selected clip to the end of the last.
    Clips,
}

impl Range {
    pub fn of(self, seq: &Sequence, selected: &[ClipId]) -> (Time, Time) {
        let all = (Time::ZERO, seq.end());
        match self {
            Range::All => all,
            Range::Marked => seq.range(),
            Range::Clips => {
                let clips = || selected.iter().filter_map(|id| seq.clip(*id));
                let from = clips().map(|c| c.start).min();
                from.zip(clips().map(|c| c.end()).max()).unwrap_or(all)
            }
        }
    }
}

/// Everything that can be chosen for a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub format: Format,
    pub codec: VideoCodec,
    /// FFmpeg's name of the encoder; empty = the best one here for this.
    pub encoder: String,
    pub effort: Effort,
    pub goal: Goal,
    /// Index into [`VideoCodec::profiles`].
    pub profile: usize,
    /// Seconds between key pictures.
    pub key_secs: f64,
    /// Shape of the picture, like (9, 16): what is wider or higher is cut off.
    pub shape: Option<(u32, u32)>,
    pub size: Size,
    pub fps: FrameRate,
    pub sound: bool,
    /// None = the usual one of the format.
    pub sound_codec: Option<AudioCodec>,
    pub sound_kbps: u32,
    /// Makes everything as loud as this (LUFS).
    pub loudness: Option<f64>,
    pub captions: Captions,
    /// Markers become chapters.
    pub chapters: bool,
    pub title: String,
    /// Timecode of the first picture, like "01:00:00:00"; empty = none.
    pub timecode: String,
    /// Where the timeline is empty, the picture is transparent (only some formats can do that).
    pub transparent: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            format: Format::Mp4,
            codec: VideoCodec::H264,
            encoder: String::new(),
            effort: Effort::Balanced,
            goal: Goal::Quality(70),
            profile: 2,
            key_secs: 4.0,
            shape: None,
            size: Size::Same,
            fps: FrameRate::Same,
            sound: true,
            sound_codec: None,
            sound_kbps: 192,
            loudness: None,
            captions: Captions::Burnt,
            chapters: true,
            title: String::new(),
            timecode: String::new(),
            transparent: false,
        }
    }
}

/// The part of the sequence that is exported, and the pixels it gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub view: Rect,
    pub width: u32,
    pub height: u32,
}

/// Bits a pixel below which H.264 looks bad.
const LEAST_BITS: f64 = 0.04;
/// A little room, as no encoder meets a size exactly.
const ROOM: f64 = 0.96;

impl Settings {
    /// Settings for a file of this kind.
    pub fn for_format(format: Format) -> Settings {
        let mut s = Settings { format, ..Settings::default() };
        s.fix();
        if matches!(format, Format::Gif | Format::Webp) {
            (s.size, s.fps) = (Size::Short(480), FrameRate::AtMost(25));
        }
        s
    }

    /// Puts codecs the format can't hold right.
    pub fn fix(&mut self) {
        if !self.format.video().contains(&self.codec) {
            self.codec = self.format.video().first().copied().unwrap_or(self.codec);
        }
        if self.sound_codec.is_some_and(|c| !self.format.audio().contains(&c)) {
            self.sound_codec = None;
        }
        if !self.encoder.is_empty() && Encoder::by_id(&self.encoder).is_none_or(|e| e.codec != self.codec) {
            self.encoder.clear();
        }
    }

    /// Takes another codec of the format if this computer can't write the chosen one: FFmpeg for ARM has no VP9.
    /// `here` are its encoders; the answer is the codec that had to go.
    pub fn use_what_is_here(&mut self, here: &[Encoder]) -> Option<VideoCodec> {
        let can = |c: &VideoCodec| here.iter().any(|e| e.codec == *c);
        if can(&self.codec) {
            return None;
        }
        let other = self.format.video().iter().copied().find(can)?;
        self.encoder.clear();
        Some(std::mem::replace(&mut self.codec, other))
    }

    /// The sound's codec; None = no sound.
    pub fn audio(&self) -> Option<AudioCodec> {
        let usual = self.format.audio().first().copied();
        let can = self.sound_codec.filter(|c| self.format.audio().contains(c));
        can.or(usual).filter(|_| self.sound || self.format.sound_only())
    }

    /// Whether what the settings say can be transparent at all.
    pub fn can_be_transparent(&self) -> bool {
        match self.format {
            Format::Webp | Format::Png => true,
            f => f.video().contains(&self.codec) && self.codec == VideoCodec::ProRes && self.profile == 4,
        }
    }

    pub fn fps(&self, seq: &Sequence) -> Fps {
        let own = seq.fps;
        let fps = match self.fps {
            FrameRate::Same => own,
            FrameRate::Exactly(f) => f,
            FrameRate::AtMost(most) => {
                let n = (own.as_f64() / most.max(1) as f64 - 0.01).ceil().max(1.0) as u32;
                Fps::new(own.num, own.den * n)
            }
        };
        // GIF counts in hundredths of a second, and players show less than 2 of them as 10
        if self.format == Format::Gif && fps.as_f64() > 50.0 { Fps::new(50, 1) } else { fps }
    }

    /// How many pictures a stretch of the timeline becomes.
    pub fn frames(&self, seq: &Sequence, dur: Time) -> i64 {
        ((dur.0 as f64 / TICKS as f64 * self.fps(seq).as_f64() - 0.001).ceil() as i64).max(1)
    }

    pub fn frame(&self, seq: &Sequence, dur: Time) -> Frame {
        let whole = Rect { x: 0.0, y: 0.0, w: seq.width as f64, h: seq.height as f64 };
        let mut view = seq.crop.map_or(whole, |c| {
            let (x, y) = (c.x.clamp(0.0, whole.w - 2.0), c.y.clamp(0.0, whole.h - 2.0));
            Rect { x, y, w: c.w.clamp(2.0, whole.w - x), h: c.h.clamp(2.0, whole.h - y) }
        });
        if let Some((a, b)) = self.shape {
            view = inside(view, a.max(1) as f64 / b.max(1) as f64);
        }
        let own = seq.out_size.filter(|_| self.shape.is_none()).map(|(w, h)| (w as f64, h as f64));
        let (w, h) = own.unwrap_or((view.w, view.h));
        let short = match self.size {
            Size::Short(s) => s as f64,
            Size::Same => self.short_for_megabytes(seq, dur, w, h).unwrap_or(w.min(h)),
        };
        let k = short / w.min(h);
        let even = |v: f64| ((v * k / 2.0).round() as u32 * 2).clamp(2, 16384);
        Frame { view, width: even(w), height: even(h) }
    }

    /// The largest usual size that still looks good with the data rate there is.
    fn short_for_megabytes(&self, seq: &Sequence, dur: Time, w: f64, h: f64) -> Option<f64> {
        let kbps = self.target_kbps(dur).filter(|_| !self.format.video().is_empty())?;
        let least = LEAST_BITS * if self.codec == VideoCodec::H264 { 1.0 } else { 0.6 };
        let good = |short: f64| {
            let k = short / w.min(h);
            kbps as f64 * 1000.0 / (w * h * k * k * self.fps(seq).as_f64()) >= least
        };
        let own = w.min(h);
        let mut sizes = [own, 1440.0, 1080.0, 720.0, 540.0, 480.0, 360.0].into_iter().filter(|s| *s <= own);
        Some(sizes.find(|s| good(*s)).unwrap_or(own.min(240.0)))
    }

    /// Data rate of the pictures if the file has to have a certain size.
    pub(super) fn target_kbps(&self, dur: Time) -> Option<u32> {
        let Goal::Megabytes(mb) = self.goal else { return None };
        let all = mb.max(0.05) * 8000.0 * ROOM / dur.secs().max(0.1);
        Some((all - self.real_sound_kbps(dur)).max(40.0) as u32)
    }

    /// Data rate of the sound: less than chosen if it would eat up a file that has to be small.
    pub(super) fn sound_kbps(&self, dur: Time) -> u32 {
        match self.goal {
            Goal::Megabytes(mb) => {
                let all = mb.max(0.05) * 8000.0 / dur.secs().max(0.1);
                self.sound_kbps.min((all / 6.0) as u32).max(48)
            }
            _ => self.sound_kbps,
        }
    }

    fn real_sound_kbps(&self, dur: Time) -> f64 {
        match self.audio() {
            None => 0.0,
            Some(AudioCodec::Pcm16) => 1536.0,
            Some(AudioCodec::Pcm24) => 2304.0,
            Some(AudioCodec::Flac) => 950.0,
            Some(_) => self.sound_kbps(dur) as f64,
        }
    }

    /// For the encoder.
    pub(super) fn video(&self, dur: Time) -> VideoSettings {
        let rate = match self.goal {
            Goal::Quality(q) => Rate::Quality(q),
            Goal::Kbps(k) => Rate::Kbps(k),
            Goal::Megabytes(_) => Rate::Kbps(self.target_kbps(dur).unwrap_or(1000)),
        };
        VideoSettings { effort: self.effort, rate, profile: self.profile, key_secs: self.key_secs }
    }

    /// The encoders that can do this here, the one to use first. `prefer`: what the user likes in
    /// general, FFmpeg's name. Asks FFmpeg the first time, which takes a second or two.
    pub fn encoders(&self, width: u32, height: u32, prefer: &str) -> Vec<Encoder> {
        let mut all: Vec<Encoder> = encoders().to_vec();
        all.retain(|e| e.codec == self.codec && e.fits(width, height));
        // Graphics cards are quick, but the processor makes better pictures of the same few bytes.
        let careful = self.effort == Effort::Best || matches!(self.goal, Goal::Megabytes(_));
        all.sort_by_key(|e| {
            let wanted = if self.encoder.is_empty() { prefer } else { &self.encoder };
            (e.id != wanted, careful && e.on_gpu())
        });
        all
    }

    /// About how many bytes the file will have. A guess for a quality, as that depends on the pictures.
    pub fn estimate(&self, seq: &Sequence, dur: Time, encoder: Option<Encoder>) -> u64 {
        let (secs, f, fps) = (dur.secs(), self.frame(seq, dur), self.fps(seq).as_f64());
        let pixels = f.width as f64 * f.height as f64;
        let hd30 = pixels * fps / (1920.0 * 1080.0 * 30.0);
        let kbps = match (self.format, self.codec) {
            (f, _) if f.sound_only() => 0.0,
            (Format::Gif, _) => pixels * fps * 3.2 / 1000.0,
            (Format::Webp, _) => pixels * fps * 0.35 / 1000.0,
            (Format::Png, _) => pixels * fps * 11.0 / 1000.0,
            (_, VideoCodec::ProRes) => [45e3, 102e3, 147e3, 220e3, 330e3][self.profile.min(4)] * hd30,
            (_, VideoCodec::DnxHr) => [45e3, 145e3, 220e3, 220e3][self.profile.min(3)] * hd30,
            (_, VideoCodec::Ffv1) => 280e3 * hd30,
            _ => match self.goal {
                Goal::Megabytes(mb) => return (mb * 1e6 * ROOM) as u64,
                Goal::Kbps(k) => k as f64,
                Goal::Quality(q) => {
                    // about 8 Mbit/s for 1080p30 at CRF 21, half of it for every 6 more
                    let crf = 34.0 - 0.2 * q.min(100) as f64;
                    let codec = match self.codec {
                        VideoCodec::H264 => 1.0,
                        VideoCodec::Av1 => 0.5,
                        _ => 0.6,
                    };
                    let gpu = if encoder.is_some_and(Encoder::on_gpu) { 1.3 } else { 1.0 };
                    let size = (pixels / (1920.0 * 1080.0)).powf(0.85) * (fps / 30.0).powf(0.6);
                    8000.0 * 2f64.powf((21.0 - crf) / 6.0) * codec * gpu * size
                }
            },
        };
        ((kbps + self.real_sound_kbps(dur)) * 125.0 * secs) as u64
    }
}

/// The largest part of `r` with this shape, in its middle.
fn inside(r: Rect, shape: f64) -> Rect {
    let (w, h) = if r.w / r.h > shape { (r.h * shape, r.h) } else { (r.w, r.w / shape) };
    Rect { x: r.x + (r.w - w) / 2.0, y: r.y + (r.h - h) / 2.0, w, h }
}

/// Settings with a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// Never changes; own presets have their name here.
    pub id: String,
    pub name: String,
    /// Heading it is listed under.
    pub group: String,
    /// What it is good for, one sentence.
    pub about: String,
    pub settings: Settings,
}

/// The built-in presets, sorted by purpose.
pub fn presets() -> &'static [Preset] {
    static ALL: OnceLock<Vec<Preset>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = vec![];
        let mut add = |group: &str, id: &str, name: &str, about: &str, settings: Settings| {
            all.push(Preset {
                id: id.into(),
                name: name.into(),
                group: group.into(),
                about: about.into(),
                settings,
            });
        };
        let s = Settings::default;
        let web =
            |short, q| Settings { size: Size::Short(short), goal: Goal::Quality(q), sound_kbps: 256, ..s() };
        let general = "Video";
        add(general, "standard", "Standard", "Good quality at a normal size. Plays everywhere.", s());
        let high = Settings { goal: Goal::Quality(88), effort: Effort::Best, sound_kbps: 320, ..s() };
        add(general, "high", "High quality", "To keep. Takes longer and makes a bigger file.", high);
        let small = Settings { codec: VideoCodec::Hevc, goal: Goal::Quality(50), sound_kbps: 128, ..s() };
        add(general, "small", "Small file", "About half the size. For newer phones and computers.", small);
        let net = "For the web";
        add(net, "youtube-1080p", "YouTube 1080p", "Full HD, as YouTube recommends it.", web(1080, 82));
        add(net, "youtube-4k", "YouTube 4K", "YouTube keeps more detail of large videos.", web(2160, 82));
        let vertical = Settings { shape: Some((9, 16)), ..web(1080, 80) };
        add(
            net,
            "vertical",
            "Shorts, TikTok, Reels",
            "Upright, 1080 x 1920. Wide videos are cropped.",
            vertical,
        );
        let post = Settings { shape: Some((4, 5)), fps: FrameRate::AtMost(30), ..web(1080, 78) };
        add(net, "instagram", "Instagram post", "4:5, 1080 x 1350, up to 30 frames a second.", post);
        let x = Settings { fps: FrameRate::AtMost(60), ..web(1080, 76) };
        add(net, "x", "X", "Full HD, up to 60 frames a second.", x);
        let discord = Settings {
            goal: Goal::Megabytes(10.0),
            fps: FrameRate::AtMost(30),
            effort: Effort::Best,
            sound_kbps: 96,
            ..s()
        };
        add(net, "discord", "Discord, under 10 MB", "As good as fits into 10 MB.", discord);
        let edit = "For editing";
        let master = Settings {
            format: Format::Mov,
            codec: VideoCodec::ProRes,
            profile: 3,
            sound_codec: Some(AudioCodec::Pcm24),
            ..s()
        };
        add(
            edit,
            "prores",
            "Master (ProRes 422 HQ)",
            "For archives and other editing programs. Very big.",
            master.clone(),
        );
        let alpha = Settings { profile: 4, transparent: true, ..master.clone() };
        add(
            edit,
            "prores-4444",
            "ProRes 4444, transparent",
            "Titles and overlays to lay over other videos.",
            alpha,
        );
        let dnx = Settings { codec: VideoCodec::DnxHr, profile: 2, ..master };
        add(edit, "dnxhr", "DNxHR HQ", "For Avid and other editing programs. Very big.", dnx);
        let other = "Loops and pictures";
        add(
            other,
            "gif",
            "GIF",
            "A short loop without sound that plays anywhere.",
            Settings::for_format(Format::Gif),
        );
        let webp = Settings::for_format(Format::Webp);
        add(other, "webp", "Animated WebP", "Like a GIF, but smaller and with all colours.", webp);
        let png = Settings::for_format(Format::Png);
        add(other, "png", "PNG pictures", "A folder with every frame as a picture.", png);
        let sound = "Sound only";
        add(
            sound,
            "mp3",
            "MP3",
            "What you hear, small. Plays everywhere.",
            Settings::for_format(Format::Mp3),
        );
        let wav = Settings { sound_codec: Some(AudioCodec::Pcm24), ..Settings::for_format(Format::Wav) };
        add(sound, "wav", "WAV", "What you hear, uncompressed.", wav);
        all
    })
}

/// "01:00:00:00", with ";" or "." before the frames for drop frame.
pub fn is_timecode(text: &str) -> bool {
    let parts: Vec<&str> = text.split([':', ';', '.']).collect();
    parts.len() == 4 && parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The markers in a range as (time from its start, name): what becomes chapters. The first one is
/// always at 0, as players and YouTube want it. Empty without markers.
pub fn chapters(seq: &Sequence, from: Time, to: Time) -> Vec<(Time, String)> {
    let mut all: Vec<(Time, String)> = seq
        .markers
        .iter()
        .filter(|m| m.t >= from && m.t < to)
        .map(|m| (m.t - from, m.name.clone()))
        .collect();
    all.sort_by_key(|c| c.0);
    all.dedup_by_key(|c| c.0);
    if all.first().is_some_and(|c| c.0 > Time::ZERO) {
        all.insert(0, (Time::ZERO, "Start".into()));
    }
    for (i, c) in all.iter_mut().enumerate() {
        if c.1.trim().is_empty() {
            c.1 = format!("Chapter {}", i + 1);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::Project;

    fn seq(w: u32, h: u32, fps: u32) -> Sequence {
        Project::new(w, h, Fps::new(fps, 1), 1, 1).seq().clone()
    }
    fn size(s: &Settings, q: &Sequence, secs: f64) -> (u32, u32) {
        let f = s.frame(q, Time::from_secs(secs));
        (f.width, f.height)
    }

    #[test]
    fn sizes_and_shapes() {
        let wide = seq(1920, 1080, 60);
        assert_eq!(size(&Settings::default(), &wide, 10.0), (1920, 1080));
        let by = |id: &str| presets().iter().find(|p| p.id == id).unwrap().settings.clone();
        assert_eq!(size(&by("youtube-4k"), &wide, 10.0), (3840, 2160));
        assert_eq!(size(&by("vertical"), &wide, 10.0), (1080, 1920));
        assert_eq!(size(&by("instagram"), &wide, 10.0), (1080, 1350));
        let f = by("vertical").frame(&wide, Time::SECOND);
        assert_eq!((f.view.x, f.view.w, f.view.h), (656.25, 607.5, 1080.0));
        // a crop wins, and the shape is cut from it
        let mut cropped = wide.clone();
        cropped.crop = Some(Rect { x: 100.0, y: 0.0, w: 1080.0, h: 1080.0 });
        assert_eq!(size(&Settings::default(), &cropped, 10.0), (1080, 1080));
        cropped.out_size = Some((540, 540));
        assert_eq!(size(&Settings::default(), &cropped, 10.0), (540, 540));
        assert_eq!(size(&by("youtube-1080p"), &seq(1080, 1920, 30), 1.0), (1080, 1920));
        // little room makes the picture smaller, and only then
        assert_eq!(size(&by("discord"), &wide, 10.0), (1920, 1080));
        assert_eq!(size(&by("discord"), &wide, 60.0), (1280, 720));
        assert_eq!(size(&by("discord"), &wide, 3600.0), (426, 240));
    }

    #[test]
    fn frame_rates_and_counts() {
        let at = |fps, most| {
            Settings { fps: FrameRate::AtMost(most), ..Default::default() }.fps(&seq(16, 16, fps))
        };
        assert_eq!(at(60, 30).as_f64(), 30.0);
        assert_eq!(at(25, 30).as_f64(), 25.0);
        assert_eq!(at(50, 30).as_f64(), 25.0);
        assert_eq!(at(60, 25).as_f64(), 20.0);
        let mut q = seq(16, 16, 30);
        q.fps = Fps::new(30000, 1001);
        let s = Settings::default();
        assert_eq!(s.frames(&q, q.fps.time(100_000)), 100_000);
        assert_eq!(s.frames(&q, Time(q.fps.time(10).0 + 5000)), 10);
        let double = Settings { fps: FrameRate::Exactly(Fps::new(60, 1)), ..s };
        assert_eq!(double.frames(&seq(16, 16, 30), Time::SECOND), 60);
    }

    #[test]
    fn a_codec_that_is_missing_is_replaced() {
        let list = |ids: &[&str]| ids.iter().filter_map(|id| Encoder::by_id(id)).collect::<Vec<_>>();
        let (arm, full) = (list(&["libx264", "libsvtav1"]), list(&["libx264", "libsvtav1", "libvpx-vp9"]));
        let webm = Settings { encoder: "libvpx-vp9".into(), ..Settings::for_format(Format::Webm) };
        assert_eq!(webm.codec, VideoCodec::Vp9);
        let mut s = webm.clone();
        assert_eq!((s.use_what_is_here(&full), &s), (None, &webm));
        assert_eq!(s.use_what_is_here(&arm), Some(VideoCodec::Vp9));
        assert_eq!((s.codec, s.encoder.as_str()), (VideoCodec::Av1, ""));
        // nothing else fits, or there is no video codec to choose
        for format in [Format::Webm, Format::Gif, Format::Mp3] {
            let mut s = Settings::for_format(format);
            assert_eq!(s.use_what_is_here(&list(&["libx265"])), None);
            assert_eq!(s, Settings::for_format(format));
        }
    }

    #[test]
    fn presets_can_be_saved_and_are_valid() {
        for p in presets() {
            let mut fixed = p.settings.clone();
            fixed.fix();
            assert_eq!(fixed, p.settings, "{}", p.id);
            let json = serde_json::to_string(p).unwrap();
            assert_eq!(serde_json::from_str::<Preset>(&json).unwrap(), *p);
        }
        // what an older version wrote stays readable
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), Settings::default());
        assert!(is_timecode("01:00:00:00") && is_timecode("10:00:00;00") && !is_timecode("1:00"));
    }

    #[test]
    fn a_file_stays_below_its_size() {
        let s = Settings { goal: Goal::Megabytes(10.0), sound_kbps: 96, ..Default::default() };
        let t = Time::from_secs(60.0);
        let all = (s.target_kbps(t).unwrap() + s.sound_kbps(t)) as f64 * 60.0 / 8000.0;
        assert!((9.4..9.7).contains(&all), "{all}");
        // an hour: the sound gets less, too
        assert_eq!(s.sound_kbps(Time::from_secs(3600.0)), 48);
    }
}
