//! How a clip looks: its name strip, pictures, waveform, volume, keyframes, fades and transitions.
use super::art::{Sound, Supply, Textures};
use super::mouse::{Hit, Part};
use super::view::{Map, Row};
use crate::icons::Icon;
use crate::panels::inspector::ramp::level;
use crate::selection::Edge;
use crate::settings::{self, ClipColor, Thumbs, Wave};
use crate::theme::{self, Theme};
use crate::widgets as w;
use egui::epaint::{Mesh, RectShape};
use egui::text::LayoutJob;
use egui::{Align, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use qedit_core::*;
use qedit_media::Peak;
use std::collections::{HashMap, HashSet};

/// Everything drawing needs to know.
pub(super) struct Cx<'a> {
    pub art: &'a dyn Supply,
    pub t: &'a Theme,
    pub s: &'a settings::Timeline,
    pub p: &'a Project,
    pub m: &'a Map,
    pub facts: &'a Facts,
    pub hover: Option<Hit>,
    /// Clips that are only shown where they would land.
    pub ghosts: &'a [ClipId],
    pub picked: &'a HashSet<ClipId>,
    pub transition: Option<Edge>,
}

/// What has to be looked up among all clips; made once for every change of the project.
#[derive(Default)]
pub(super) struct Facts {
    pub revision: u64,
    /// Sound that isn't in step with its picture any more, by frames.
    pub shifted: HashMap<ClipId, i64>,
}

impl Facts {
    pub fn of(p: &Project, revision: u64) -> Facts {
        let seq = p.seq();
        // when the file would start on the timeline: the same for a picture and its sound
        let origin = |c: &Clip| seq.fps.frame(seq.fps.round(c.start - c.timeline_len(Time::ZERO, c.offset)));
        let mut pictures = HashMap::new();
        for c in seq.video.iter().flat_map(|t| &t.clips) {
            if let (Some(l), Some(m), false) = (c.link, c.media(), c.reversed) {
                pictures.entry((l, m)).or_insert((origin(c), c));
            }
        }
        let mut shifted = HashMap::new();
        for c in seq.audio.iter().flat_map(|t| &t.clips) {
            if let (Some(l), Some(m), false) = (c.link, c.media(), c.reversed)
                && let Some(&(at, picture)) = pictures.get(&(l, m))
                && (picture.speed, &picture.ramp) == (c.speed, &c.ramp)
                && (origin(c) - at).abs() > 1
            {
                shifted.insert(c.id, origin(c) - at);
            }
        }
        Facts { revision, shifted }
    }
}

/// The two parts of a clip: the strip with the name, and what shows its content.
#[derive(Clone, Copy, Debug)]
pub(super) struct Parts {
    pub strip: Rect,
    pub body: Rect,
}

/// On low tracks the strip is all there is.
pub(super) fn parts(r: Rect, names: bool) -> Parts {
    let h = match r.height() {
        h if h < 36.0 => h,
        _ if names => 16.0,
        _ => 0.0,
    };
    let (strip, body) = w::cut_top(r, h);
    Parts { strip, body }
}

const LOUD: f64 = 12.0;
const QUIET: f64 = -48.0;

/// The height of the volume line.
pub(super) fn volume_y(body: Rect, db: f64) -> f32 {
    let f = ((db - QUIET) / (LOUD - QUIET)).clamp(0.0, 1.0) as f32;
    egui::lerp(body.bottom() - 2.0..=body.top() + 2.0, f)
}

/// Decibels for so many points upwards.
pub(super) fn volume_step(body: Rect, up: f32) -> f64 {
    (up / (body.height() - 4.0).max(8.0)) as f64 * (LOUD - QUIET)
}

/// As far down as the line goes nothing is heard.
pub(super) fn audible(db: f64) -> f64 {
    if db <= QUIET + 0.5 { Prop::Gain.meta().min } else { db.min(LOUD) }
}

/// The handle of a fade: where it ends, at the top of the clip's content.
pub(super) fn fade_handle(m: &Map, c: &Clip, r: Rect, body: Rect, start: bool) -> Pos2 {
    let x = if start { m.x(c.start + c.fade_in) } else { m.x(c.end() - c.fade_out) };
    let (lo, hi) = (r.left() + 7.0, r.right() - 7.0);
    pos2(x.clamp(lo, hi.max(lo)), body.top() + 6.0)
}

