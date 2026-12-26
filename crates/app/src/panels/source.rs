//! Source: one media file on its own, to choose the part that goes onto the timeline. It has its own playhead and its own
//! engine; the marks are kept with the media.
use super::viewer::{self, bar, view::View};
use crate::commands::{self, Cmd};
use crate::drag::{self, Drag, Part};
use crate::icons::Icon;
use crate::panels::{Action, Panel, timeline};
use crate::playback::Screen;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn, MenuItem};
use crate::App;
use egui::{Align, Color32, Context, Key, Mesh, Modifiers, Rect, Sense, Shape, Ui, pos2, vec2};
use qedit_core::edit::{self, Place};
use qedit_core::{ClipId, Fps, Media, MediaId, MediaKind, Project, Source, Time, TrackRef};
use qedit_engine::Engine;
use qedit_media::Peak;
use qedit_render::Gpu;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// How many files the list of the last ones has.
const RECENT: usize = 12;

/// The file that is open here.
struct Open {
    id: MediaId,
    /// The media without its marks, and a project with only that.
    media: Media,
    project: Arc<Project>,
    at: Time,
    playing: bool,
}

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(skip)]
    open: Option<Open>,
    #[serde(skip)]
    recent: Vec<MediaId>,
    #[serde(skip)]
    engine: Option<Engine>,
    /// The file the engine shows.
    #[serde(skip)]
    known: Option<MediaId>,
    #[serde(skip)]
    failed: bool,
    #[serde(skip)]
    screen: Screen,
    #[serde(skip)]
    volume: (f32, bool),
    #[serde(skip)]
    options: Option<qedit_engine::Options>,
    /// The pass of egui in which it was drawn last.
    #[serde(skip)]
    drawn: u64,
    /// The project these files are of, by App::opened.
    #[serde(skip)]
    project: u64,
}

/// A project that shows one file from its beginning to its end.
fn alone(m: &Media, still: Time) -> Project {
    let size = |v: u32, or: u32| if v > 0 { v } else { or };
    let fps = m.info.fps.unwrap_or(Fps::new(30, 1));
    let mut p = Project::new(size(m.info.width, 1920), size(m.info.height, 1080), fps, 1, 1);
    p.seq_mut().fps_open = false;
    p.last_id = p.last_id.max(m.id.0);
    p.media.push(m.clone());
    edit::add_media(&mut p, &[m.id], Time::ZERO, None, Place::Append, still);
    p
}

/// Opens a file here, at a certain time if one is given.
pub fn open(app: &mut App, id: MediaId, at: Option<Time>) {
    let known = app.ui.source.open.as_ref().is_some_and(|o| o.id == id);
    if known {
        if let Some(at) = at {
            seek(app, at);
        }
    } else if let Some(m) = app.ed.project().media(id).cloned() {
        pause(app);
        let still = Time::from_secs(app.settings.editing.still);
        let media = Media { mark_in: None, mark_out: None, ..m };
        let project = Arc::new(alone(&media, still));
        let st = &mut app.ui.source;
        st.open = Some(Open { id, media, project, at: at.unwrap_or(Time::ZERO), playing: false });
        st.recent.retain(|r| *r != id);
        st.recent.insert(0, id);
        st.recent.truncate(RECENT);
        st.project = app.opened;
    }
    app.dock.show_panel(Panel::Source);
    app.focus = Panel::Source;
}

/// The file that the buttons are about: the open one, else the one selected in the media panel.
fn chosen(app: &App) -> Option<MediaId> {
    app.start.is_none().then_some(())?;
    let open = app.ui.source.open.as_ref().map(|o| o.id);
    open.or_else(|| app.sel.media.lead()).filter(|id| app.ed.project().media(*id).is_some())
}

