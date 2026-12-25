//! What is inside a media file.
use crate::{Cancel, Program, Tools, command, ffmpeg};
use anyhow::{Context, Result, anyhow};
use parking_lot::Mutex;
use qedit_core::{AudioStream, Fps, MediaInfo, MediaKind, TICKS, Time};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const VIDEO_EXT: &[&str] = &[
    "mp4", "mov", "mkv", "avi", "webm", "m4v", "gif", "wmv", "flv", "ts", "mts", "m2ts", "mpg", "mpeg",
    "3gp", "ogv", "mxf", "vob", "3g2", "f4v", "asf", "dv", "m2v", "y4m", "apng",
];
pub const IMAGE_EXT: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "bmp", "webp", "tif", "tiff", "tga", "avif", "heic", "heif", "jxl", "ppm",
    "psd",
];
pub const AUDIO_EXT: &[&str] = &[
    "mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "wma", "aif", "aiff", "ac3", "eac3", "amr", "mka",
    "caf", "oga", "mp2", "w64", "wv",
];

/// What a file is, going by its name only.
pub fn kind_by_name(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let is = |list: &[&str]| list.contains(&ext.as_str());
    match () {
        _ if is(VIDEO_EXT) => Some(MediaKind::Video),
        _ if is(IMAGE_EXT) => Some(MediaKind::Image),
        _ if is(AUDIO_EXT) => Some(MediaKind::Audio),
        _ => None,
    }
}

pub fn is_media(path: &Path) -> bool {
    kind_by_name(path).is_some()
}