/// Where a transition is drawn, if the clip has one there.
pub(super) fn transition_rect(m: &Map, row: &Row, c: &Clip, start: bool, names: bool) -> Option<Rect> {
    let t = if start { c.trans_in } else { c.trans_out }?;
    let r = m.clip(row, c);
    let p = parts(r, names);
    let r = if p.body.height() < 10.0 { r } else { p.body };
    let r = if start { r.with_max_x(m.x(c.start + t.dur)) } else { r.with_min_x(m.x(c.end() - t.dur)) };
    (r.width() >= 1.0).then_some(r)
}

/// Keyframes of a sound's volume, as places on its line.
pub(super) fn volume_keys<'a>(m: &'a Map, c: &'a Clip, body: Rect) -> impl Iterator<Item = (Key, Pos2)> + 'a {
    let keys = c.props.0.get(&Prop::Gain).map_or(&[][..], |p| p.keys.as_slice());
    keys.iter().map(move |k| (*k, pos2(m.x(c.timeline_time(k.t)), volume_y(body, k.v))))
}

/// The ground of a track.
pub(super) fn ground(t: &Theme) -> Color32 {
    theme::mix(t.window, t.panel, 0.55)
}

/// The outline of what is selected: the accent, light enough to stand out from blue clips.
pub(super) fn picked(t: &Theme) -> Color32 {
    theme::mix(t.accent, t.text, 0.66)
}

/// The colour of a clip's strip.
pub(super) fn color(cx: &Cx, row: TrackRef, tr: &Track, c: &Clip) -> Color32 {
    let media = cx.p.media_of(c);
    let audio = row.kind == TrackKind::Audio;
    if media.is_some_and(|m| m.offline) || (c.media().is_some() && media.is_none()) {
        return theme::mix(cx.t.error, cx.t.window, 0.52);
    }
    let own = match cx.s.clip_colors {
        ClipColor::Kind => None,
        ClipColor::Label => cx.t.label(c.label),
        ClipColor::Track => {
            use Label::*;
            let by_place = [Blue, Purple, Teal, Orange, Pink, Green, Yellow];
            let i = row.index * 2 + usize::from(audio);
            cx.t.label(if tr.label == None { by_place[i % by_place.len()] } else { tr.label })
        }
    };
    let kind = media.map(|m| m.kind);
    own.map_or_else(|| cx.t.clip(&c.source, kind, audio), |x| theme::mix(x, cx.t.window, 0.36))
}

/// Diagonal lines, for what has no picture of its own and for locked tracks.
pub(super) fn hatch(paint: &Painter, r: Rect, color: Color32, step: f32) {
    let r = r.intersect(paint.clip_rect());
    if !r.is_positive() {
        return;
    }
    let paint = paint.with_clip_rect(r);
    let h = r.height();
    let mut x = ((r.left() - h) / step).floor() * step;
    while x < r.right() {
        paint.line_segment([pos2(x, r.bottom()), pos2(x + h, r.top())], Stroke::new(1.0, color));
        x += step;
    }
}

pub(super) fn diamond(paint: &Painter, at: Pos2, r: f32, fill: Color32, line: Color32) {
    let points = vec![at - vec2(0.0, r), at + vec2(r, 0.0), at + vec2(0.0, r), at - vec2(r, 0.0)];
    paint.add(Shape::convex_polygon(points, fill, Stroke::new(1.0, line)));
}

fn corners(l: bool, r: bool, top: bool, radius: u8) -> CornerRadius {
    let k = |on: bool| if on { radius } else { 0 };
    CornerRadius { nw: k(l && top), ne: k(r && top), sw: k(l), se: k(r) }
}

