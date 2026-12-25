//! Which encoders work on this computer, and how to tell them what is wanted.
use crate::{Cancel, Program, ffmpeg};
use qedit_core::Fps;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
    Vp9,
    ProRes,
    DnxHr,
    Ffv1,
}

impl VideoCodec {
    pub fn name(self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "H.265 (HEVC)",
            VideoCodec::Av1 => "AV1",
            VideoCodec::Vp9 => "VP9",
            VideoCodec::ProRes => "Apple ProRes",
            VideoCodec::DnxHr => "Avid DNxHR",
            VideoCodec::Ffv1 => "FFV1 (lossless)",
        }
    }
    /// The variants a codec for editing comes in, smallest first; empty for the others, which have a
    /// quality or a data rate instead.
    pub fn profiles(self) -> &'static [&'static str] {
        match self {
            VideoCodec::ProRes => &["Proxy", "LT", "422", "422 HQ", "4444"],
            VideoCodec::DnxHr => &["LB", "SQ", "HQ", "HQX"],
            _ => &[],
        }
    }
    /// Made for editing on in other programs: big files of high quality.
    pub fn for_editing(self) -> bool {
        matches!(self, VideoCodec::ProRes | VideoCodec::DnxHr | VideoCodec::Ffv1)
    }
}

/// What does the work: it decides which arguments an encoder understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    X264,
    X265,
    SvtAv1,
    Vpx,
    Amf,
    Nvenc,
    Qsv,
    /// Whatever hardware Windows itself knows how to use, as on PCs with ARM processors.
    MediaFoundation,
    Editing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Encoder {
    /// FFmpeg's name for it, also for saving a choice.
    pub id: &'static str,
    pub codec: VideoCodec,
    pub family: Family,
}

const ALL: &[Encoder] = {
    use Family::*;
    use VideoCodec::*;
    const fn e(id: &'static str, codec: VideoCodec, family: Family) -> Encoder {
        Encoder { id, codec, family }
    }
    &[
        e("h264_nvenc", H264, Nvenc),
        e("hevc_nvenc", Hevc, Nvenc),
        e("av1_nvenc", Av1, Nvenc),
        e("h264_amf", H264, Amf),
        e("hevc_amf", Hevc, Amf),
        e("av1_amf", Av1, Amf),
        e("h264_qsv", H264, Qsv),
        e("hevc_qsv", Hevc, Qsv),
        e("av1_qsv", Av1, Qsv),
        e("h264_mf", H264, MediaFoundation),
        e("hevc_mf", Hevc, MediaFoundation),
        e("libx264", H264, X264),
        e("libx265", Hevc, X265),
        e("libsvtav1", Av1, SvtAv1),
        e("libvpx-vp9", Vp9, Vpx),
        e("prores_ks", ProRes, Editing),
        e("dnxhd", DnxHr, Editing),
        e("ffv1", Ffv1, Editing),
    ]
};