/// Follows changes of the media, and closes it when it is gone. Call once per frame.
pub(crate) fn tick(app: &mut App, ctx: &Context) {
    if app.ui.source.project != app.opened {
        let st = &mut app.ui.source;
        (st.open, st.engine, st.project) = (None, None, app.opened);
        st.recent.clear();
    }
    let Some(o) = &app.ui.source.open else { return };
    let Some(m) = app.ed.project().media(o.id) else {
        app.ui.source.open = None;
        app.ui.source.engine = None;
        return;
    };
    let same = Media { mark_in: None, mark_out: None, ..m.clone() };
    if same != o.media {
        let project = Arc::new(alone(&same, Time::from_secs(app.settings.editing.still)));
        let st = &mut app.ui.source;
        if let Some(e) = &st.engine {
            e.set_project(project.clone());
        }
        if let Some(o) = &mut st.open {
            (o.media, o.project) = (same, project);
        }
    }
    let st = &app.ui.source;
    let hidden = st.drawn + 2 < ctx.cumulative_pass_nr();
    if st.open.as_ref().is_some_and(|o| o.playing) && (hidden || app.transport.playing()) {
        pause(app);
    }
    let st = &mut app.ui.source;
    if let (Some(e), Some(o)) = (&st.engine, &mut st.open)
        && o.playing
    {
        o.at = o.project.seq().fps.floor(e.position());
        o.playing = e.playing();
    }
}

/// The engine, made when it is needed first and told what has changed.
fn sync(app: &mut App) {
    let options = {
        let mut o = app.engine_options();
        o.cache = o.cache.min(512 << 20);
        o
    };
    if app.ui.source.engine.is_none() && !app.ui.source.failed && app.gpu.is_some() {
        let (sound, ctx) = (app.sound_output(), app.ctx.clone());
        let Some((gpu, o)) = app.gpu.as_ref().zip(app.ui.source.open.as_ref()) else { return };
        let gpu = Gpu::new(gpu.device.clone(), gpu.queue.clone());
        let made = sound.and_then(|s| Engine::new(&gpu, o.project.clone(), s, options, move || ctx.request_repaint()));
        let st = &mut app.ui.source;
        match made {
            Ok(e) => {
                (st.engine, st.volume, st.options) = (Some(e), (1.0, false), Some(options));
                st.known = st.open.as_ref().map(|o| o.id);
            }
            Err(e) => {
                log::error!("source engine: {e:#}");
                st.failed = true;
            }
        }
    }
    let volume = super::mixer::monitor(app);
    let st = &mut app.ui.source;
    let (Some(e), Some(o)) = (&st.engine, &st.open) else { return };
    if st.volume != volume {
        st.volume = volume;
        e.set_volume(volume.0, volume.1);
    }
    if st.options != Some(options) {
        st.options = Some(options);
        e.set_options(options);
    }
    if st.known != Some(o.id) {
        e.open_project(o.project.clone());
        st.known = Some(o.id);
    }
    if !o.playing {
        e.seek(o.at);
    }
}

pub(super) fn pause(app: &mut App) {
    let st = &mut app.ui.source;
    if let (Some(e), Some(o)) = (&st.engine, &mut st.open)
        && std::mem::replace(&mut o.playing, false)
    {
        e.pause();
        o.at = o.project.seq().fps.floor(e.position());
    }
}

fn play(app: &mut App, rate: f64) {
    app.pause();
    let Some((_, m)) = opened(app) else { return };
    let (from, to) = (m.mark_in, m.mark_out);
    sync(app);
    let st = &mut app.ui.source;
    let (Some(e), Some(o)) = (&st.engine, &mut st.open) else { return };
    let end = o.project.seq().end();
    if rate > 0.0 && o.at + o.project.seq().fps.time(1) >= to.unwrap_or(end).min(end) {
        o.at = from.unwrap_or(Time::ZERO);
        e.seek(o.at);
    }
    // from within the marked part only up to its end
    let until = to.filter(|t| rate > 0.0 && o.at < *t && from.is_none_or(|f| o.at >= f));
    e.play(rate, until);
    o.playing = true;
}

fn seek(app: &mut App, t: Time) {
    let scrub = app.settings.playback.scrub_sound;
    let st = &mut app.ui.source;
    let Some(o) = &mut st.open else { return };
    let s = o.project.seq();
    let last = (s.end() - s.fps.time(1)).max(Time::ZERO);
    let t = s.fps.floor(t.clamp(Time::ZERO, last));
    if t == o.at {
        return;
    }
    o.at = t;
    if let Some(e) = &st.engine {
        e.seek(t);
        if scrub && !o.playing {
            e.scrub_sound(t);
        }
    }
}