/// Draws a clip. `heard`: its track is switched on.
pub(super) fn draw(cx: &Cx, paint: &Painter, textures: &mut Textures, row: &Row, tr: &Track, c: &Clip, heard: bool) {
    let (t, m) = (cx.t, cx.m);
    let r = m.clip(row, c);
    let selected = cx.picked.contains(&c.id);
    let ghost = cx.ghosts.contains(&c.id);
    let hover = matches!(cx.hover, Some(Hit::Clip { id, .. }) if id == c.id);
    let on = c.on && heard;
    let mut fill = color(cx, row.track, tr, c);
    if !on {
        fill = theme::mix(theme::mix(fill, t.control, 0.45), ground(t), 0.5);
    }
    if selected {
        fill = theme::mix(fill, t.text, 0.14);
    }
    if r.width() < 4.0 {
        paint.rect_filled(r, 0.0, if selected { picked(t) } else { theme::mix(fill, t.text, 0.08) });
        return;
    }
    let radius = if r.width() < 12.0 { 1 } else { 3 };
    paint.rect_filled(r, CornerRadius::same(radius), fill);
    let p = parts(r, cx.s.clip_names);
    let ink = if on { t.text } else { t.dim.gamma_multiply(0.8) };
    // names stay in view as long as anything of the clip is
    let seen = Rect::from_x_y_ranges(
        r.left().max(m.lanes.left())..=r.right().min(m.lanes.right()),
        r.y_range(),
    );
    let audio = row.track.kind == TrackKind::Audio;
    match &c.source {
        Source::Text(x) => words(cx, paint, r, seen, x, ink),
        _ => {
            // too low for two parts: the content gets it all, with a plate under the name
            let low = p.body.height() < 10.0;
            if audio {
                sound(cx, paint, c, r, p, fill, (on, hover));
            } else {
                picture(cx, paint, textures, c, if low && r.height() >= 20.0 { r } else { p.body }, fill, on);
            }
            let plate = low.then(|| paint.add(egui::Shape::Noop));
            // on low clips the name starts after the transition, which has the whole height there
            let mut seen = seen;
            if p.body.height() < 10.0
                && let Some(over) = transition_rect(m, row, c, true, cx.s.clip_names)
                && over.right() + 30.0 < r.right()
            {
                seen.min.x = seen.min.x.max(over.right());
            }
            let end = strip(cx, paint, c, p, seen, ink, row.track);
            if let Some(plate) = plate.filter(|_| end > seen.left()) {
                let place = Rect::from_x_y_ranges(seen.left()..=end, r.y_range());
                let place = if audio { w::cut_top(place, 17.0).0 } else { place };
                let ground = fill.gamma_multiply(0.9);
                paint.set(plate, egui::Shape::rect_filled(place, CornerRadius::same(radius), ground));
            }
        }
    }
    let content = if p.body.height() < 12.0 { r } else { p.body };
    if !audio && row.height >= 44.0 {
        keyframes(cx, paint, c, content);
    }
    if has_speed_line(c, row.track.kind, content) {
        let on_it = matches!(cx.hover, Some(Hit::Clip { part: Part::Speed | Part::SpeedPoint(_), .. }));
        speed_line(cx, paint, c, content, hover && on_it, hover || selected);
    }
    fades(cx, paint, c, r, content, hover || selected);
    if ghost {
        let line = Stroke::new(1.5, t.accent);
        paint.rect_filled(r, CornerRadius::same(radius), t.accent.gamma_multiply(0.18));
        paint.rect_stroke(r, CornerRadius::same(radius), line, StrokeKind::Inside);
    } else if selected {
        let line = Stroke::new(2.0, picked(t));
        paint.rect_stroke(r, CornerRadius::same(radius), line, StrokeKind::Inside);
    } else if hover {
        let line = Stroke::new(1.0, t.text.gamma_multiply(0.4));
        paint.rect_stroke(r, CornerRadius::same(radius), line, StrokeKind::Inside);
    }
}

/// Titles and captions: their words are all there is to see, so they get the whole clip.
fn words(cx: &Cx, paint: &Painter, r: Rect, seen: Rect, x: &Text, ink: Color32) {
    let mut area = seen.shrink2(vec2(6.0, 3.0));
    if area.width() < 12.0 {
        return;
    }
    if !x.caption && area.width() > 54.0 {
        let place = Rect::from_min_size(pos2(area.left(), area.top()), vec2(12.0, 14.0));
        let place = if r.height() < 36.0 {
            Rect::from_center_size(pos2(place.center().x, r.center().y), place.size())
        } else {
            place
        };
        w::icon_at(paint, Icon::Text, place, ink.gamma_multiply(0.8));
        area.min.x += 17.0;
    }
    let text = x.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = if text.is_empty() { "Empty text".to_owned() } else { text };
    let mut job = LayoutJob::simple(text, theme::small(), ink, area.width());
    // words that are wider than the clip would be broken: then rather one line of it
    let fits = |w: &str| w::text_width(paint, w, theme::small()) <= area.width();
    let whole = x.text.split_whitespace().all(fits);
    job.wrap.max_rows = if whole { ((area.height() + 2.0) / 14.0).floor().max(1.0) as usize } else { 1 };
    // a single line is filled to its end, several break between words
    job.wrap.break_anywhere = job.wrap.max_rows == 1;
    let g = paint.layout_job(job);
    let y = if g.rows.len() < 2 && r.height() < 36.0 {
        w::middle(paint, r, g.size().y)
    } else {
        area.top() - 1.0
    };
    paint.with_clip_rect(paint.clip_rect().intersect(r)).galley(pos2(area.left(), y), g, cx.t.text);
}

