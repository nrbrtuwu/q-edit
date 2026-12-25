//! The FFmpeg that writes the file, and what is said when it can't.
use super::control::{Control, Picture};
use super::options::{Format, Frame, Settings, is_timecode};
use anyhow::{Result, bail};
use qedit_core::{Fps, Time};
use qedit_media::{Encoder, audio_args, ffmpeg, picture_input};
use std::path::Path;
use std::process::Command;

/// Loudest sample after the volume was changed to a target.
const PEAK: f64 = 0.891;

/// All that FFmpeg has to know.
#[derive(Clone, Copy)]
pub(super) struct Job<'a> {
    pub settings: &'a Settings,
    pub frame: Frame,
    pub fps: Fps,
    pub dur: Time,
    /// Overrides the data rate that follows from the settings, for a second try.
    pub kbps: Option<u32>,
    pub encoder: Option<Encoder>,
    /// Where the sound comes from; None = no sound.
    pub sound: Option<&'a str>,
    /// Decibels to add.
    pub gain: Option<f64>,
    pub chapters: Option<&'a Path>,
    pub background: bool,
    /// The file, or the folder for pictures.
    pub out: &'a Path,
}

/// The encoder gets all colours of the renderer instead of the usual halved ones.
pub(super) fn wants_rgba(s: &Settings) -> bool {
    use qedit_media::VideoCodec::*;
    matches!(s.format, Format::Gif | Format::Webp | Format::Png)
        || matches!(s.codec, ProRes | DnxHr) && !s.format.video().is_empty()
}

pub(super) fn command(j: &Job) -> Result<Command> {
    let s = j.settings;
    let (w, h, rgba, alpha) =
        (j.frame.width, j.frame.height, wants_rgba(s), s.transparent && s.can_be_transparent());
    let pictures = !s.format.sound_only();
    let mut c = ffmpeg(j.background)?;
    c.arg("-y");
    if pictures && rgba {
        c.args(["-f", "rawvideo", "-pix_fmt", "rgba", "-video_size", &format!("{w}x{h}")]);
        c.args(["-framerate", &format!("{}/{}", j.fps.num, j.fps.den), "-i", "pipe:0"]);
    } else if pictures {
        c.args(picture_input(w, h, j.fps));
    }
    if let Some(path) = j.sound {
        c.args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i", path]);
    }
    if let Some(f) = j.chapters {
        let n = pictures as usize + j.sound.is_some() as usize;
        c.args(["-f", "ffmetadata", "-i"]).arg(f).args(["-map_chapters", &n.to_string()]);
    }
    if pictures {
        c.args(["-map", "0:v", "-fps_mode", "passthrough"]);
        pictures_to(&mut c, j, alpha)?;
    }
    if j.sound.is_some() {
        c.args(["-map", if pictures { "1:a" } else { "0:a" }]);
        c.args(audio_args(s.audio(), s.sound_kbps(j.dur)));
        if let Some(gain) = j.gain {
            let limit =
                format!("volume={gain:.2}dB,alimiter=limit={PEAK}:attack=5:release=50:level=0:latency=1");
            c.args(["-af", &limit]);
        }
    }
    if !s.title.trim().is_empty() {
        c.args(["-metadata", &format!("title={}", s.title.trim())]);
    }
    c.args(["-metadata", "comment=Made with q-edit"]);
    if is_timecode(&s.timecode) && matches!(s.format, Format::Mp4 | Format::Mov | Format::Mkv) {
        c.args(["-timecode", &s.timecode]);
    }
    match s.format {
        Format::Webp => {
            c.args(["-loop", "0", "-f", "webp"]).arg(j.out);
        }
        Format::Png => {
            let name = j.out.file_name().unwrap_or_default().to_string_lossy().replace(".exporting", "");
            let dir = j.out.to_string_lossy().replace('%', "%%");
            c.args(["-f", "image2"]).arg(format!("{dir}\\{}_%06d.png", name.replace('%', "%%")));
        }
        Format::Gif => {
            c.args(["-loop", "0", "-f", "gif"]).arg(j.out);
        }
        f => {
            c.args(f.container().map(|c| c.args()).unwrap_or_default()).arg(j.out);
        }
    }
    Ok(c)
}