/// Quick, or small files for the same quality.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Fast,
    #[default]
    Balanced,
    Best,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rate {
    /// 0 (small) to 100 (looks like the original). The file gets as big as that needs.
    Quality(u32),
    /// Kilobits a second, for a file of a certain size.
    Kbps(u32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    pub effort: Effort,
    pub rate: Rate,
    /// Index into VideoCodec::profiles().
    pub profile: usize,
    /// Seconds between key pictures: less makes jumping in the video quicker and the file bigger.
    pub key_secs: f64,
}

impl Default for VideoSettings {
    fn default() -> VideoSettings {
        VideoSettings { effort: Effort::Balanced, rate: Rate::Quality(65), profile: 2, key_secs: 4.0 }
    }
}

impl Encoder {
    pub fn by_id(id: &str) -> Option<Encoder> {
        ALL.iter().copied().find(|e| e.id == id)
    }
    /// What it runs on, for people.
    pub fn runs_on(self) -> &'static str {
        match self.family {
            Family::Amf => "AMD graphics card",
            Family::Nvenc => "NVIDIA graphics card",
            Family::Qsv => "Intel graphics",
            Family::MediaFoundation => "Graphics hardware",
            _ => "Processor",
        }
    }
    pub fn on_gpu(self) -> bool {
        matches!(self.family, Family::Amf | Family::Nvenc | Family::Qsv | Family::MediaFoundation)
    }
    /// Graphics cards refuse very small pictures, and H.264 ones wider than 4096.
    pub fn fits(self, width: u32, height: u32) -> bool {
        let most = if self.codec == VideoCodec::H264 { 4096 } else { 8192 };
        !self.on_gpu() || ((384..=most).contains(&width) && (256..=most).contains(&height))
    }
    /// (best, worst) of the encoder's own scale, for quality 100 and 0.
    fn quality_range(self) -> (f64, f64) {
        match self.family {
            Family::X264 => (14.0, 34.0),
            Family::X265 => (16.0, 36.0),
            Family::SvtAv1 => (18.0, 52.0),
            Family::Vpx => (15.0, 50.0),
            // its scale for AV1 goes to 255; measured to give files as big as those of HEVC
            Family::Amf if self.codec == VideoCodec::Av1 => (25.0, 195.0),
            Family::Amf => (14.0, 38.0),
            Family::MediaFoundation => (95.0, 30.0),
            _ => (16.0, 40.0),
        }
    }
    /// What a quality means in the encoder's own terms: ("CRF", 21).
    pub fn quality_value(self, quality: u32) -> (&'static str, u32) {
        let (best, worst) = self.quality_range();
        let name = match self.family {
            Family::Amf => "QP",
            Family::Nvenc => "CQ",
            Family::Qsv => "ICQ",
            Family::MediaFoundation => "quality",
            _ => "CRF",
        };
        (name, (best + (worst - best) * (1.0 - quality.min(100) as f64 / 100.0)).round() as u32)
    }

    /// FFmpeg's arguments for the video in a file of this kind.
    pub fn args(self, s: &VideoSettings, container: Container, fps: Fps) -> Vec<String> {
        let mut a = Args(vec![]);
        let effort = |fast: &'static str, balanced: &'static str, best: &'static str| match s.effort {
            Effort::Fast => fast,
            Effort::Balanced => balanced,
            Effort::Best => best,
        };
        a.add(["-c:v", self.id]);
        match self.family {
            Family::X264 | Family::X265 => a.add(["-preset", effort("veryfast", "medium", "slow")]),
            Family::SvtAv1 => a.add(["-preset", effort("10", "8", "6")]),
            Family::Vpx => a.add(["-deadline", "good", "-cpu-used", effort("5", "3", "1"), "-row-mt", "1"]),
            Family::Amf => a.add(["-quality", effort("speed", "balanced", "quality")]),
            Family::Nvenc => a.add(["-preset", effort("p2", "p5", "p7")]),
            Family::Qsv => a.add(["-preset", effort("veryfast", "medium", "slower")]),
            Family::MediaFoundation => a.add(["-hw_encoding", "1"]),
            Family::Editing => {}
        }
        match (self.family, s.rate) {
            (Family::Editing, _) => {}
            (family, Rate::Quality(q)) => {
                let q = &self.quality_value(q).1.to_string();
                match family {
                    Family::X264 | Family::X265 | Family::SvtAv1 => a.add(["-crf", q]),
                    Family::Vpx => a.add(["-crf", q, "-b:v", "0"]),
                    Family::Amf => a.add(["-rc", "cqp", "-qp_i", q, "-qp_p", q]),
                    Family::Nvenc => a.add(["-rc", "vbr", "-cq", q, "-b:v", "0"]),
                    Family::Qsv => a.add(["-global_quality", q]),
                    _ => a.add(["-rate_control", "quality", "-quality", q]),
                }
            }
            (family, Rate::Kbps(k)) => {
                let k = k.max(100);
                a.add(["-b:v", &format!("{k}k")]);
                if family != Family::SvtAv1 {
                    a.add([
                        "-maxrate",
                        &format!("{}k", k as u64 * 3 / 2),
                        "-bufsize",
                        &format!("{}k", k as u64 * 2),
                    ]);
                }
                match family {
                    Family::Amf => a.add(["-rc", "vbr_peak"]),
                    Family::Nvenc => a.add(["-rc", "vbr"]),
                    _ => {}
                }
            }
        }
        let mut pix =
            if matches!(self.family, Family::Qsv | Family::MediaFoundation) { "nv12" } else { "yuv420p" };
        let profile = s.profile.min(self.codec.profiles().len().saturating_sub(1));
        match self.codec {
            VideoCodec::ProRes => {
                a.add(["-profile:v", &profile.to_string(), "-vendor", "apl0"]);
                pix = if profile == 4 { "yuv444p10le" } else { "yuv422p10le" };
            }
            VideoCodec::DnxHr => {
                a.add(["-profile:v", ["dnxhr_lb", "dnxhr_sq", "dnxhr_hq", "dnxhr_hqx"][profile]]);
                pix = if profile == 3 { "yuv422p10le" } else { "yuv422p" };
            }
            VideoCodec::Ffv1 => a.add("-level 3 -coder 1 -context 1 -g 1 -slices 16 -slicecrc 1".split(' ')),
            _ => a.add([
                "-g",
                &((s.key_secs.clamp(0.1, 60.0) * fps.as_f64()).round() as u32).max(1).to_string(),
            ]),
        }
        a.add(["-pix_fmt", pix]);
        a.add(BT709);
        if self.codec == VideoCodec::Hevc && matches!(container, Container::Mp4 | Container::Mov) {
            a.add(["-tag:v", "hvc1"]); // Apple's players want this name
        }
        if self.family == Family::X265 {
            a.add(["-x265-params", "log-level=error"]);
        }
        a.0
    }
}

