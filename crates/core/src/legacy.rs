//! Projects of q-edit 1.x and 2.x (the Python program). Their files keep times in seconds and a
//! flat list of clips with a few optional keys each; missing keys mean the defaults used there.
use crate::{
    Backdrop, Clip, ClipId, Color, Fps, HideStyle, LinkId, Marker, MarkerId, Media, MediaId, MediaInfo,
    MediaKind, Project, Prop, Rect, Source, Text, TextAnim, Time, Track, TrackId, TrackKind, Transition,
    TransitionKind, Word, edit,
};
use anyhow::{Result, bail};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Tells what a media file is; None if it can't be read.
pub type Probe<'a> = dyn Fn(&Path) -> Option<(MediaKind, MediaInfo)> + 'a;

/// Reads an old project file. The notes say what could not be taken over.
pub fn load(path: &Path, probe: &Probe) -> Result<(Project, Vec<String>)> {
    let data = crate::file::read_json(path)?;
    if !data.get("clips").is_some_and(Value::is_array) {
        bail!("{} is damaged or not a q-edit project", path.display());
    }
    Ok(convert(&data, path.parent().unwrap_or(Path::new(".")), probe))
}

fn num(v: &Value, key: &str, default: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(default)
}
fn flag(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}
fn string<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or(default)
}
fn secs(s: f64) -> Time {
    Time::from_secs(s.clamp(0.0, 1e7))
}
fn color(v: &Value, key: &str, default: Color) -> Color {
    Color::hex(string(v, key, "")).unwrap_or(default)
}

/// The spoken word's colour was stored by name.
fn highlight_color(c: &Value) -> Color {
    let v = string(c, "hl_color", "Yellow");
    let named = match v {
        "Green" => "#3CFF6A",
        "Cyan" => "#3CDCFF",
        "Pink" => "#FF50D2",
        "Orange" => "#FF9A1E",
        "Red" => "#FF3C3C",
        "Yellow" => "#FFE000",
        other => other,
    };
    Color::hex(named).unwrap_or(Color::rgb(255, 224, 0))
}

/// A clip as far as every kind has it.
struct Old<'a> {
    v: &'a Value,
    video: bool,
    track: usize,
    start: f64,
    dur: f64,
    inp: f64,
    speed: f64,
}

/// The usable clips; the files may be damaged or edited by hand.
fn old_clip(v: &Value) -> Option<Old<'_>> {
    let get = |k| v.get(k).and_then(Value::as_f64).filter(|x: &f64| x.is_finite());
    let kind = v.get("kind")?.as_str()?;
    let (start, dur) = (get("start")?.max(0.0), get("dur")?);
    (matches!(kind, "v" | "a") && dur > 0.0).then(|| Old {
        v,
        video: kind == "v",
        track: get("track").unwrap_or(0.0).clamp(0.0, 99.0) as usize,
        start,
        dur,
        inp: get("inp").unwrap_or(0.0).max(0.0),
        speed: (num(v, "speed", 100.0) / 100.0).clamp(edit::MIN_SPEED, edit::MAX_SPEED),
    })
}

fn guess_kind(path: &str) -> MediaKind {
    let ext = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "tif" | "tiff" => MediaKind::Image,
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "opus" | "wma" => MediaKind::Audio,
        _ => MediaKind::Video,
    }
}

/// Finds or probes the file of a clip and returns its place in the project's media.
fn media_of(
    p: &mut Project,
    known: &mut HashMap<String, MediaId>,
    c: &Old,
    base: &Path,
    probe: &Probe,
) -> Option<MediaId> {
    let stored = c.v.get("path")?.as_str().filter(|s| !s.is_empty())?;
    let mut path = PathBuf::from(stored);
    let rel = c.v.get("rel").and_then(Value::as_str).filter(|r| !r.is_empty());
    if !path.is_file()
        && let Some(near) = rel.map(|r| base.join(r)).filter(|f| f.is_file())
    {
        path = near;
    }
    let key = path.to_string_lossy().to_lowercase();
    let id = match known.get(&key) {
        Some(&id) => id,
        None => {
            let found = path.is_file().then(|| probe(&path)).flatten();
            let offline = found.is_none();
            let (kind, info) = found.unwrap_or_else(|| (guess_kind(stored), MediaInfo::default()));
            let id = MediaId(p.new_id());
            let name = stored.rsplit(['/', '\\']).next().unwrap_or(stored).to_string();
            p.media.push(Media {
                id,
                path,
                rel: rel.map(String::from),
                name,
                kind,
                info,
                bin: None,
                label: Default::default(),
                mark_in: None,
                mark_out: None,
                proxy: None,
                offline,
            });
            known.insert(key, id);
            id
        }
    };
    // nothing is known about a missing file but what the clips took from it
    let m = p.media_mut(id)?;
    if m.offline && m.kind != MediaKind::Image {
        m.info.dur = m.info.dur.max(secs(c.inp + c.dur * c.speed));
        if !c.video {
            let n = num(c.v, "stream", 0.0).clamp(0.0, 63.0) as usize + 1;
            m.info.audio.resize(m.info.audio.len().max(n), Default::default());
        }
    }
    Some(id)
}