/// The open file: its playhead, and the media as it is in the project now.
fn opened(app: &App) -> Option<(Time, Media)> {
    let o = app.ui.source.open.as_ref()?;
    Some((o.at, app.ed.project().media(o.id)?.clone()))
}

/// Where the playhead of the source is; None if nothing is open.
pub fn playhead(app: &App) -> Option<Time> {
    app.ui.source.open.as_ref().map(|o| o.at)
}

fn frames(app: &App, n: i64) -> Time {
    app.ui.source.open.as_ref().map_or(Time::ZERO, |o| o.project.seq().fps.time(n))
}

fn mark(app: &mut App, start: bool) {
    let Some((at, m)) = opened(app) else { return };
    let out = at + frames(app, 1);
    app.ed.edit(if start { "Mark in" } else { "Mark out" }, |p| {
        let Some(m) = p.media_mut(m.id) else { return };
        if start {
            (m.mark_in, m.mark_out) = (Some(at), m.mark_out.filter(|o| *o > at));
        } else {
            (m.mark_in, m.mark_out) = (m.mark_in.filter(|i| *i < out), Some(out));
        }
    });
}

/// Commands for playing and marking mean this panel while it is the active one. True if `id` was carried out here.
pub(crate) fn instead(app: &mut App, id: &str) -> bool {
    if app.focus != Panel::Source || app.ui.viewer.cinema.on || app.start.is_some() {
        return false;
    }
    let Some((at, m)) = opened(app) else { return false };
    let playing = app.ui.source.open.as_ref().is_some_and(|o| o.playing);
    let rate = app.ui.source.engine.as_ref().map_or(1.0, Engine::rate);
    let shuttle = |dir: f64| match if playing { rate * dir } else { 0.0 } {
        r if r >= 1.0 => (r * 2.0).min(8.0) * dir,
        r if r < -1.0 => r / 2.0 * dir,
        _ => dir,
    };
    let (second, far) = (Time::from_secs(1.0), Time::from_secs(1e6)); // seek() stops at the end
    let to = match id {
        "play" => {
            if playing {
                pause(app);
            } else {
                play(app, 1.0);
            }
            return true;
        }
        "play-faster" => {
            play(app, shuttle(1.0));
            return true;
        }
        "play-back" => {
            play(app, shuttle(-1.0));
            return true;
        }
        "stop" => {
            pause(app);
            return true;
        }
        "mark-in" | "mark-out" => {
            mark(app, id == "mark-in");
            return true;
        }
        "mark-clear" => {
            app.ed.edit("Clear marks", |p| {
                if let Some(m) = p.media_mut(m.id) {
                    (m.mark_in, m.mark_out) = (None, None);
                }
            });
            return true;
        }
        "frame-back" | "second-back" => at - frames(app, 1),
        "frame-forward" | "second-forward" => at + frames(app, 1),
        "seconds-back" => at - second,
        "seconds-forward" => at + second,
        "go-start" => Time::ZERO,
        "go-end" => far,
        "previous-cut" => {
            let marks = [m.mark_out.map(|o| o - frames(app, 1)), m.mark_in];
            marks.into_iter().flatten().find(|t| *t < at).unwrap_or(Time::ZERO)
        }
        "next-cut" => {
            let marks = [m.mark_in, m.mark_out.map(|o| o - frames(app, 1))];
            marks.into_iter().flatten().find(|t| *t > at).unwrap_or(far)
        }
        _ => return false,
    };
    seek(app, to);
    true
}

/// Comma and period put the marked part onto the timeline while this panel is the active one, as in other editors; anywhere
/// else they step by a frame.
pub(crate) fn keys(app: &mut App, ctx: &Context) {
    if app.focus != Panel::Source || app.ui.source.open.is_none() || ctx.egui_wants_keyboard_input() {
        return;
    }
    let hit = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    for (key, id) in [(Key::Comma, "source-insert"), (Key::Period, "source-overwrite")] {
        if hit(key) {
            app.run(id);
        }
    }
}

// ---------------------------------------------------------------- onto the timeline