struct Args(Vec<String>);
impl Args {
    fn add<'a>(&mut self, more: impl IntoIterator<Item = &'a str>) {
        self.0.extend(more.into_iter().map(String::from));
    }
}

const BT709: [&str; 8] =
    ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"];

/// Arguments for pictures that are written into FFmpeg's input (NV12, BT.709), before the output's.
pub fn picture_input(width: u32, height: u32, fps: Fps) -> Vec<String> {
    let mut a = Args(vec![]);
    a.add(["-f", "rawvideo", "-pix_fmt", "nv12", "-video_size", &format!("{width}x{height}")]);
    a.add(["-framerate", &format!("{}/{}", fps.num, fps.den)]);
    a.add(BT709);
    a.add(["-i", "pipe:0"]);
    a.0
}

/// The encoders that work here, best first (graphics card before processor). The first call tries them
/// all, which takes a second or two: make it in the background.
pub fn encoders() -> &'static [Encoder] {
    static FOUND: OnceLock<Vec<Encoder>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let there = names();
        let listed: Vec<Encoder> = ALL.iter().copied().filter(|e| there.contains(e.id)).collect();
        let mut ok = vec![false; listed.len()];
        // graphics cards allow few encoders at a time
        for (e, ok) in listed.chunks(4).zip(ok.chunks_mut(4)) {
            thread::scope(|s| {
                for (e, ok) in e.iter().zip(ok) {
                    s.spawn(move || *ok = !e.on_gpu() || works(*e));
                }
            });
        }
        let mut found: Vec<Encoder> =
            listed.into_iter().zip(ok).filter(|(_, ok)| *ok).map(|(e, _)| e).collect();
        // Windows' way to the same hardware is only worth it if there is no direct one
        if found.iter().any(|e| e.on_gpu() && e.family != Family::MediaFoundation) {
            found.retain(|e| e.family != Family::MediaFoundation);
        }
        log::info!("encoders: {}", found.iter().map(|e| e.id).collect::<Vec<_>>().join(" "));
        found
    })
}

/// Names of all the encoders FFmpeg was built with.
fn names() -> &'static HashSet<String> {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let list = |mut c: Command| {
            c.arg("-encoders");
            Program::start(c, &Cancel::new()).and_then(Program::output)
        };
        let out = ffmpeg(true).and_then(list).unwrap_or_default();
        String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|l| Some(l.split_whitespace().nth(1)?.to_string()))
            .collect()
    })
}