/// The media files in a folder and the folders in it, in the order people expect ("clip 2" before
/// "clip 10").
pub fn media_files(folder: &Path) -> Vec<PathBuf> {
    fn walk(folder: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let mut all: Vec<PathBuf> =
            fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
        all.sort_by(|a, b| a.is_dir().cmp(&b.is_dir()).then_with(|| by_name(a, b)));
        for p in all {
            if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            } else if p.is_dir() {
                if depth < 8 {
                    walk(&p, depth + 1, out);
                }
            } else if is_media(&p) {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    walk(folder, 0, &mut out);
    out
}

fn by_name(a: &Path, b: &Path) -> Ordering {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let (a, b) = (name(a), name(b));
    let (mut x, mut y) = (a.as_str(), b.as_str());
    loop {
        // the next run of digits, or the next letter
        let part = |s: &str| {
            let digits = s.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 { digits } else { s.chars().next().map_or(0, char::len_utf8) }
        };
        let (i, j) = (part(x), part(y));
        if i == 0 || j == 0 {
            return i.cmp(&j).then_with(|| a.cmp(&b));
        }
        let order = match (x[..i].parse::<u64>(), y[..j].parse::<u64>()) {
            (Ok(m), Ok(n)) => m.cmp(&n),
            _ => x[..i].cmp(&y[..j]),
        };
        if order != Ordering::Equal {
            return order;
        }
        (x, y) = (&x[i..], &y[j..]);
    }
}

const STREAMS: &str = "format=format_name,start_time,duration:stream=index,codec_type,codec_name,width,height,\
    pix_fmt,sample_aspect_ratio,avg_frame_rate,r_frame_rate,time_base,start_pts,duration_ts,color_space,\
    color_transfer,color_primaries,color_range,field_order,channels,sample_rate:stream_disposition=attached_pic:\
    stream_tags=title,handler_name,rotate,alpha_mode,DURATION:stream_side_data=rotation";

/// Kind and details of a media file. Asked for the same, unchanged file again, it answers at once.
/// The first time takes about a tenth of a second, longer for files that don't say how long they are.
pub fn probe(path: &Path) -> Result<(MediaKind, MediaInfo)> {
    type Key = (PathBuf, u64, SystemTime);
    static KNOWN: Mutex<Option<HashMap<Key, (MediaKind, MediaInfo)>>> = Mutex::new(None);
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    let meta = fs::metadata(path).map_err(|e| anyhow!("{name} can't be opened: {e}"))?;
    let modified = meta.modified().unwrap_or(UNIX_EPOCH);
    let key = (path.to_path_buf(), meta.len(), modified);
    if let Some(r) = KNOWN.lock().as_ref().and_then(|k| k.get(&key)) {
        return Ok(r.clone());
    }
    let (kind, mut info) = read(path).map_err(|e| {
        log::warn!("probe {name}: {e:#}");
        anyhow!("{name} can't be used: it is damaged or not a kind of file FFmpeg knows")
    })?;
    info.bytes = meta.len();
    info.modified = modified.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    KNOWN.lock().get_or_insert_default().insert(key, (kind, info.clone()));
    Ok((kind, info))
}

fn read(path: &Path) -> Result<(MediaKind, MediaInfo)> {
    if kind_by_name(path) == Some(MediaKind::Image)
        && let Some(r) = read_image(path)
    {
        return Ok(r);
    }
    let v = ask(path, &format!("{STREAMS}:packet=stream_index,pts"), "%+#600")?;
    if still_format(&v) {
        return read_image(path).context("no picture");
    }
    let streams = v["streams"].as_array().map_or(&[][..], |s| s);
    let of = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);
    let mut info = MediaInfo { audio: of("audio").map(audio_stream).collect(), ..MediaInfo::default() };
    // a song's cover isn't a video
    let video = of("video")
        .find(|s| num(&s["disposition"]["attached_pic"]) != Some(1.0) && num(&s["width"]) > Some(0.0));
    let c_start = num(&v["format"]["start_time"]).map_or(Time::ZERO, Time::from_secs);
    let mut c_len = num(&v["format"]["duration"]).map_or(Time::ZERO, Time::from_secs);
    if c_len <= Time::ZERO {
        c_len = measure(path)?; // browser recordings, for example, don't say how long they are
    }
    let c_end = c_start + c_len;
    let Some(s) = video else {
        let first = of("audio").next().context("no picture and no sound")?;
        info.codec = text(&first["codec_name"]);
        info.start = stamp(first, &first["start_pts"]).unwrap_or(c_start);
        info.dur = c_end - info.start;
        return Ok((MediaKind::Audio, info));
    };
    picture(&mut info, s, s);
    let index = &s["index"];
    let packets =
        v["packets"].as_array().map_or(&[][..], |p| p).iter().filter(|p| p["stream_index"] == *index);
    let mut stamps: Vec<Time> = packets.clone().filter_map(|p| stamp(s, &p["pts"])).collect();
    stamps.sort();
    if text(&v["format"]["format_name"]) == "gif" && packets.count() == 1 {
        return Ok((MediaKind::Image, info));
    }
    let (fps, vfr) = rate(&s["avg_frame_rate"], &s["r_frame_rate"], &stamps);
    (info.fps, info.vfr) = (Some(fps), vfr);
    info.interlaced = matches!(s["field_order"].as_str(), Some("tt" | "bb" | "tb" | "bt"));
    let first = stamp(s, &s["start_pts"]).unwrap_or(c_start);
    // Sound that starts a moment earlier (codecs do that) must not push the pictures off their frames.
    info.start = if first - c_start <= Time(TICKS / 2) { first } else { c_start };
    let v_end = stamp(s, &s["duration_ts"]).map(|d| first + d).or_else(|| {
        let t: Vec<f64> = s["tags"]["DURATION"].as_str()?.split(':').filter_map(|x| x.parse().ok()).collect();
        (t.len() == 3).then(|| Time::from_secs(t[0] * 3600.0 + t[1] * 60.0 + t[2]))
    });
    let end = match v_end {
        // sound often ends a few milliseconds later: no reason to show the last picture longer
        Some(e) if e > info.start && (c_end - e).abs() <= Time(TICKS / 10) => e,
        _ => c_end,
    };
    info.dur = whole_frames(end - info.start, fps, vfr);
    Ok((MediaKind::Video, info))
}

/// Lengths are written in milliseconds or so: back to whole frames, else the last one gets lost.
fn whole_frames(dur: Time, fps: Fps, vfr: bool) -> Time {
    let r = fps.round(dur);
    if !vfr && r > Time::ZERO && (r - dur).abs().0 * 10 < fps.frame_dur().0 { r } else { dur }
}

fn read_image(path: &Path) -> Option<(MediaKind, MediaInfo)> {
    // the way a photo has to be turned is only noted in the picture itself
    let v = ask(path, &format!("{STREAMS}:frame=pix_fmt:frame_side_data=rotation"), "%+#1").ok()?;
    let format = text(&v["format"]["format_name"]);
    if !still_format(&v) && !format.contains("mov") {
        return None;
    }
    let s = v["streams"].as_array()?.iter().find(|s| s["codec_type"] == "video")?;
    let mut info = MediaInfo::default();
    picture(&mut info, s, &v["frames"][0]);
    (info.width > 0).then_some((MediaKind::Image, info))
}

fn still_format(v: &Value) -> bool {
    let f = text(&v["format"]["format_name"]);
    f == "image2" || f.ends_with("_pipe")
}

/// What stream s says about its pictures; `turned` is where the rotation is noted.
fn picture(info: &mut MediaInfo, s: &Value, turned: &Value) {
    let (w, h) = (num(&s["width"]).unwrap_or(0.0), num(&s["height"]).unwrap_or(0.0));
    let sar = fraction(&s["sample_aspect_ratio"]).map_or(1.0, |(n, d)| n as f64 / d as f64);
    (info.width, info.height) = ((w * sar).round() as u32, h as u32);
    let sides = turned["side_data_list"].as_array().map_or(&[][..], |a| a);
    let turn = sides.iter().find_map(|d| num(&d["rotation"])).or(num(&s["tags"]["rotate"])).unwrap_or(0.0);
    if turn.round() as i64 % 180 != 0 {
        (info.width, info.height) = (info.height, info.width);
    }
    info.codec = text(&s["codec_name"]);
    info.pix_fmt = text(&s["pix_fmt"]);
    info.matrix = text(&s["color_space"]);
    info.transfer = text(&s["color_transfer"]);
    info.primaries = text(&s["color_primaries"]);
    info.range = text(&s["color_range"]);
    if info.range.is_empty() && info.pix_fmt.starts_with("yuvj") {
        info.range = "pc".into();
    }
    let f = info.pix_fmt.as_str();
    info.alpha =
        ["yuva", "rgba", "argb", "bgra", "abgr", "gbrap", "ya", "pal8"].iter().any(|p| f.starts_with(p))
            || (num(&s["tags"]["alpha_mode"]) == Some(1.0) && alpha_decoder(&info.codec).is_some());
}

/// WebM keeps transparency in a second stream that only Google's own decoder reads.
pub(crate) fn alpha_decoder(codec: &str) -> Option<&'static str> {
    static KNOWN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let name = match codec {
        "vp9" => "libvpx-vp9",
        "vp8" => "libvpx",
        _ => return None,
    };
    let all = KNOWN.get_or_init(|| {
        let mut c = match ffmpeg(true) {
            Ok(c) => c,
            Err(_) => return String::new(),
        };
        c.arg("-decoders");
        let out = Program::start(c, &Cancel::new()).and_then(Program::output).unwrap_or_default();
        String::from_utf8_lossy(&out).into_owned()
    });
    all.split_whitespace().any(|w| w == name).then_some(name)
}