fn text_of(c: &Old) -> Text {
    let v = c.v;
    let text = string(v, "caption", "").to_string();
    // timed words are only used while the text still has as many words
    let said: Vec<&str> = text.split_whitespace().collect();
    let timed = v.get("words").and_then(Value::as_array);
    let words = timed
        .filter(|w| w.len() == said.len())
        .into_iter()
        .flatten()
        .zip(&said)
        .filter_map(|(w, s)| {
            let (a, b) = (w.get(0)?.as_f64()?, w.get(1)?.as_f64()?);
            Some(Word { start: secs(a), end: secs(b), text: s.to_string() })
        })
        .collect();
    let caption = v.get("words").is_some();
    let anim = match string(v, "anim", "None") {
        "Pop" => TextAnim::Pop,
        "Slide up" => TextAnim::SlideUp,
        "Word by word" => TextAnim::WordByWord,
        _ => TextAnim::None,
    };
    Text {
        words,
        caption,
        font: string(v, "font", "Montserrat SemiBold").into(),
        color: color(v, "text_color", Color::WHITE),
        // 100 % was an outline of 9 % of the font size
        outline: (0.09 * num(v, "outline", 100.0)).clamp(0.0, 100.0),
        outline_color: color(v, "outline_color", Color::BLACK),
        box_opacity: num(v, "box", 0.0).clamp(0.0, 100.0),
        box_color: color(v, "box_color", Color::BLACK),
        upper: flag(v, "upper", false),
        wrap: 88.0,
        highlight: caption && flag(v, "highlight", true),
        highlight_color: highlight_color(v),
        anim_in: anim,
        text,
        ..Text::default()
    }
}

/// Position, size, rotation and opacity, which pictures and text share.
fn transform(clip: &mut Clip, v: &Value) {
    let mut set = |p, value| clip.props.set(p, Time::ZERO, value);
    set(Prop::PosX, num(v, "pos_x", 0.0));
    set(Prop::PosY, num(v, "pos_y", 0.0));
    set(Prop::Zoom, num(v, "zoom", 1.0) * 100.0);
    set(Prop::Rotation, num(v, "rotation", 0.0));
    set(Prop::Opacity, num(v, "opacity", 100.0));
}

fn picture(clip: &mut Clip, v: &Value) {
    transform(clip, v);
    let mut set = |p, value| clip.props.set(p, Time::ZERO, value);
    for (prop, key) in [
        (Prop::CropL, "crop_l"),
        (Prop::CropR, "crop_r"),
        (Prop::CropT, "crop_t"),
        (Prop::CropB, "crop_b"),
        (Prop::SlowZoom, "slow_zoom"),
        (Prop::Brightness, "bright"),
        (Prop::Contrast, "contrast"),
        (Prop::Saturation, "satur"),
        (Prop::Temperature, "temp"),
    ] {
        set(prop, num(v, key, 0.0));
    }
    clip.flip_h = flag(v, "flip_h", false);
    clip.flip_v = flag(v, "flip_v", false);
    if flag(v, "blur_bg", false) {
        clip.backdrop = Backdrop::Blur;
    }
}

fn sound(clip: &mut Clip, v: &Value) {
    clip.props.set(Prop::Gain, Time::ZERO, num(v, "volume", 0.0));
    clip.props.set(Prop::Pan, Time::ZERO, num(v, "pan", 0.0) * 100.0);
    clip.clean_voice = flag(v, "clean", false);
    clip.keep_pitch = flag(v, "keep_pitch", true);
}