/// The lowest number of a track above every picture shown from `at` on where the picture and the sounds of `m` have room.
fn above(p: &Project, m: &Media, at: Time, len: Time) -> TrackRef {
    let s = p.seq();
    let end = at + len;
    let busy = |t: &qedit_core::Track| t.lock || t.clips.iter().any(|c| c.start < end && c.end() > at);
    let shown = |t: &qedit_core::Track| {
        let caption = |c: &qedit_core::Clip| matches!(c.source, Source::Text(_));
        t.clips.iter().any(|c| c.start < end && c.end() > at && !caption(c))
    };
    let from = s.video.iter().rposition(shown).map_or(0, |i| i + 1);
    let sounds = m.info.audio.len();
    let free = |n: &usize| {
        s.video.get(*n).is_none_or(|t| !busy(t)) && (*n..n + sounds).all(|a| s.audio.get(a).is_none_or(|t| !busy(t)))
    };
    TrackRef::video((from..).find(free).unwrap_or(from))
}

/// How the marked part gets onto the timeline.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Insert,
    Overwrite,
    Append,
    OnTop,
}

fn put(app: &mut App, how: How) {
    let Some(id) = chosen(app) else { return };
    let Some(m) = app.ed.project().media(id).cloned() else { return };
    pause(app);
    let at = app.playhead;
    let (place, track) = match how {
        How::Insert => (Place::Insert, None),
        How::Overwrite => (Place::Overwrite, None),
        How::Append => (Place::Append, None),
        How::OnTop => {
            let dur = if m.kind == MediaKind::Image { Time::from_secs(app.settings.editing.still) } else { m.info.dur };
            let len = m.mark_out.unwrap_or(dur) - m.mark_in.unwrap_or(Time::ZERO);
            (Place::Overwrite, Some(above(app.ed.project(), &m, at, len)))
        }
    };
    timeline::add_media(app, &[id], Part::Both, at, track, place);
}

fn replaceable(app: &App) -> Vec<ClipId> {
    let s = app.ed.project().seq();
    let media = |id: &ClipId| s.clip(*id).is_some_and(|c| matches!(c.source, Source::Media { .. }));
    app.sel.clips.iter().filter(media).collect()
}

fn replace(app: &mut App) {
    let (Some(id), ids) = (chosen(app), replaceable(app)) else { return };
    pause(app);
    let from = app.ed.project().media(id).and_then(|m| m.mark_in);
    app.ed.edit("Replace clip", |p| {
        edit::replace_media(p, &ids, id);
        if let Some(from) = from {
            for c in ids.iter().filter_map(|c| p.seq_mut().clip_mut(*c).map(|c| c.id)).collect::<Vec<_>>() {
                if let Some(c) = p.seq_mut().clip_mut(c) {
                    c.offset = from;
                }
            }
            edit::check(p);
        }
    });
}

// ---------------------------------------------------------------- the panel

/// The sound of the file over the whole width.
fn wave(app: &App, ui: &Ui, m: &Media, rect: Rect, len: Time, color: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let line = rect.shrink2(vec2(10.0, 0.0));
    let n = (line.width() * ppp).round().max(0.0) as usize;
    let Some(peaks) = app.art.peaks(m, 0).filter(|_| n > 0 && rect.height() > 6.0) else { return };
    let mut all = vec![Peak::default(); n];
    peaks.columns(0, 0.0, len.secs() / n as f64, &mut all);
    let (y, room) = (rect.center().y, rect.height() / 2.0 - 1.0);
    // a little curve, so that quiet speech can be seen too
    // and as high as there is room: this is for finding places, not for judging loudness
    let top = all.iter().fold(0.05f32, |a, p| a.max(p.max).max(-p.min));
    let h = |v: f32| ((v / top).clamp(0.0, 1.0).powf(0.72) * room).max(0.5);
    let mut mesh = Mesh::default();
    for (i, p) in all.iter().enumerate() {
        let x = line.left() + i as f32 / ppp;
        let mut bar = |up: f32, down: f32, c| {
            mesh.add_colored_rect(Rect::from_min_max(pos2(x, y - up), pos2(x + 1.0 / ppp, y + down)), c);
        };
        bar(h(p.max), h(-p.min), color.gamma_multiply(0.5));
        bar(h(p.rms).min(h(p.max)), h(p.rms).min(h(-p.min)), color);
    }
    ui.painter().add(Shape::mesh(mesh));
}