fn audio_stream(s: &Value) -> AudioStream {
    let title = text(&s["tags"]["title"]);
    let handler = text(&s["tags"]["handler_name"]);
    let generic =
        ["soundhandler", "sound media handler", "core media audio", "mainconcept", "audiohandler", "handler"];
    let named = !handler.is_empty() && !generic.iter().any(|g| handler.to_lowercase().contains(g));
    AudioStream {
        codec: text(&s["codec_name"]),
        channels: num(&s["channels"]).unwrap_or(0.0) as u32,
        rate: num(&s["sample_rate"]).unwrap_or(0.0) as u32,
        title: if title.is_empty() && named { handler } else { title },
    }
}

/// The usual frame rate, and whether it varies. What files claim is often an average (29.87) or
/// nonsense, so the distances between the first few hundred pictures decide.
fn rate(avg: &Value, base: &Value, stamps: &[Time]) -> (Fps, bool) {
    let real =
        |v: &Value| fraction(v).map(|(n, d)| n as f64 / d as f64).filter(|f| (1.0..=1000.0).contains(f));
    let (avg, base_fps) = (real(avg), real(base));
    let mut steps: Vec<f64> = stamps.windows(2).map(|w| (w[1] - w[0]).secs()).filter(|d| *d > 0.0).collect();
    steps.sort_by(f64::total_cmp);
    let usual = (steps.len() >= 4).then(|| steps[steps.len() / 2]);
    // shaky time stamps need the average, without the pauses of a screen recording
    let mid = &steps[steps.len() / 10..steps.len() - steps.len() / 10];
    let average = usual.map(|_| mid.iter().sum::<f64>() / mid.len() as f64);
    let near = |f: f64, by: f64| {
        let off = |c: &Fps| (c.as_f64() / f - 1.0).abs();
        Fps::COMMON.into_iter().min_by(|a, b| off(a).total_cmp(&off(b))).filter(|c| off(c) < by)
    };
    let exact = |v: &Value, f: f64| {
        near(f, 1e-4)
            .or_else(|| Some(Fps::new(fraction(v)?.0.try_into().ok()?, fraction(v)?.1.try_into().ok()?)))
    };
    let fps = match (usual, base_fps, avg) {
        (Some(m), Some(b), _) if (b * m - 1.0).abs() < 0.035 => exact(base, b),
        (Some(m), _, Some(a)) if (a * m - 1.0).abs() < 0.01 => near(a, 0.002),
        _ => None,
    };
    // steps written in milliseconds say 17, 17, 16: only the usual rates are worth guessing from that
    let guess = usual.map(|m| {
        let common = near(1.0 / m, 0.03).or_else(|| near(1.0 / average?, 0.04));
        common.unwrap_or(Fps::from_f64(1.0 / m))
    });
    let fps = fps.or(guess).or(avg.map(Fps::from_f64)).or(base_fps.map(Fps::from_f64)).unwrap_or_default();
    let step = 1.0 / fps.as_f64();
    let odd = steps.iter().filter(|d| (*d - step).abs() > (step * 0.08).max(0.0021)).count();
    let missing = avg.is_some_and(|a| a < fps.as_f64() * 0.99);
    (fps, missing || odd * 30 > steps.len())
}