/// The name, with small signs before it for what else is special about the clip. Returns where it ends.
fn strip(cx: &Cx, paint: &Painter, c: &Clip, p: Parts, seen: Rect, ink: Color32, track: TrackRef) -> f32 {
    let t = cx.t;
    let mut r = p.strip.intersect(seen.expand2(vec2(0.0, 1.0))).shrink2(vec2(5.0, 0.0));
    if p.strip.height() < 12.0 || r.width() < 10.0 {
        return seen.left();
    }
    if r.height() > 20.0 && track.kind == TrackKind::Audio {
        r = w::cut_top(r, 18.0).0;
    }
    if cx.s.clip_colors != ClipColor::Label
        && let Some(l) = t.label(c.label)
    {
        let dot = Rect::from_center_size(pos2(r.left() + 3.5, r.center().y), vec2(7.0, 7.0));
        paint.rect_filled(dot, 2.0, l);
        r.min.x += 12.0;
    }
    let media = cx.p.media_of(c);
    let mut sign = |text: &str, color: Color32, fill: Color32| {
        let width = w::text_width(paint, text, theme::bold(9.5)) + 7.0;
        if r.width() < width + 26.0 {
            return;
        }
        let place = Rect::from_center_size(pos2(r.left() + width / 2.0, r.center().y), vec2(width, 12.0));
        paint.rect_filled(place, 2.0, fill);
        w::text_in(paint, place, text, theme::bold(9.5), color, Align::Center);
        r.min.x += width + 4.0;
    };
    let dark = t.window.gamma_multiply(0.55);
    let offline = media.is_some_and(|m| m.offline) || (c.media().is_some() && media.is_none());
    if offline {
        sign("Offline", t.on_accent, t.error);
    }
    if let Some(n) = cx.facts.shifted.get(&c.id) {
        sign(&format!("{n:+}"), t.on_accent, t.error);
    }
    if !c.on {
        sign("Off", ink, dark);
    }
    let looks = [Group::Color, Group::Wheels, Group::Detail, Group::Equalizer, Group::Treat];
    if c.effects.iter().any(|e| e.on) || c.clean_voice || c.pitch != 0.0 || looks.iter().any(|g| c.props.any(*g)) {
        sign("fx", ink, dark);
    }
    if !c.plain_speed() {
        let back = if c.reversed { "−" } else { "" };
        let about = if c.ramp.is_empty() { "" } else { "~" };
        sign(&format!("{about}{back}{:.0}%", c.mean_speed() * 100.0), ink, dark);
    }
    let icon = match &c.source {
        Source::Media { .. } => media.filter(|m| m.kind == MediaKind::Image).map(|_| Icon::Image),
        s => Some(crate::drag::clip_icon(s)),
    };
    if let Some(i) = icon.filter(|_| r.width() > 46.0) {
        let place = Rect::from_center_size(pos2(r.left() + 6.0, r.center().y), vec2(12.0, 12.0));
        w::icon_at(paint, i, place, ink.gamma_multiply(0.8));
        r.min.x += 16.0;
    }
    if r.width() > 9.0 {
        let name = cx.p.clip_name(c);
        let end = r.left() + w::text_width(paint, &name, theme::small()) + 5.0;
        w::text_in(paint, r, name, theme::small(), ink, Align::Min);
        return end.min(r.right() + 5.0);
    }
    r.left()
}

/// What a clip on a video track shows below its name.
fn picture(cx: &Cx, paint: &Painter, textures: &mut Textures, c: &Clip, body: Rect, fill: Color32, on: bool) {
    let t = cx.t;
    if body.height() < 10.0 {
        return;
    }
    let round = corners(true, true, !cx.s.clip_names, 3);
    match &c.source {
        Source::Media { .. } => {
            paint.rect_filled(body, round, theme::mix(fill, t.window, 0.3));
            if let Some(m) = cx.p.media_of(c).filter(|m| !m.offline)
                && cx.s.thumbnails != Thumbs::Off
            {
                film(cx, paint, textures, c, m, body, if on { 1.0 } else { 0.25 });
            }
        }
        Source::Solid { color } => {
            let k = if on { 1.0 } else { 0.3 };
            paint.rect_filled(body.shrink(1.0), round, theme::color(*color).gamma_multiply(k));
        }
        Source::Sequence { .. } => {
            paint.rect_filled(body, round, theme::mix(fill, t.window, 0.35));
            // layers on top of each other
            let line = Stroke::new(1.0, fill);
            let n = (body.height() / 7.0) as usize;
            for i in 1..n {
                let y = body.top() + body.height() * i as f32 / n as f32;
                paint.hline(body.shrink2(vec2(1.0, 0.0)).x_range(), y, line);
            }
        }
        _ => {
            paint.rect_filled(body, round, theme::mix(fill, t.window, 0.35));
            hatch(paint, body, theme::mix(fill, t.window, 0.05), 9.0);
        }
    }
}