fn picture(app: &mut App, ui: &mut Ui, area: Rect, m: &Media) {
    let t = theme(ui);
    ui.painter().rect_filled(area, 0.0, theme::VIEWER);
    let r = ui.interact(area, ui.scope_id().with("source picture"), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Source picture"));
    drag::source(ui, &r, || Drag::Media { ids: vec![m.id], part: Part::Both });
    commands::context(&r, app, MENU);
    if m.kind == MediaKind::Audio {
        let high = area.height().min(220.0) * 0.7;
        let rect = Rect::from_center_size(area.center(), vec2(area.width(), high));
        wave(app, ui, m, rect, m.info.dur, t.clip(&Source::Media { id: m.id, stream: 0 }, Some(MediaKind::Audio), true));
        return;
    }
    let size = (m.info.width.max(1) as f64, m.info.height.max(1) as f64);
    let view = View::new(area, size, ui.ctx().pixels_per_point(), None, (0.0, 0.0));
    ui.painter().with_clip_rect(area).rect_filled(view.rect(), 0.0, Color32::BLACK);
    let st = &mut app.ui.source;
    if let (Some(gpu), Some(e)) = (&app.gpu, &st.engine)
        && let Some((id, p)) = st.screen.show(gpu, e, view.wanted().1, None, false)
    {
        viewer::draw_picture(ui.painter(), id, &p, &view);
    }
    if m.offline {
        viewer::offline(app, ui, view.rect(), &m.name);
    }
    if r.hovered() && !r.dragged() && area.width() > 260.0 && !m.offline {
        let (p, text) = (ui.painter(), "Drag it onto the timeline");
        let width = w::text_width(p, text, theme::small()) + 16.0;
        let tag = Rect::from_min_size(area.min + vec2(8.0, 8.0), vec2(width, 20.0));
        p.rect_filled(tag, theme::RADIUS, Color32::from_black_alpha(170));
        w::text_in(p, tag, text, theme::small(), t.text, Align::Center);
    }
}

fn buttons(app: &mut App, ui: &mut Ui, rect: Rect, m: &Media, at: Time, len: Time) {
    let (t, fps) = (theme(ui), app.ui.source.open.as_ref().map_or(app.fps(), |o| o.project.seq().fps));
    let text = |app: &App, x: Time| timeline::time_text(app.settings.look.timecode, fps, x);
    let mid = 5.0 * 29.0 + 6.0;
    let from = (rect.center().x - mid / 2.0).max(rect.left() + 104.0).round();
    let left = Rect::from_min_max(rect.min + vec2(6.0, 0.0), pos2(from - 4.0, rect.bottom()));
    let right = Rect::from_min_max(pos2(from + mid + 4.0, rect.top()), rect.max - vec2(6.0, 0.0));
    w::at(ui, left, |ui| {
        ui.horizontal_centered(|ui| {
            if let Some(typed) = bar::time_field(ui, "Source playhead", &text(app, at), 92.0) {
                match bar::position(&typed, fps, at) {
                    Some(to) => seek(app, to),
                    None if typed.trim().is_empty() => {}
                    None => app.toasts.warn(format!("\"{}\" is no time. Try 1:20, 90, +15 or -2s.", typed.trim())),
                }
            }
            if left.width() > 196.0 {
                let marked = m.mark_out.unwrap_or(len) - m.mark_in.unwrap_or(Time::ZERO);
                let r = ui.available_rect_before_wrap().shrink2(vec2(4.0, 0.0));
                w::text_in(ui.painter(), r, text(app, marked), theme::body(), t.faint, Align::Min);
            }
        });
    });
    w::at(ui, Rect::from_min_size(pos2(from, rect.top()), vec2(mid, rect.height())), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let playing = app.ui.source.open.as_ref().is_some_and(|o| o.playing);
            for (id, icon, name) in [
                ("go-start", Icon::JumpStart, "To the start"),
                ("frame-back", Icon::StepBack, "One frame back"),
                ("play", Icon::Play, ""),
                ("frame-forward", Icon::StepForward, "One frame on"),
                ("go-end", Icon::JumpEnd, "To the end"),
            ] {
                let clicked = if id == "play" {
                    let keys = app.keys.label("play").to_owned();
                    bar::play_button(ui, playing, &keys)
                } else {
                    IconBtn::new(icon, name).show(ui).clicked()
                };
                if clicked {
                    app.focus = Panel::Source;
                    instead(app, id);
                }
            }
        });
    });
    w::at(ui, right, |ui| {
        w::right(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let mut room = right.width();
            let mut fits = |w: f32| {
                room -= w;
                room >= 0.0
            };
            for (id, icon, name) in [
                ("mark-clear", Icon::MarkClear, "Clear marks"),
                ("mark-out", Icon::MarkOut, "Mark out"),
                ("mark-in", Icon::MarkIn, "Mark in"),
            ] {
                let on = id != "mark-clear" || m.mark_in.is_some() || m.mark_out.is_some();
                let keys = app.keys.label(id).to_owned();
                if fits(29.0) && IconBtn::new(icon, name).keys(&keys).enabled(on).show(ui).clicked() {
                    app.focus = Panel::Source;
                    instead(app, id);
                }
            }
            if fits(29.0) {
                bar::volume(app, ui, false);
            }
        });
    });
}