fn pictures_to(c: &mut Command, j: &Job, alpha: bool) -> Result<()> {
    let s = j.settings;
    // the renderer multiplies the colours with alpha
    let straight = if alpha { "format=gbrap,unpremultiply=inplace=1," } else { "" };
    match s.format {
        Format::Gif => {
            // one palette for everything; only what moves is written
            let palette = "split[a][b];[a]palettegen=stats_mode=diff[p];\
                           [b][p]paletteuse=dither=sierra2_4a:diff_mode=rectangle";
            c.args(["-vf", palette]);
        }
        Format::Webp => {
            let q = if let super::Goal::Quality(q) = s.goal { q.min(100) } else { 70 };
            let to = if alpha { "yuva420p" } else { "yuv420p" };
            c.args(["-vf", &format!("{straight}format={to}")]);
            c.args(["-c:v", "libwebp_anim", "-q:v", &q.to_string(), "-compression_level", "4"]);
        }
        Format::Png => {
            c.args(["-vf", &format!("{straight}format={}", if alpha { "rgba" } else { "rgb24" })]);
            c.args(["-c:v", "png"]);
        }
        f => {
            let (Some(e), Some(container)) = (j.encoder, f.container()) else { bail!("no encoder") };
            let mut v = s.video(j.dur);
            if let Some(k) = j.kbps {
                v.rate = qedit_media::Rate::Kbps(k);
            }
            let args = e.args(&v, container, j.fps);
            if wants_rgba(s) {
                let at = args.iter().position(|a| a == "-pix_fmt").map(|i| args[i + 1].clone());
                let pix = if alpha { "yuva444p10le".into() } else { at.unwrap_or_default() };
                c.args(["-vf", &format!(
                    "{straight}scale=out_color_matrix=bt709:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_int,\
                     format={pix}"
                )]);
                c.args(args).args(["-pix_fmt", &pix]);
            } else {
                c.args(args);
            }
        }
    }
    Ok(())
}

/// Chapters the way FFmpeg reads them.
pub(super) fn chapter_file(chapters: &[(Time, String)], dur: Time) -> String {
    let mut out = String::from(";FFMETADATA1\n");
    let ms = |t: Time| (t.secs() * 1000.0).round() as i64;
    for (i, (t, name)) in chapters.iter().enumerate() {
        let end = chapters.get(i + 1).map_or(dur, |c| c.0);
        let mut title = String::new();
        for c in name.chars() {
            match c {
                '=' | ';' | '#' | '\\' => title.extend(['\\', c]),
                '\n' | '\r' => title.push(' '),
                c => title.push(c),
            }
        }
        out += &format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={title}\n", ms(*t), ms(end));
    }
    out
}

/// Why FFmpeg stopped: something the user can change (true), or the encoder itself.
pub(super) fn explain(messages: &str) -> Option<&'static str> {
    let m = messages.to_lowercase();
    if m.contains("no space left") || m.contains("enospc") || m.contains("disk full") {
        return Some("The disk is full. Make some room or choose another folder, then try again.");
    }
    if m.contains("permission denied") || m.contains("read-only") {
        return Some(
            "The file can't be written there. Choose another folder or close the program that has it open.",
        );
    }
    if m.contains("file too large") {
        return Some("This disk can't hold files that big. Choose another disk, or a smaller quality.");
    }
    None
}

/// Takes a small picture out of what goes to the encoder.
pub(super) fn small(data: &[u8], w: u32, h: u32, rgba: bool) -> Picture {
    let k = (320.0 / w.max(h) as f64).min(1.0);
    let (sw, sh) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
    let (w, h) = (w as usize, h as usize);
    let mut out = Vec::with_capacity((sw * sh * 4) as usize);
    for y in 0..sh as usize {
        for x in 0..sw as usize {
            let (x, y) = (((x as f64 + 0.5) / k) as usize, ((y as f64 + 0.5) / k) as usize);
            let (x, y) = (x.min(w - 1), y.min(h - 1));
            if rgba {
                out.extend(&data[(y * w + x) * 4..][..3]);
            } else {
                let c = w * h + y / 2 * w + x / 2 * 2;
                let l = (data[y * w + x] as f64 - 16.0) * 255.0 / 219.0;
                let (cb, cr) = (data[c] as f64 - 128.0, data[c + 1] as f64 - 128.0);
                let rgb = [l + 1.7927 * cr, l - 0.2132 * cb - 0.5329 * cr, l + 2.1124 * cb];
                out.extend(rgb.map(|v| v.round().clamp(0.0, 255.0) as u8));
            }
            out.push(255);
        }
    }
    Picture { width: sw, height: sh, rgba: out }
}

/// Shows a picture now and then, if somebody looks.
pub(super) struct Shower {
    pub control: Control,
    pub size: (u32, u32),
    pub rgba: bool,
    pub last: Option<std::time::Instant>,
}

impl Shower {
    pub fn see(&mut self, data: &[u8]) {
        let due = self.last.is_none_or(|t| t.elapsed().as_millis() > 400);
        if due && (self.control.watched() || self.last.is_none()) {
            self.last = Some(std::time::Instant::now());
            self.control.show(small(data, self.size.0, self.size.1, self.rgba));
        }
    }
}