/// The time between two pictures that are shared by all zoom levels, so that zooming needs few new ones.
pub(super) fn thumb_step(tile: Time, fps: Fps) -> Time {
    const STEPS: [f64; 13] = [600.0, 300.0, 120.0, 60.0, 30.0, 15.0, 8.0, 4.0, 2.0, 1.0, 0.5, 0.25, 0.125];
    let found = STEPS.into_iter().map(Time::from_secs).find(|s| *s <= tile);
    found.unwrap_or(fps.frame_dur())
}

/// Pictures of a video or image side by side. The first one is the clip's first frame.
fn film(cx: &Cx, paint: &Painter, textures: &mut Textures, c: &Clip, media: &Media, body: Rect, alpha: f32) {
    let m = cx.m;
    let (mw, mh) = (media.info.width.max(1) as f32, media.info.height.max(1) as f32);
    let shape = if media.info.width == 0 { 16.0 / 9.0 } else { (mw / mh).clamp(0.3, 4.0) };
    let width = ((body.height() * shape * m.ppp).round() / m.ppp).max(6.0);
    let height = (body.height() * m.ppp).ceil() as u32;
    if body.width() < 8.0 {
        return;
    }
    let covers = m.span(width).scale(c.mean_speed());
    let step = thumb_step(covers, m.fps);
    let still = media.kind == MediaKind::Image;
    let (first, last) = (c.source_time(c.start), c.source_time(c.end() - m.fps.frame_dur()));
    let (low, high) = (first.min(last), first.max(last));
    let time = |x: f32| {
        if still {
            return Time::ZERO;
        }
        // never a frame from before the cut, which may be another scene
        let s = c.source_time(m.time(x));
        let n = Time((s.0 + step.0 - 1).div_euclid(step.0) * step.0);
        if n > high || n < low { s.clamp(low, high) } else { n }
    };
    let mut tile = |x: f32, at: Time| {
        let place = Rect::from_min_max(pos2(x, body.top()), pos2(x + width, body.bottom()));
        let r = place.intersect(body);
        if !r.is_positive() || r.right() < m.lanes.left() || r.left() > m.lanes.right() {
            return;
        }
        let picture = cx.art.thumb(media, at, covers, height);
        let Some(id) = picture.and_then(|p| textures.get(paint.ctx(), &p)) else { return };
        let u = |x: f32| (x - place.left()) / width;
        let uv = Rect::from_min_max(pos2(u(r.left()), 0.0), pos2(u(r.right()), 1.0));
        let ends = (r.left() < body.left() + 1.0, r.right() > body.right() - 1.0);
        let round = corners(ends.0, ends.1, !cx.s.clip_names, 3);
        let tint = Color32::WHITE.gamma_multiply(alpha);
        paint.add(RectShape::filled(r, round, tint).with_texture(id, uv));
    };
    if cx.s.thumbnails == Thumbs::Ends {
        tile(body.left(), time(body.left()));
        if body.width() > width * 2.0 {
            tile(body.right() - width, if still { Time::ZERO } else { last });
        }
        return;
    }
    let from = ((m.lanes.left() - body.left()) / width).floor().max(0.0) as i64;
    let to = ((m.lanes.right().min(body.right()) - body.left()) / width).ceil() as i64;
    for k in from..to {
        let x = body.left() + k as f32 * width;
        tile(x, time(x));
    }
}

/// What a clip on an audio track shows: waveform and volume.
#[allow(clippy::too_many_arguments)]
fn sound(
    cx: &Cx,
    paint: &Painter,
    c: &Clip,
    r: Rect,
    p: Parts,
    fill: Color32,
    (on, hover): (bool, bool),
) {
    let t = cx.t;
    let low = p.body.height() < 12.0;
    let area = if low { r } else { p.body };
    if !low {
        let round = corners(true, true, !cx.s.clip_names, 3);
        paint.rect_filled(area, round, theme::mix(fill, t.window, 0.42));
    }
    if let (Some(m), Source::Media { stream, .. }) = (cx.p.media_of(c), &c.source)
        && cx.s.waveforms != Wave::Off
        && let Some(s) = cx.art.sound(m, *stream)
    {
        let k = if low { 0.45 } else { 0.62 };
        let color = theme::mix(fill, t.text, if on { k } else { k * 0.4 });
        wave(cx, paint, c, area.shrink2(vec2(0.0, 1.0)), s.as_ref(), color);
    }
    if cx.s.beats {
        beats(cx, paint, c, area);
    }
    if !low && r.width() > 12.0 {
        let hot = hover && matches!(cx.hover, Some(Hit::Clip { part: Part::Volume | Part::Key(_), .. }));
        volume(cx, paint, c, area, hot, on);
    }
}