/// Encodes a few pictures; a driver that hangs counts as not working.
fn works(e: Encoder) -> bool {
    let Ok(mut c) = ffmpeg(true) else { return false };
    c.args(["-f", "lavfi", "-i", "color=black:s=640x360:r=30", "-frames:v", "3"]);
    c.args(e.args(&VideoSettings::default(), Container::Mkv, Fps::new(30, 1))).args(["-f", "null", "-"]);
    let (cancel, (tx, rx)) = (Cancel::new(), mpsc::channel());
    let run = Program::start(c, &cancel);
    thread::spawn(move || {
        let _ = tx.send(run.and_then(Program::output).is_ok());
    });
    rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| {
        cancel.cancel();
        false
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    Aac,
    Opus,
    Mp3,
    Flac,
    /// Uncompressed, 16 or 24 bit.
    Pcm16,
    Pcm24,
}

impl AudioCodec {
    pub fn name(self) -> &'static str {
        match self {
            AudioCodec::Aac => "AAC",
            AudioCodec::Opus => "Opus",
            AudioCodec::Mp3 => "MP3",
            AudioCodec::Flac => "FLAC (lossless)",
            AudioCodec::Pcm16 => "Uncompressed, 16 bit",
            AudioCodec::Pcm24 => "Uncompressed, 24 bit",
        }
    }
    pub fn lossless(self) -> bool {
        matches!(self, AudioCodec::Flac | AudioCodec::Pcm16 | AudioCodec::Pcm24)
    }
}

pub const AUDIO_KBPS: [u32; 6] = [96, 128, 160, 192, 256, 320];

/// FFmpeg's arguments for the sound; None = no sound.
pub fn audio_args(codec: Option<AudioCodec>, kbps: u32) -> Vec<String> {
    let mut a = Args(vec![]);
    let Some(codec) = codec else {
        a.add(["-an"]);
        return a.0;
    };
    let own_opus = codec == AudioCodec::Opus && !names().contains("libopus");
    a.add([
        "-c:a",
        match codec {
            AudioCodec::Aac => "aac",
            AudioCodec::Opus if own_opus => "opus",
            AudioCodec::Opus => "libopus",
            AudioCodec::Mp3 => "libmp3lame",
            AudioCodec::Flac => "flac",
            AudioCodec::Pcm16 => "pcm_s16le",
            AudioCodec::Pcm24 => "pcm_s24le",
        },
    ]);
    if own_opus {
        a.add(["-strict", "-2"]);
    }
    if !codec.lossless() {
        a.add(["-b:a", &format!("{kbps}k")]);
    }
    a.0
}

/// Kinds of files that can be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
    Webm,
    Gif,
    Mp3,
    M4a,
    Wav,
    Flac,
}