fn transition(v: &Value, video: bool) -> Option<Transition> {
    let dur = secs(num(v, "trans", 0.0));
    let kind = match string(v, "trans_kind", "Dissolve") {
        _ if !video => TransitionKind::Dissolve,
        "Slide from the right" => TransitionKind::SlideLeft,
        "Slide from the left" => TransitionKind::SlideRight,
        "Slide from below" => TransitionKind::SlideUp,
        "Slide from above" => TransitionKind::SlideDown,
        _ => TransitionKind::Dissolve,
    };
    (dur > Time::ZERO).then_some(Transition { kind, dur, ease: Default::default() })
}

fn track(p: &mut Project, v: Option<&Value>, off_key: &str) -> Track {
    let none = Value::Null;
    let v = v.unwrap_or(&none);
    Track {
        id: TrackId(p.new_id()),
        name: v.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).map(String::from),
        on: !flag(v, off_key, false),
        solo: flag(v, "solo", false),
        lock: flag(v, "lock", false),
        gain: num(v, "vol", 0.0),
        duck: flag(v, "duck", false),
        height: num(v, "h", f64::from(Track::default().height)).clamp(24.0, 160.0) as f32,
        ..Track::default()
    }
}

/// Turns the data of an old project (or template) into a project. `base` is the file's folder.
/// Nothing fails: damaged clips are left out and missing files become offline media.
pub fn convert(data: &Value, base: &Path, probe: &Probe) -> (Project, Vec<String>) {
    let mut p = Project::new(1920, 1080, Fps::default(), 0, 0);
    let empty = vec![];
    let list = data.get("clips").and_then(Value::as_array).unwrap_or(&empty);
    let olds: Vec<Old> = list.iter().filter_map(old_clip).collect();
    let mut skipped = list.len() - olds.len();

    let mut known = HashMap::new();
    let mut links: HashMap<i64, LinkId> = HashMap::new();
    let mut placed: Vec<(TrackKind, usize, Clip)> = vec![];
    let mut colours = false;
    let mut first_video: Option<(f64, MediaInfo)> = None;
    for c in &olds {
        let v = c.v;
        let kind = if c.video { TrackKind::Video } else { TrackKind::Audio };
        let text = c.video && v.get("caption").is_some();
        let source = if text && flag(v, "blur", false) {
            let pixels = string(v, "hide", "Blur") != "Blur";
            let style = if pixels { HideStyle::Pixels } else { HideStyle::Blur };
            Source::Hide { style, ellipse: false, color: Color::BLACK }
        } else if text {
            Source::Text(Box::new(text_of(c)))
        } else {
            let Some(id) = media_of(&mut p, &mut known, c, base, probe) else {
                skipped += 1;
                continue;
            };
            if c.video
                && let Some(m) = p.media(id).filter(|m| m.kind == MediaKind::Video && !m.offline)
                && first_video.as_ref().is_none_or(|f| c.start < f.0)
            {
                first_video = Some((c.start, m.info.clone()));
            }
            let stream = if c.video { 0 } else { num(v, "stream", 0.0).clamp(0.0, 63.0) as u32 };
            Source::Media { id, stream }
        };
        let start = secs(c.start);
        let mut clip = Clip::new(ClipId(p.new_id()), source, start, secs(c.start + c.dur) - start);
        clip.offset = secs(c.inp);
        clip.fade_in = secs(num(v, "fade_in", 0.0));
        clip.fade_out = secs(num(v, "fade_out", 0.0));
        clip.fill = flag(v, "fill", false);
        if let Some(old) = v.get("link").and_then(Value::as_i64).filter(|&l| l != 0) {
            clip.link = Some(*links.entry(old).or_insert_with(|| LinkId(p.new_id())));
        }
        match &clip.source {
            Source::Text(_) => transform(&mut clip, v),
            Source::Hide { .. } => {
                let zoom = num(v, "zoom", 1.0);
                clip.props.set(Prop::PosX, Time::ZERO, num(v, "pos_x", 0.0));
                clip.props.set(Prop::PosY, Time::ZERO, num(v, "pos_y", 0.0));
                clip.props.set(Prop::BoxW, Time::ZERO, num(v, "box_w", 30.0) * zoom);
                clip.props.set(Prop::BoxH, Time::ZERO, num(v, "box_h", 20.0) * zoom);
                clip.props.set(Prop::Strength, Time::ZERO, num(v, "strength", 50.0));
            }
            _ => {
                clip.speed = c.speed;
                if c.video {
                    picture(&mut clip, v);
                    colours |= ["bright", "contrast", "satur", "temp"].iter().any(|k| num(v, k, 0.0) != 0.0);
                } else {
                    sound(&mut clip, v);
                }
                clip.trans_in = transition(v, c.video);
            }
        }
        placed.push((kind, c.track, clip));
    }

    // the frame: as stored, else that of the first video
    let first_video = first_video.map(|x| x.1);
    let frame = |i: usize| data.get("frame").and_then(|f| f.get(i)).and_then(Value::as_f64).unwrap_or(0.0);
    let (mut w, mut h) = (frame(0) as u32, frame(1) as u32);
    if w < 16 || h < 16 {
        (w, h) = first_video.as_ref().map_or((0, 0), |i| (i.width, i.height));
    }
    if w < 16 || h < 16 {
        (w, h) = (1920, 1080);
    }
    let mut fps = Fps::from_f64(num(data, "fps", 30.0).clamp(1.0, 240.0));
    // versions 1.8.0 - 1.14.0 stored 30 fps whatever the videos were
    if num(data, "format", 1.0) < 2.0
        && let Some(real) = first_video.as_ref().and_then(|i| i.fps)
    {
        fps = real;
    }

    let count = |kind| placed.iter().filter(|c| c.0 == kind).map(|c| c.1 + 1).max().unwrap_or(0);
    let mut tracks = |key: &str, off: &str, kind| {
        let stored = data.get(key).and_then(Value::as_array);
        let n = stored.map_or(0, Vec::len).min(100).max(count(kind)).max(1);
        (0..n).map(|i| track(&mut p, stored.and_then(|s| s.get(i)), off)).collect::<Vec<_>>()
    };
    let mut video = tracks("vtracks", "hidden", TrackKind::Video);
    let mut audio = tracks("atracks", "muted", TrackKind::Audio);
    for (kind, i, clip) in placed {
        let list = if kind == TrackKind::Video { &mut video } else { &mut audio };
        list[i].clips.push(clip);
    }

    let mut markers = vec![];
    for m in data.get("markers").and_then(Value::as_array).into_iter().flatten() {
        if let Some(t) = m.get(0).and_then(Value::as_f64) {
            let name = m.get(1).and_then(Value::as_str).unwrap_or_default().to_string();
            let id = MarkerId(p.new_id());
            markers.push(Marker {
                id,
                t: secs(t),
                dur: Time::ZERO,
                name,
                note: String::new(),
                label: Default::default(),
            });
        }
    }
    let mark = |i: usize| data.get("marks").and_then(|m| m.get(i)).and_then(Value::as_f64).map(secs);
    let crop: Vec<f64> =
        data.get("crop").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64).collect();
    let crop = match crop[..] {
        [x, y, cw, ch] if cw >= 2.0 && ch >= 2.0 => {
            let whole =
                x < 0.5 && y < 0.5 && (cw - f64::from(w)).abs() < 1.0 && (ch - f64::from(h)).abs() < 1.0;
            (!whole).then_some(Rect { x, y, w: cw, h: ch })
        }
        _ => None,
    };
    let mut size = string(data, "outsize", "").split(['x', '×', '*', ' ']).filter(|s| !s.is_empty());
    let mut side = || size.next().and_then(|s| s.parse::<u32>().ok()).filter(|n| (16..=8192).contains(n));
    let out_size = side().zip(side()).map(|(w, h)| (w / 2 * 2, h / 2 * 2));

    let fixed = flag(data, "fps_fixed", false);
    let seq = p.seq_mut();
    (seq.width, seq.height, seq.fps) = (w, h, fps);
    seq.fps_open = !fixed && first_video.is_none();
    (seq.video, seq.audio, seq.markers) = (video, audio, markers);
    (seq.mark_in, seq.mark_out, seq.crop, seq.out_size) = (mark(0), mark(1), crop, out_size);
    edit::check(&mut p);

    let mut notes = vec![];
    notes.extend(crate::file::missing_note(&p));
    if skipped > 0 {
        notes.push(format!("{skipped} damaged clips were left out."));
    }
    if colours {
        notes.push("Colour adjustments may look slightly different than before.".into());
    }
    if data.get("export").and_then(Value::as_object).is_some_and(|o| !o.is_empty()) {
        notes.push("Export settings were not taken over; pick them again when you export.".into());
    }
    (p, notes)
}