/// A tick for every beat, longer for strong ones and for those that begin a bar. Where there is no room for all of them,
/// only the bars.
fn beats(cx: &Cx, paint: &Painter, c: &Clip, area: Rect) {
    let (Some(b), m) = (edit::known_beats(cx.p, c), cx.m) else { return };
    let apart = (60.0 / b.bpm.max(1.0) / c.mean_speed().max(1e-3) * m.view.zoom) as f32;
    let step = match apart {
        a if a >= 6.0 => 1,
        a if a * 4.0 >= 6.0 => 4,
        _ => return,
    };
    let color = cx.t.text;
    for (i, beat) in b.beats.iter().enumerate().filter(|(i, _)| b.place(*i) % step == 0) {
        let t = c.timeline_time(beat.t);
        let x = m.x(t);
        if !c.covers(t) || x < m.lanes.left() - 1.0 || x > m.lanes.right() + 1.0 {
            continue;
        }
        let long = if b.strong(i) && step == 1 { 0.42 } else { 0.2 };
        let h = (area.height() * long).clamp(3.0, 18.0);
        let x = (x * m.ppp).round() / m.ppp + 0.5 / m.ppp;
        let stroke = egui::Stroke::new(1.0, color.gamma_multiply(if long > 0.3 { 0.9 } else { 0.5 }));
        paint.vline(x, area.top()..=area.top() + h, stroke);
    }
}

/// One column for every pixel: the peak, and the average in a stronger tone.
fn wave(cx: &Cx, paint: &Painter, c: &Clip, area: Rect, s: &dyn Sound, color: Color32) {
    let m = cx.m;
    let px = m.px();
    let (from, to) = (area.left().max(m.lanes.left()), area.right().min(m.lanes.right()));
    let n = ((to - from) * m.ppp).round() as i64;
    if n < 1 || area.height() < 4.0 {
        return;
    }
    let mirrored = cx.s.waveforms == Wave::Mirrored;
    let (base, room) = if mirrored {
        (area.center().y, area.height() / 2.0)
    } else {
        (area.bottom(), area.height() - 1.0)
    };
    let steady = !c.props.animated(Prop::Gain);
    let db = |t: Time| 10f64.powf(c.get(Prop::Gain, t) / 20.0) as f32;
    let whole = db(c.start);
    let fade = |t: Time| {
        let part = |a: Time, d: Time| if d > Time::ZERO { (a.0 as f32 / d.0 as f32).clamp(0.0, 1.0) } else { 1.0 };
        part(t - c.start, c.fade_in) * part(c.end() - t, c.fade_out)
    };
    let (soft, hot) = (color.gamma_multiply(0.5), cx.t.error);
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(n as usize * 8);
    mesh.reserve_triangles(n as usize * 4);
    let mut peaks = vec![Peak::default(); n as usize];
    if c.ramp.is_empty() {
        let step = px as f64 / m.view.zoom * c.speed * if c.reversed { -1.0 } else { 1.0 };
        s.columns(c.source_time(m.time(from)).secs(), step, &mut peaks);
    } else {
        // the speed changes: short pieces, each with its own
        let at = |i: usize| c.source_time(m.time(from + i as f32 * px)).secs();
        for (k, part) in peaks.chunks_mut(8).enumerate() {
            let (a, b) = (at(k * 8), at(k * 8 + part.len()));
            s.columns(a, (b - a) / part.len() as f64, part);
        }
    }
    for (i, p) in peaks.iter().enumerate() {
        let x = from + i as f32 * px;
        let at = m.time(x + px);
        let gain = if steady { whole } else { db(at) } * fade(at);
        // a little curve, so that quiet speech can be seen too
        let h = |v: f32| ((v * gain).clamp(0.0, 1.0).powf(0.72) * room).max(0.5);
        let (up, down) = if mirrored { (h(p.max), h(-p.min)) } else { (h(p.max.max(-p.min)), 0.0) };
        let rms = h(p.rms);
        let loud = p.max.max(-p.min) * gain >= 1.0;
        let mut bar = |up: f32, down: f32, color: Color32| {
            mesh.add_colored_rect(Rect::from_min_max(pos2(x, base - up), pos2(x + px, base + down)), color);
        };
        bar(up, down, if loud { hot } else { soft });
        bar(rms.min(up), rms.min(down), color);
    }
    paint.add(Shape::mesh(mesh));
}