impl Container {
    pub const ALL: [Container; 9] = [
        Container::Mp4,
        Container::Mov,
        Container::Mkv,
        Container::Webm,
        Container::Gif,
        Container::Mp3,
        Container::M4a,
        Container::Wav,
        Container::Flac,
    ];
    /// The ending of its files.
    pub fn ext(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mov => "mov",
            Container::Mkv => "mkv",
            Container::Webm => "webm",
            Container::Gif => "gif",
            Container::Mp3 => "mp3",
            Container::M4a => "m4a",
            Container::Wav => "wav",
            Container::Flac => "flac",
        }
    }
    /// What the pictures can be, the usual first. Empty: only sound, or a GIF, which has its own way.
    pub fn video(self) -> &'static [VideoCodec] {
        use VideoCodec::*;
        match self {
            Container::Mp4 => &[H264, Hevc, Av1, Vp9],
            Container::Mov => &[ProRes, DnxHr, H264, Hevc],
            Container::Mkv => &[H264, Hevc, Av1, Vp9, Ffv1, ProRes, DnxHr],
            Container::Webm => &[Vp9, Av1],
            _ => &[],
        }
    }
    /// What the sound can be, the usual first; empty for a GIF.
    pub fn audio(self) -> &'static [AudioCodec] {
        use AudioCodec::*;
        match self {
            Container::Mp4 => &[Aac, Opus, Flac],
            Container::Mov => &[Aac, Pcm16, Pcm24],
            Container::Mkv => &[Aac, Opus, Flac, Pcm16, Pcm24],
            Container::Webm => &[Opus],
            Container::Gif => &[],
            Container::Mp3 => &[Mp3],
            Container::M4a => &[Aac],
            Container::Wav => &[Pcm16, Pcm24],
            Container::Flac => &[Flac],
        }
    }
    pub fn sound_only(self) -> bool {
        matches!(self, Container::Mp3 | Container::M4a | Container::Wav | Container::Flac)
    }
    /// Arguments that belong right before the file's name; the name itself may end in anything.
    pub fn args(self) -> Vec<String> {
        let mut a = Args(vec![]);
        a.add([
            "-f",
            match self {
                Container::Mkv => "matroska",
                Container::M4a => "ipod",
                c => c.ext(),
            },
        ]);
        if matches!(self, Container::Mp4 | Container::Mov | Container::M4a) {
            a.add(["-movflags", "+faststart"]); // starts to play while it is still loading
        }
        a.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Program, probe};
    use std::io::Write;

    #[test]
    fn every_working_encoder_writes_every_kind_of_file() {
        let dir = tempfile::tempdir().unwrap();
        let found = encoders();
        for id in ["libx264", "libx265", "libsvtav1", "libvpx-vp9", "prores_ks", "dnxhd", "ffv1"] {
            assert!(found.iter().any(|e| e.id == id), "{id}");
        }
        let fps = Fps::new(30000, 1001);
        let mut jobs = vec![];
        for e in found {
            for c in Container::ALL.into_iter().filter(|c| c.video().contains(&e.codec)) {
                for rate in [Rate::Quality(50), Rate::Kbps(900)] {
                    if rate == Rate::Quality(50) || !e.codec.for_editing() {
                        jobs.push((*e, c, rate));
                    }
                }
            }
        }
        for some in jobs.chunks(4) {
            thread::scope(|s| {
                for (e, c, rate) in some.iter().copied() {
                    let file =
                        dir.path().join(format!("{}_{}.{}", e.id, matches!(rate, Rate::Kbps(_)), c.ext()));
                    s.spawn(move || {
                        let mut cmd = ffmpeg(true).unwrap();
                        cmd.args(picture_input(640, 360, fps));
                        cmd.args(["-f", "lavfi", "-t", "0.4", "-i", "sine=r=48000"]);
                        let v = VideoSettings { rate, effort: Effort::Fast, ..VideoSettings::default() };
                        cmd.args(e.args(&v, c, fps))
                            .args(audio_args(Some(c.audio()[0]), 128))
                            .args(c.args())
                            .arg(&file);
                        let (mut p, mut to) = Program::feed(cmd, &Cancel::new()).unwrap();
                        let gray = vec![128u8; 640 * 360 * 3 / 2];
                        (0..12).for_each(|_| drop(to.write_all(&gray)));
                        drop(to);
                        p.finish().unwrap_or_else(|e| panic!("{file:?}: {e}"));
                        let (_, i) = probe(&file).unwrap();
                        assert_eq!(
                            (i.width, i.height, i.fps, i.audio.len()),
                            (640, 360, Some(fps), 1),
                            "{file:?}"
                        );
                        assert_eq!(i.dur, fps.time(12), "{file:?} {}", i.dur.secs());
                        if e.codec != VideoCodec::DnxHr {
                            assert_eq!(
                                (i.matrix.as_str(), i.transfer.as_str()),
                                ("bt709", "bt709"),
                                "{file:?}"
                            );
                        }
                    });
                }
            });
        }
    }

    #[test]
    fn quality_goes_from_worst_to_best() {
        let e = Encoder::by_id("libx264").unwrap();
        assert_eq!([0, 50, 100, 200].map(|q| e.quality_value(q).1), [34, 24, 14, 14]);
        let a = e.args(
            &VideoSettings { rate: Rate::Kbps(8000), ..Default::default() },
            Container::Mp4,
            Fps::new(60, 1),
        );
        assert!(
            a.join(" ").contains("-b:v 8000k -maxrate 12000k -bufsize 16000k")
                && a.join(" ").contains("-g 240")
        );
    }
}