/// Reads through a file, without decoding it, to see how long it is.
fn measure(path: &Path) -> Result<Time> {
    let mut c = ffmpeg(true)?;
    c.args(["-nostats", "-progress", "pipe:1", "-i"])
        .arg(path)
        .args(["-map", "0", "-c", "copy", "-f", "null", "-"]);
    let out = Program::start(c, &Cancel::new())?.output()?;
    let out = String::from_utf8_lossy(&out).into_owned();
    let last = out.lines().rev().find_map(|l| l.strip_prefix("out_time_us=")?.trim().parse::<i64>().ok());
    Ok(Time::from_secs(last.context("no length")? as f64 / 1e6))
}

fn ask(path: &Path, entries: &str, packets: &str) -> Result<Value> {
    let tools = Tools::get().context("FFmpeg wasn't found")?;
    let mut c = command(&tools.ffprobe, false);
    c.args(["-v", "error", "-read_intervals", packets, "-show_entries", entries, "-of", "json"]).arg(path);
    Ok(serde_json::from_slice(&Program::start(c, &Cancel::new())?.output()?)?)
}

/// ffprobe writes most numbers as text.
fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|n: &f64| n.is_finite())
}
fn text(v: &Value) -> String {
    let t = v.as_str().unwrap_or("");
    if matches!(t, "unknown" | "reserved" | "N/A") { String::new() } else { t.into() }
}
/// "30000/1001" or "64:45"; None for "0/0"
fn fraction(v: &Value) -> Option<(i64, i64)> {
    let (n, d) = v.as_str()?.split_once(['/', ':'])?;
    let (n, d) = (n.parse().ok()?, d.parse().ok()?);
    (n > 0 && d > 0).then_some((n, d))
}
fn stamp(stream: &Value, pts: &Value) -> Option<Time> {
    let (n, d) = fraction(&stream["time_base"])?;
    Some(Time((pts.as_i64()? as i128 * n as i128 * TICKS as i128 / d as i128) as i64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use serde_json::json;

    #[test]
    fn frame_rates_are_understood() {
        let r = |avg: &str, base: &str, at: &dyn Fn(i64) -> f64| {
            let stamps: Vec<Time> = (0..200).map(|n| Time::from_secs(at(n))).collect();
            let (fps, vfr) = rate(&json!(avg), &json!(base), &stamps);
            (fps.label(), vfr)
        };
        let ms = |s: f64| (s * 1000.0).round() / 1000.0;
        assert_eq!(r("60/1", "60/1", &|n| ms(n as f64 / 60.0)), ("60".into(), false));
        assert_eq!(r("24000/1001", "24000/1001", &|n| n as f64 * 1001.0 / 24000.0), ("23.976".into(), false));
        // a phone: 30 fps, give or take, with an average nobody would edit at
        let shaky = |n: i64| n as f64 / 30.0 + [0.0, 0.004, -0.003, 0.006][n as usize % 4];
        assert_eq!(r("2987/100", "90000/1", &shaky), ("30".into(), true));
        // a screen recording: 60 fps, but only when something moves
        assert_eq!(r("214/10", "60/1", &|n| (n + n / 40 * 90) as f64 / 60.0), ("60".into(), true));
        assert_eq!(r("10/1", "10/1", &|n| n as f64 / 10.0), ("10".into(), false));
        assert_eq!(r("0/0", "0/0", &|n| ms(n as f64 / 144.0)), ("144".into(), false));
    }

    #[test]
    fn names_are_sorted_like_people_do() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("a")).unwrap();
        for n in ["clip 10.mp4", "Clip 2.MP4", "notes.txt", "a/x.png", "b.wav", ".hidden.png"] {
            fs::write(dir.path().join(n), b"").unwrap();
        }
        let names: Vec<String> = media_files(dir.path())
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["b.wav", "Clip 2.MP4", "clip 10.mp4", "x.png"]);
    }

    #[test]
    fn files_are_described() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        // two titled sounds, times in milliseconds, sound starting earlier than the picture
        ff(&format!(
            "-f lavfi -i testsrc2=s=320x180:r=60:d=2 -f lavfi -i sine=d=2.01 -map 0:v -map 1:a -map 1:a -c:v libx264 \
             -preset ultrafast -c:a libopus -metadata:s:a:0 title=Game -metadata:s:a:1 title=Mic {}",
            q(&p("two.mkv"))
        ));
        let (kind, i) = probe(&p("two.mkv")).unwrap();
        assert_eq!(
            (kind, i.width, i.height, i.fps, i.vfr),
            (MediaKind::Video, 320, 180, Some(Fps::new(60, 1)), false)
        );
        assert_eq!(i.dur, Time::from_secs(2.0));
        assert_eq!(
            i.audio.iter().map(|a| (a.title.as_str(), a.channels, a.rate)).collect::<Vec<_>>(),
            [("Game", 1, 48000), ("Mic", 1, 48000)]
        );
        // filmed upright: stored sideways with a note
        ff(&format!("-i {} -c copy -map 0:v {}", q(&p("two.mkv")), q(&p("flat.mp4"))));
        ff(&format!("-display_rotation 90 -i {} -c copy {}", q(&p("flat.mp4")), q(&p("up.mp4"))));
        let (_, i) = probe(&p("up.mp4")).unwrap();
        assert_eq!((i.width, i.height, i.dur, i.start), (180, 320, Time::from_secs(2.0), Time::ZERO));
        // no length noted, as in recordings of a browser
        ff(&format!("-i {} -c copy -map 0:v -live 1 {}", q(&p("two.mkv")), q(&p("live.webm.mkv"))));
        let (_, i) = probe(&p("live.webm.mkv")).unwrap();
        assert!((i.dur.secs() - 2.0).abs() < 0.03, "{:?}", i.dur.secs());
        // pictures: transparency, a photo that has to be turned, animated and still GIFs
        ff(&format!("-f lavfi -i color=red@0.5:s=64x32,format=rgba -frames:v 1 {}", q(&p("a.png"))));
        let (kind, i) = probe(&p("a.png")).unwrap();
        assert_eq!((kind, i.width, i.alpha, i.dur), (MediaKind::Image, 64, true, Time::ZERO));
        ff(&format!("-f lavfi -i testsrc2=s=64x32 -frames:v 1 {}", q(&p("j.jpg"))));
        turn_jpeg(&p("j.jpg"), 6);
        let (kind, i) = probe(&p("j.jpg")).unwrap();
        assert_eq!((kind, i.width, i.height, i.alpha), (MediaKind::Image, 32, 64, false));
        ff(&format!("-f lavfi -i testsrc2=s=64x32:r=10:d=1 {}", q(&p("m.gif"))));
        assert_eq!(probe(&p("m.gif")).unwrap().0, MediaKind::Video);
        ff(&format!("-f lavfi -i testsrc2=s=64x32 -frames:v 1 {}", q(&p("s.gif"))));
        assert_eq!(probe(&p("s.gif")).unwrap().0, MediaKind::Image);
        // a song with a cover, and something that is no media at all
        ff(&format!(
            "-f lavfi -i sine=d=1 -i {} -map 0 -map 1 -c:v mjpeg -disposition:v attached_pic {}",
            q(&p("a.png")),
            q(&p("song.mp3"))
        ));
        let (kind, i) = probe(&p("song.mp3")).unwrap();
        assert_eq!((kind, i.audio.len(), i.codec.as_str()), (MediaKind::Audio, 1, "mp3"));
        assert!((i.dur.secs() - 1.0).abs() < 0.06);
        fs::write(p("bad.mp4"), b"no video").unwrap();
        assert!(probe(&p("bad.mp4")).unwrap_err().to_string().starts_with("bad.mp4 can't be used"));
    }

    #[test]
    fn cancelling_ends_a_program_and_what_it_started() {
        for through_another in [false, true] {
            let mut c = ffmpeg(true).unwrap();
            if through_another {
                let mut cmd = command(Path::new("cmd.exe"), true);
                cmd.arg("/c").arg(c.get_program()).args(c.get_args());
                c = cmd;
            }
            c.args(["-re", "-f", "lavfi", "-i", "anullsrc", "-t", "60", "-f", "null", "-"]);
            let cancel = Cancel::new();
            let p = Program::start(c, &cancel).unwrap();
            let other = cancel.clone();
            let t = std::time::Instant::now();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(300));
                other.cancel();
            });
            assert_eq!(p.output().unwrap_err().to_string(), "Cancelled");
            assert!(t.elapsed().as_secs() < 5);
        }
    }
}