/// The line of a sound's volume, with its keyframes.
fn volume(cx: &Cx, paint: &Painter, c: &Clip, body: Rect, hot: bool, on: bool) {
    let (t, m) = (cx.t, cx.m);
    let alpha = if hot { 1.0 } else if on { 0.62 } else { 0.25 };
    let line = Stroke::new(if hot { 1.5 } else { 1.0 }, t.text.gamma_multiply(alpha));
    let (from, to) = (body.left().max(m.lanes.left()), body.right().min(m.lanes.right()));
    if to <= from {
        return;
    }
    if !c.props.animated(Prop::Gain) {
        paint.hline(from..=to, volume_y(body, c.get(Prop::Gain, c.start)), line);
        return;
    }
    let n = ((to - from) / 3.0).ceil().max(1.0) as i32;
    let point = |i: i32| {
        let x = egui::lerp(from..=to, i as f32 / n as f32);
        pos2(x, volume_y(body, c.get(Prop::Gain, m.time(x))))
    };
    paint.add(Shape::line((0..=n).map(point).collect(), line));
    for (_, at) in volume_keys(m, c, body).filter(|k| body.x_range().contains(k.1.x)) {
        diamond(paint, at, 4.0, t.text, t.window);
    }
}

/// The place of a speed on a clip's body.
pub(super) fn speed_y(body: Rect, speed: f64) -> f32 {
    egui::lerp(body.bottom() - 4.0..=body.top() + 4.0, level(speed))
}

/// Whether a clip shows its speed curve: only those that have one, and pictures rather than their sound.
pub(super) fn has_speed_line(c: &Clip, kind: TrackKind, body: Rect) -> bool {
    kind == TrackKind::Video && !c.ramp.is_empty() && body.height() >= 22.0 && body.width() > 12.0
}

/// The points of the speed curve that lie within the clip, with their numbers.
/// None while they would lie on top of each other: zoomed in, or in the inspector, they can be taken hold of.
pub(super) fn speed_points<'a>(m: &'a Map, c: &'a Clip, body: Rect) -> impl Iterator<Item = (usize, Pos2)> + 'a {
    let within = move |k: &(usize, &SpeedPoint)| (c.offset..=c.source_end()).contains(&k.1.at);
    let place = move |k: &SpeedPoint| pos2(m.x(c.timeline_time(k.at)), speed_y(body, k.speed * c.speed));
    let shown = c.ramp.iter().enumerate().filter(within);
    let (n, long) = (shown.clone().count(), body.width());
    shown.filter(move |_| n < 2 || long / n as f32 >= 13.0).map(move |(i, k)| (i, place(k)))
}

/// How fast the clip goes where, as a line over its pictures.
fn speed_line(cx: &Cx, paint: &Painter, c: &Clip, body: Rect, hot: bool, handles: bool) {
    let (t, m) = (cx.t, cx.m);
    let (from, to) = (body.left().max(m.lanes.left()), body.right().min(m.lanes.right()));
    if to <= from {
        return;
    }
    let normal = speed_y(body, 1.0);
    paint.hline(from..=to, normal, Stroke::new(1.0, t.text.gamma_multiply(0.22)));
    let n = ((to - from) / 2.0).ceil().max(1.0) as i32;
    let warp = c.warp();
    let point = |i: i32| {
        let x = egui::lerp(from..=to, i as f32 / n as f32);
        pos2(x, speed_y(body, warp.speed(c.source_time(m.time(x)).0 as f64)))
    };
    let line: Vec<Pos2> = (0..=n).map(point).collect();
    // dark below it, so that it can be seen on every picture
    paint.add(Shape::line(line.clone(), Stroke::new(if hot { 4.5 } else { 3.5 }, t.window.gamma_multiply(0.65))));
    paint.add(Shape::line(line, Stroke::new(if hot { 2.25 } else { 1.5 }, t.text)));
    for (_, at) in speed_points(m, c, body).filter(|k| handles && body.x_range().contains(k.1.x)) {
        paint.circle(at, 4.0, t.text, Stroke::new(1.5, t.window));
    }
}