/// The row with everything that brings the marked part onto the timeline.
fn onto(app: &mut App, ui: &mut Ui, m: &Media, wide: bool) {
    ui.spacing_mut().item_spacing.x = 3.0;
    let sound = !m.info.audio.is_empty() && m.kind == MediaKind::Video;
    if sound {
        for (icon, name, part) in [
            (Icon::Film, "Drag only the picture", Part::Picture),
            (Icon::Waveform, "Drag only the sound", Part::Sound),
        ] {
            let (rect, r) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let t = theme(ui);
            ui.painter().rect_filled(rect, theme::RADIUS, w::react(ui, &r, t.panel, t.control, t.pressed));
            w::icon_at(ui.painter(), icon, Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), t.dim);
            drag::source(ui, &r, || Drag::Media { ids: vec![m.id], part });
            let r = w::tip(r, name, "", "Onto a track of the timeline. A click puts it at the playhead.");
            if r.on_hover_cursor(egui::CursorIcon::Grab).clicked() {
                let at = app.playhead;
                timeline::add_media(app, &[m.id], part, at, None, Place::Overwrite);
            }
        }
        w::gap(ui);
    }
    for id in ["source-insert", "source-overwrite", "source-append", "source-on-top", "source-replace"] {
        let name = commands::get(id).map_or("", |c| c.name);
        if wide { commands::cmd_text_button(ui, app, id, name) } else { commands::cmd_button(ui, app, id) };
    }
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let Some((at, m)) = opened(app) else {
        let text = "Double-click a file in the media panel to look at it and mark the part you need.";
        return commands::empty(ui, app, Icon::Film, "No clip open", text, "");
    };
    app.ui.source.drawn = ui.ctx().cumulative_pass_nr();
    sync(app);
    let t = theme(ui);
    let len = app.ui.source.open.as_ref().map_or(Time::ZERO, |o| o.project.seq().end());
    let (rows, rest) = w::cut_bottom(ui.max_rect(), t.toolbar);
    let (foot, rest) = w::cut_bottom(rest, t.toolbar);
    let waves = m.kind == MediaKind::Video && !m.info.audio.is_empty() && rest.height() > 160.0;
    let (scrub, area) = w::cut_bottom(rest, if waves { 34.0 } else { bar::SCRUB });
    w::at(ui, area, |ui| picture(app, ui, area, &m));
    if waves {
        wave(app, ui, &m, scrub.shrink2(vec2(0.0, 2.0)), len, t.accent.gamma_multiply(0.7));
    }
    if let Some(to) = bar::scrubber(ui, scrub, "Source position", len, at, (m.mark_in, m.mark_out)) {
        pause(app);
        app.focus = Panel::Source;
        seek(app, to);
    }
    buttons(app, ui, foot, &m, at, len);
    let wide = rows.width() > 610.0;
    w::at(ui, rows.shrink2(vec2(6.0, 0.0)), |ui| ui.horizontal_centered(|ui| onto(app, ui, &m, wide)));
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    let Some((_, m)) = opened(app) else { return };
    let name = if m.name.chars().count() > 24 { m.name.chars().take(22).collect::<String>() + "…" } else { m.name };
    let b = Btn::new(&name).small().quiet().arrow().help("The files that were open here last.").show(ui);
    w::menu_below(&b, |ui| {
        for id in app.ui.source.recent.clone() {
            let Some(n) = app.ed.project().media(id).map(|m| m.name.clone()) else { continue };
            if MenuItem::new(&n).checked(id == m.id).show(ui).clicked() {
                open(app, id, None);
            }
        }
    });
}