/// Small diamonds along the bottom for everything that changes over time.
fn keyframes(cx: &Cx, paint: &Painter, c: &Clip, body: Rect) {
    let props = c.props.0.values().flat_map(|p| &p.keys);
    let effects = c.effects.iter().flat_map(|e| &e.params).flat_map(|p| &p.keys);
    let mut last = f32::MIN;
    let mut places: Vec<f32> = {
        let masks = c.masks.iter().flat_map(|m| m.key_times());
        props.chain(effects).map(|k| k.t).chain(masks).map(|t| cx.m.x(c.timeline_time(t))).collect()
    };
    places.sort_by(f32::total_cmp);
    for x in places {
        if x - last >= 1.0 && body.x_range().contains(x) {
            diamond(paint, pos2(x, body.bottom() - 6.0), 3.5, cx.t.text, cx.t.window);
            last = x;
        }
    }
}

/// Fades darken what they take away; their handles appear under the mouse.
fn fades(cx: &Cx, paint: &Painter, c: &Clip, r: Rect, body: Rect, handles: bool) {
    let (t, m) = (cx.t, cx.m);
    for start in [true, false] {
        let (d, edge) = if start { (c.fade_in, r.left()) } else { (c.fade_out, r.right()) };
        if d > Time::ZERO && r.width() > 6.0 {
            let inner = if start { m.x(c.start + d) } else { m.x(c.end() - d) };
            let (top, low) = (pos2(inner, body.top()), pos2(edge, body.bottom()));
            let shade = vec![pos2(edge, body.top()), top, low];
            paint.add(Shape::convex_polygon(shade, t.window.gamma_multiply(0.6), Stroke::NONE));
            paint.line_segment([low, top], Stroke::new(1.0, t.text.gamma_multiply(0.75)));
        }
        let taken = if start { c.trans_in.is_some() } else { c.trans_out.is_some() };
        if handles && !taken && has_handles(r, body) {
            let part = if start { Part::FadeIn } else { Part::FadeOut };
            let hot = matches!(cx.hover, Some(Hit::Clip { id, part: p, .. }) if id == c.id && p == part);
            let at = fade_handle(m, c, r, body, start);
            let fill = if hot { t.accent } else { t.text };
            paint.circle(at, if hot { 5.0 } else { 3.5 }, fill, Stroke::new(1.0, t.window));
        }
    }
}

/// Whether there is room for the handles of fades.
pub(super) fn has_handles(r: Rect, body: Rect) -> bool {
    r.width() >= 40.0 && body.height() >= 16.0
}

/// A transition: the new picture grows over the old one from left to right.
pub(super) fn transition(cx: &Cx, paint: &Painter, r: Rect, clip: ClipId, start: bool, kind: TransitionKind) {
    let t = cx.t;
    let edge = Edge { clip, start };
    let hover = matches!(cx.hover, Some(Hit::Transition { edge: e, .. }) if e == edge);
    let selected = cx.transition == Some(edge);
    let round = CornerRadius::same(if r.width() > 8.0 { 2 } else { 0 });
    paint.rect_filled(r, round, t.window.gamma_multiply(0.5));
    let grows = if start {
        [r.left_bottom(), r.right_top(), r.right_bottom()]
    } else {
        [r.left_bottom(), r.left_top(), r.right_bottom()]
    };
    let light = t.text.gamma_multiply(if hover || selected { 0.36 } else { 0.24 });
    paint.add(Shape::convex_polygon(grows.to_vec(), light, Stroke::NONE));
    let line = match (selected, hover) {
        (true, _) => Stroke::new(2.0, picked(t)),
        (_, true) => Stroke::new(1.0, t.text),
        _ => Stroke::new(1.0, t.text.gamma_multiply(0.55)),
    };
    paint.rect_stroke(r, round, line, StrokeKind::Inside);
    if r.height() < 18.0 || r.width() < 20.0 {
        return;
    }
    let name = kind.name();
    let width = w::text_width(paint, name, theme::small()) + 22.0;
    if r.width() > width + 10.0 {
        let place = Rect::from_center_size(r.center(), vec2(width, 16.0));
        paint.rect_filled(place.expand2(vec2(3.0, 0.0)), 3.0, t.window.gamma_multiply(0.75));
        let (icon, text) = w::cut_left(place, 16.0);
        w::icon_at(paint, Icon::Transition, Rect::from_center_size(icon.center(), vec2(12.0, 12.0)), t.text);
        w::text_in(paint, text.translate(vec2(3.0, 0.0)), name, theme::small(), t.text, Align::Min);
    } else {
        let place = Rect::from_center_size(r.center(), vec2(18.0, 18.0));
        paint.rect_filled(place, 3.0, t.window.gamma_multiply(0.75));
        w::icon_at(paint, Icon::Transition, Rect::from_center_size(r.center(), vec2(14.0, 14.0)), t.text);
    }
}