const MENU: &[&str] = &[
    "source-insert",
    "source-overwrite",
    "source-append",
    "source-on-top",
    "source-replace",
    "-",
    "source-close",
];

const fn cmd(id: &'static str, name: &'static str, at: u16, icon: Icon, help: &'static str) -> Cmd {
    Cmd {
        id,
        name,
        menu: "Clip/From the source",
        at,
        icon: Some(icon),
        help,
        on: |app| chosen(app).is_some(),
        ..Cmd::NEW
    }
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        keys: &["F9"],
        run: |app| put(app, How::Insert),
        ..cmd("source-insert", "Insert", 320, Icon::Insert, "At the playhead; what follows moves on. Also: comma.")
    },
    Cmd {
        keys: &["F10"],
        run: |app| put(app, How::Overwrite),
        ..cmd("source-overwrite", "Overwrite", 321, Icon::Overwrite, "At the playhead, over what is there. Also: period.")
    },
    Cmd {
        keys: &["Shift+F12"],
        run: |app| put(app, How::Append),
        ..cmd("source-append", "Append", 322, Icon::Append, "At the end of the timeline.")
    },
    Cmd {
        keys: &["F12"],
        run: |app| put(app, How::OnTop),
        ..cmd("source-on-top", "On top", 323, Icon::Duplicate, "At the playhead, on a free track above the picture.")
    },
    Cmd {
        keys: &["Shift+F10"],
        on: |app| chosen(app).is_some() && !replaceable(app).is_empty(),
        run: replace,
        ..cmd("source-replace", "Replace", 324, Icon::Replace, "In place of the selected clips, with their settings.")
    },
    Cmd {
        on: |app| app.ui.source.open.is_some(),
        run: |app| {
            pause(app);
            let st = &mut app.ui.source;
            (st.open, st.engine) = (None, None);
            if let Some(gpu) = &app.gpu {
                st.screen.clear(gpu);
            }
        },
        ..cmd("source-close", "Close the source", 330, Icon::Close, "")
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::TrackKind;

    #[test]
    fn a_file_alone_has_its_own_size_and_length() {
        let p = crate::testing::sample();
        let m = p.media.iter().find(|m| m.kind == MediaKind::Video).unwrap();
        let q = alone(&Media { mark_in: None, mark_out: None, ..m.clone() }, Time::from_secs(5.0));
        let s = q.seq();
        assert_eq!((s.width, s.height, Some(s.fps)), (m.info.width, m.info.height, m.info.fps));
        assert!((s.end().secs() - m.info.dur.secs()).abs() < 0.05);
        assert_eq!(s.clips().filter(|c| c.0.kind == TrackKind::Audio).count(), m.info.audio.len());
    }

    #[test]
    fn on_top_leaves_everything_in_place() {
        let p = crate::testing::sample();
        let m = p.media.iter().find(|m| !m.info.audio.is_empty() && m.kind == MediaKind::Video).unwrap();
        let (at, len) = (Time::from_secs(8.5), Time::from_secs(1.0));
        let to = above(&p, m, at, len);
        let s = p.seq();
        let hits = |t: &qedit_core::Track| t.clips.iter().any(|c| c.start < at + len && c.end() > at);
        assert!(to.index >= 2);
        assert!(s.video.get(to.index).is_none_or(|t| !hits(t)) && s.audio.get(to.index).is_none_or(|t| !hits(t)));
    }
}
