//! Mixer: a channel strip for every audio track and one for the sum.
use crate::App;
use crate::commands::{self, Cmd};
use crate::dialogs::{record, sound};
use crate::icons::Icon;
use crate::panels::{Action, Panel, meters};
use crate::theme::{self, theme};
use crate::widgets::{self as w, Edit, IconBtn, MenuItem, NumberField};
use egui::{Align, Key, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use qedit_audio::Meter;
use qedit_core::{Meta, Prop, Track, TrackId, TrackKind, TrackRef, edit};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Wide channel strips.
    pub wide: bool,
    /// The track voice recordings go to.
    #[serde(skip)]
    pub armed: Option<TrackId>,
    /// The preview is silent (not the export).
    #[serde(skip)]
    pub mute: bool,
    /// Alive while a recording wants silence.
    #[serde(skip)]
    pub(crate) hush: Weak<()>,
}

/// Volume (0 to 1) and mute of the preview, for whoever plays the sound.
pub fn monitor(app: &App) -> (f32, bool) {
    let m = &app.ui.mixer;
    (app.settings.sound.volume / 100.0, m.mute || m.hush.upgrade().is_some())
}

/// The fader's travel: dB against height (0 = bottom), with most room around 0 dB.
const CURVE: [(f64, f64); 6] =
    [(0.0, -60.0), (0.12, -40.0), (0.3, -24.0), (0.5, -12.0), (0.75, 0.0), (1.0, 12.0)];

fn ramp(x: f64, pairs: impl Iterator<Item = (f64, f64)>) -> f64 {
    let mut last: Option<(f64, f64)> = None;
    for (a, b) in pairs {
        if x <= a {
            return last.map_or(b, |(a0, b0)| b0 + (x - a0) / (a - a0) * (b - b0));
        }
        last = Some((a, b));
    }
    last.map_or(0.0, |l| l.1)
}
/// Height (0..1) of a volume.
fn to_pos(db: f64) -> f64 {
    ramp(db, CURVE.iter().map(|&(p, d)| (d, p)))
}
/// The volume at a height.
fn to_db(pos: f64) -> f64 {
    ramp(pos, CURVE.into_iter())
}

/// A value changed by dragging up and down (and sideways for a knob), with the wheel or the arrow keys. It moves
/// `travel` points for the whole range 0..1; Shift is ten times finer; a double click goes back to `default`.
#[allow(clippy::too_many_arguments)]
fn drag_value(ui: &mut Ui, rect: Rect, name: &str, pos: &mut f64, default: f64, travel: f32, knob: bool) -> Edit {
    let mut r = ui.interact(rect, ui.scope_id().with(name), Sense::click_and_drag());
    let before = *pos;
    let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
    if r.dragged() {
        let d = r.drag_delta();
        let points = if knob { d.x - d.y } else { -d.y };
        let raw: f64 = if r.drag_started() { before } else { ui.data(|m| m.get_temp(r.id)).unwrap_or(before) };
        let raw = (raw + f64::from(points / travel) * fine).clamp(0.0, 1.0);
        ui.data_mut(|m| m.insert_temp(r.id, raw));
        // sticks to the default
        *pos = if (raw - default).abs() < 0.012 && fine == 1.0 { default } else { raw };
    }
    if r.clicked() {
        r.request_focus();
    }
    if r.double_clicked() {
        *pos = default;
    }
    let mut step = 0.0;
    if r.hovered() {
        let wheel = ui.input(|i| i.smooth_scroll_delta().y);
        if wheel != 0.0 {
            step += f64::from(wheel.signum()) * 0.01;
            ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        }
    }
    if r.has_focus() {
        ui.input(|i| {
            step += f64::from(u8::from(i.key_pressed(Key::ArrowUp))) * 0.01;
            step -= f64::from(u8::from(i.key_pressed(Key::ArrowDown))) * 0.01;
        });
    }
    *pos = (*pos + step * fine).clamp(0.0, 1.0);
    r.widget_info(|| egui::WidgetInfo::slider(true, *pos, name));
    let changed = *pos != before;
    if changed {
        r.mark_changed();
    }
    let once = changed && !r.dragged() && !r.drag_stopped();
    Edit { started: r.drag_started() || once, changed, ended: r.drag_stopped() || once, response: r }
}

/// The fader with its dB scale. `top`: the highest value it can reach.
fn fader(ui: &mut Ui, rect: Rect, name: &str, db: &mut f64, top: f64) -> Edit {
    let t = theme(ui);
    let rail = rect.shrink2(vec2(0.0, 8.0));
    let mut pos = to_pos(*db);
    let e = drag_value(ui, rect, name, &mut pos, to_pos(0.0), rail.height().max(1.0), false);
    if e.changed {
        *db = (to_db(pos).min(top) * 10.0).round() / 10.0;
    }
    let y = |p: f64| egui::lerp(rail.bottom()..=rail.top(), p as f32);
    let x = (rect.right() - 11.0).round();
    let p = ui.painter();
    let mut last = f32::INFINITY;
    for mark in [-60.0, -40.0, -24.0, -12.0, -6.0, 0.0, 6.0, 12.0] {
        let at = y(to_pos(mark));
        if mark <= top && last - at >= 13.0 {
            last = at;
            p.hline(x - 9.0..=x - 5.0, at, Stroke::new(1.0, if mark == 0.0 { t.dim } else { t.line }));
            if x - rect.left() > 22.0 {
                let r = Rect::from_min_max(pos2(rect.left(), at - 7.0), pos2(x - 11.0, at + 7.0));
                w::text_in(p, r, format!("{}", mark.abs()), egui::FontId::proportional(10.0), t.faint, Align::Max);
            }
        }
    }
    p.rect_filled(Rect::from_min_max(pos2(x - 1.5, rail.top()), pos2(x + 1.5, rail.bottom())), 1.5, t.input);
    let cap = Rect::from_center_size(pos2(x, y(to_pos(*db))), vec2(18.0, 11.0));
    let hot = e.response.hovered() || e.response.dragged() || e.response.has_focus();
    let line = if e.response.has_focus() { t.accent } else if hot { t.dim } else { t.line };
    p.rect(cap, 2.0, if hot { t.pressed } else { t.hover }, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    p.hline(cap.x_range().shrink(3.0), cap.center().y, Stroke::new(1.0, t.text));
    e
}

/// The pan knob: -100 left .. 100 right.
fn knob(ui: &mut Ui, rect: Rect, name: &str, pan: &mut f64) -> Edit {
    let t = theme(ui);
    let mut pos = (*pan + 100.0) / 200.0;
    let e = drag_value(ui, rect, name, &mut pos, 0.5, 150.0, true);
    if e.changed {
        *pan = (pos * 200.0 - 100.0).round();
    }
    let (c, radius) = (rect.center(), rect.width().min(rect.height()) / 2.0 - 1.0);
    let p = ui.painter();
    let hot = e.response.hovered() || e.response.dragged() || e.response.has_focus();
    p.circle(c, radius, t.input, Stroke::new(1.0, if hot { t.faint } else { t.line }));
    let angle = (*pan * 1.35 - 90.0).to_radians() as f32;
    let dir = egui::Vec2::angled(angle);
    let color = if *pan == 0.0 { t.dim } else { t.accent };
    p.line_segment([c + dir * radius * 0.25, c + dir * (radius - 2.0)], Stroke::new(2.0, color));
    for (side, text) in [(-1.0, "L"), (1.0, "R")] {
        let at = c + vec2(side * (radius + 8.0), radius - 3.0);
        p.text(at, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(9.0), t.faint);
    }
    e
}

/// The response of the three bands (dB) at a frequency, near enough for a thumbnail.
fn eq_at(bands: [f64; 3], f: f64) -> f64 {
    bands[0] / (1.0 + (f / 200.0).powi(2))
        + bands[1] * (-((f / 1000.0).ln() / 1.1).powi(2)).exp()
        + bands[2] / (1.0 + (4000.0 / f).powi(2))
}

fn eq_curve(ui: &mut Ui, rect: Rect, name: &str, bands: Option<[f64; 3]>) -> Response {
    let t = theme(ui);
    let r = ui.interact(rect, ui.scope_id().with(("eq", name)), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Equaliser {name}")));
    let p = ui.painter();
    p.rect_filled(rect, 3.0, if r.hovered() { t.hover } else { t.input });
    p.hline(rect.x_range().shrink(3.0), rect.center().y, Stroke::new(1.0, t.line));
    let bands = bands.unwrap_or_default();
    let points = (0..=24).map(|i| {
        let f = 40.0 * (400f64).powf(f64::from(i) / 24.0);
        let y = rect.center().y - (eq_at(bands, f) / 24.0) as f32 * (rect.height() - 4.0);
        pos2(egui::lerp(rect.left() + 3.0..=rect.right() - 3.0, i as f32 / 24.0), y.clamp(rect.top() + 2.0, rect.bottom() - 2.0))
    });
    let color = if bands == [0.0; 3] { t.faint } else { t.accent };
    p.add(egui::Shape::line(points.collect(), Stroke::new(1.5, color)));
    w::tip(r, "Equaliser", "", "Of the clip under the playhead. Click to edit it in the inspector.")
}

/// Two meter bars and the clip light above them.
fn stereo(ui: &Ui, rect: Rect, m: &Meter, range: f32) {
    let t = theme(ui);
    let (lamp, bars) = w::cut_top(rect, 8.0);
    let half = ((rect.width() - 1.0) / 2.0).floor();
    for ch in 0..2 {
        let x = rect.left() + ch as f32 * (half + 1.0);
        let l = meters::level(m, ch);
        w::meter(ui.painter(), bars.with_min_x(x).with_max_x(x + half), l, range, &t);
    }
    let light = lamp.with_max_y(lamp.top() + 5.0);
    ui.painter().rect_filled(light, 1.0, if m.clipped { t.error } else { t.input });
}

/// The name of an audio track.
pub(crate) fn track_name(track: &Track, index: usize) -> String {
    track.name.clone().unwrap_or_else(|| format!("A{}", index + 1))
}

fn set_track(app: &mut App, label: &str, i: usize, f: impl FnOnce(&mut Track)) {
    app.ed.edit(label, |p| {
        if let Some(t) = p.seq_mut().audio.get_mut(i) {
            f(t);
        }
    });
}

/// The audio track the track commands act on: the selected one, else the first.
fn current(app: &App) -> Option<usize> {
    let n = app.ed.project().seq().audio.len();
    let picked = app.sel.track.filter(|t| t.kind == TrackKind::Audio).map(|t| t.index);
    picked.or(Some(0)).filter(|&i| i < n)
}

#[derive(Clone, Copy)]
enum Toggle {
    Mute,
    Solo,
    Arm,
    Music,
}

fn toggle(app: &mut App, i: usize, what: Toggle) {
    match what {
        Toggle::Mute => set_track(app, "Mute track", i, |t| t.on = !t.on),
        Toggle::Solo => set_track(app, "Solo track", i, |t| t.solo = !t.solo),
        Toggle::Music => set_track(app, "Music track", i, |t| t.duck = !t.duck),
        Toggle::Arm => {
            let id = app.ed.project().seq().audio.get(i).map(|t| t.id);
            app.ui.mixer.armed = if app.ui.mixer.armed == id { None } else { id };
        }
    }
}

fn is(app: &App, what: Toggle) -> bool {
    let Some(t) = current(app).map(|i| &app.ed.project().seq().audio[i]) else { return false };
    match what {
        Toggle::Mute => !t.on,
        Toggle::Solo => t.solo,
        Toggle::Music => t.duck,
        Toggle::Arm => app.ui.mixer.armed == Some(t.id),
    }
}

/// Places inside a strip, top to bottom; what doesn't fit a low panel is left out.
struct Parts {
    name: Rect,
    eq: Option<Rect>,
    pan: Option<Rect>,
    buttons: Rect,
    fader: Rect,
    meter: Rect,
    number: Rect,
}

fn parts(strip: Rect, button_rows: f32) -> Parts {
    let inner = strip.shrink2(vec2(4.0, 4.0));
    let (name, mut rest) = w::cut_top(inner, 20.0);
    let mut take = |fits: f32, h: f32| {
        (inner.height() >= fits).then(|| {
            let (a, b) = w::cut_top(rest.with_min_y(rest.top() + 4.0), h);
            rest = b;
            a
        })
    };
    let eq = take(290.0, 28.0);
    let pan = take(220.0, 28.0);
    let (buttons, rest) = w::cut_top(rest.with_min_y(rest.top() + 4.0), button_rows * 24.0);
    let (number, rest) = w::cut_bottom(rest, 24.0);
    let rest = rest.shrink2(vec2(0.0, 2.0));
    let (meter, fader) = w::cut_right(rest, if strip.width() > 80.0 { 22.0 } else { 15.0 });
    Parts { name, eq, pan, buttons, fader, meter: meter.shrink2(vec2(1.0, 0.0)), number }
}

fn strip_ground(ui: &Ui, rect: Rect, name: Rect, text: &str, color: egui::Color32, selected: bool) {
    let t = theme(ui);
    let p = ui.painter();
    p.rect_filled(rect, 4.0, if selected { t.control } else { t.header });
    p.rect_filled(rect.with_max_y(rect.top() + 3.0), 1.5, color);
    let p = p.with_clip_rect(name.intersect(ui.clip_rect()));
    let font = theme::bold(11.0);
    let align = if w::text_width(&p, text, font.clone()) > name.width() { Align::Min } else { Align::Center };
    w::text_in(&p, name, text, font, t.text, align);
}

fn strip(app: &mut App, ui: &mut Ui, rect: Rect, i: usize, m: Meter) {
    let t = theme(ui);
    let wide = app.ui.mixer.wide;
    let Some(track) = app.ed.project().seq().audio.get(i).cloned() else { return };
    let name = track_name(&track, i);
    let here = TrackRef::audio(i);
    let parts = parts(rect, if wide { 1.0 } else { 2.0 });
    let back = ui.interact(rect, ui.scope_id().with(("strip", track.id.0)), Sense::click());
    let color = t.label(track.label).unwrap_or(theme::color(app.settings.look.sound_color));
    strip_ground(ui, rect, parts.name, &name, color, app.sel.track == Some(here));
    if back.clicked() {
        app.sel.track = Some(here);
    }
    back.context_menu(|ui| {
        app.sel.track = Some(here);
        commands::menu(ui, app, &["track-mute", "track-solo", "track-arm", "track-music", "-"]);
        if MenuItem::new("Fader to 0 dB").show(ui).clicked() {
            set_track(app, "Reset volume", i, |t| t.gain = 0.0);
        }
        if MenuItem::new("Pan to the middle").show(ui).clicked() {
            set_track(app, "Reset pan", i, |t| t.pan = 0.0);
        }
        commands::menu(ui, app, &["-", "record-voice"]);
    });

    if let Some(r) = parts.eq {
        let clip = track.at(app.playhead);
        let bands = clip.map(|c| [Prop::EqLow, Prop::EqMid, Prop::EqHigh].map(|p| c.get(p, app.playhead)));
        if eq_curve(ui, r, &name, bands).clicked()
            && let Some(id) = clip.map(|c| c.id)
        {
            app.sel.clips.only(id);
            app.dock.show_panel(Panel::Inspector);
        }
    }
    if let Some(r) = parts.pan {
        let mut pan = track.pan;
        let size = vec2(r.height(), r.height());
        let e = knob(ui, Rect::from_center_size(r.center(), size), &format!("Pan {name}"), &mut pan);
        app.change(&e, "Change pan", |p| p.seq_mut().audio[i].pan = pan);
        let side = match pan {
            p if p < 0.0 => format!("{:.0} left", -p),
            p if p > 0.0 => format!("{p:.0} right"),
            _ => "middle".into(),
        };
        w::tip(e.response, &format!("Pan: {side}"), "", "Drag; double click for the middle.");
    }

    let armed = app.ui.mixer.armed == Some(track.id);
    let buttons = [
        (Icon::VolumeMute, "Mute", !track.on, Toggle::Mute, t.warn),
        (Icon::Headphones, "Solo", track.solo, Toggle::Solo, t.good),
        (Icon::Record, "Record to", armed, Toggle::Arm, t.error),
        (Icon::Duck, "Music: quieter under speech,", track.duck, Toggle::Music, t.accent),
    ];
    let per_row = if wide { 4 } else { 2 };
    let cell = parts.buttons.width() / per_row as f32;
    for (k, (icon, what, on, kind, color)) in buttons.into_iter().enumerate() {
        let at = parts.buttons.min + vec2((k % per_row) as f32 * cell, (k / per_row) as f32 * 24.0);
        w::at(ui, Rect::from_min_size(at, vec2(cell, 24.0)), |ui| {
            ui.vertical_centered(|ui| {
                let label = format!("{what} {name}");
                let mut b = IconBtn::new(icon, &label).small().on(on);
                if on {
                    b = b.color(color);
                }
                if b.show(ui).clicked() {
                    toggle(app, i, kind);
                }
            });
        });
    }

    let mut gain = track.gain;
    let e = fader(ui, parts.fader, &format!("Volume {name}"), &mut gain, 12.0);
    app.change(&e, "Change volume", |p| p.seq_mut().audio[i].gain = gain);
    stereo(ui, parts.meter, &m, meters::range(app));
    let meta = Meta { min: -60.0, max: 12.0, soft_min: -60.0, soft_max: 12.0, ..*Prop::Gain.meta() };
    let mut gain = track.gain;
    w::at(ui, parts.number, |ui| {
        let e = NumberField::new(&mut gain, &meta).width(parts.number.width()).name(&format!("Gain {name}")).show(ui);
        app.change(&e, "Change volume", |p| p.seq_mut().audio[i].gain = gain);
    });
}

/// The sum. Its fader is the preview volume: the export is not changed by it.
fn master(app: &mut App, ui: &mut Ui, rect: Rect, m: Meter) {
    let t = theme(ui);
    let parts = parts(rect, if app.ui.mixer.wide { 1.0 } else { 2.0 });
    strip_ground(ui, rect, parts.name, "Master", t.accent, false);
    let at = Rect::from_min_size(parts.buttons.min, vec2(parts.buttons.width(), 24.0));
    w::at(ui, at, |ui| {
        ui.vertical_centered(|ui| {
            let on = app.ui.mixer.mute;
            if IconBtn::new(Icon::VolumeMute, "Mute the preview").small().on(on).show(ui).clicked() {
                app.ui.mixer.mute = !on;
            }
        });
    });
    let mut db = f64::from(meters::db(app.settings.sound.volume / 100.0).max(-60.0));
    let e = fader(ui, parts.fader, "Preview volume", &mut db, 0.0);
    if e.changed {
        app.settings.sound.volume = if db <= -60.0 { 0.0 } else { (10f64.powf(db / 20.0) * 100.0) as f32 };
    }
    w::tip(e.response, "Preview volume", "", "How loud you hear it. The export stays as it is.");
    stereo(ui, parts.meter, &m, meters::range(app));
    let text = format!("{:.0} %", app.settings.sound.volume);
    w::text_in(ui.painter(), parts.number, text, theme::small(), t.dim, Align::Center);
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let count = app.ed.project().seq().audio.len();
    if count == 0 {
        let text = "Tracks with sound get a fader here.";
        commands::empty(ui, app, Icon::Mixer, "Nothing to mix", text, "mixer-add-track");
        return;
    }
    let levels = meters::levels(app).unwrap_or_default();
    let width = if app.ui.mixer.wide { 104.0 } else { 62.0 };
    let room = ui.available_rect_before_wrap().shrink(4.0);
    // the sum stays in sight, the tracks scroll beside it
    let (sum, tracks) = w::cut_right(room, width + 6.0);
    master(app, ui, sum.with_min_x(sum.left() + 6.0), levels.master);
    w::at(ui, tracks, |ui| {
        egui::ScrollArea::horizontal().id_salt("mixer").auto_shrink(false).show_viewport(ui, |ui, seen| {
            let step = width + 2.0;
            let size = vec2(step * count as f32, tracks.height());
            let (all, _) = ui.allocate_exact_size(size, Sense::hover());
            let first = (seen.left() / step).floor().max(0.0) as usize;
            let last = ((seen.right() / step).ceil() as usize).min(count);
            for i in first..last {
                let at = all.min + vec2(i as f32 * step, 0.0);
                let id = app.ed.project().seq().audio[i].id;
                strip(app, ui, Rect::from_min_size(at, vec2(width, tracks.height())), i, levels.track(id));
            }
        });
    });
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "mixer-add-track");
    commands::cmd_button_small(ui, app, "mixer-wide");
    commands::cmd_button_small(ui, app, "record-voice");
}

fn has_track(app: &App) -> bool {
    app.start.is_none() && current(app).is_some()
}

fn open(app: &App) -> bool {
    app.start.is_none()
}

macro_rules! track_cmd {
    ($id:literal, $name:literal, $help:literal, $at:literal, $icon:ident, $what:ident) => {
        Cmd {
            id: $id,
            name: $name,
            help: $help,
            menu: "Timeline/Tracks/Sound",
            at: $at,
            icon: Some(Icon::$icon),
            on: has_track,
            checked: Some(|app| is(app, Toggle::$what)),
            run: |app| {
                if let Some(i) = current(app) {
                    toggle(app, i, Toggle::$what);
                }
            },
            ..Cmd::NEW
        }
    };
}

/// Commands of this panel, and of the sound tools.
pub const CMDS: &[Cmd] = &[
    track_cmd!("track-mute", "Mute", "Silences the selected audio track.", 600, VolumeMute, Mute),
    track_cmd!("track-solo", "Solo", "Only the soloed tracks are heard.", 601, Headphones, Solo),
    track_cmd!("track-arm", "Arm for recording", "Voice recordings go to this track.", 602, Record, Arm),
    track_cmd!("track-music", "Music (quieter under speech)", "The track gets quieter while others are heard.", 603, Duck, Music),
    Cmd {
        id: "mixer-wide",
        name: "Wide mixer strips",
        help: "Wider channel strips.",
        menu: "View",
        at: 640,
        icon: Some(Icon::Sliders),
        checked: Some(|app| app.ui.mixer.wide),
        run: |app| app.ui.mixer.wide = !app.ui.mixer.wide,
        ..Cmd::NEW
    },
    Cmd {
        id: "mixer-add-track",
        name: "Add audio track",
        help: "A new empty track for sound.",
        menu: "Timeline/Tracks/Sound",
        at: 700,
        icon: Some(Icon::Plus),
        on: open,
        run: |app| {
            app.ed.edit("Add audio track", |p| {
                edit::add_track(p, TrackKind::Audio);
            })
        },
        ..Cmd::NEW
    },
    record::CMD,
    sound::AUTO_VOLUME,
    sound::NORMALISE,
    sound::PAUSES,
    sound::CLEAN,
    sound::BEATS_1,
    sound::BEATS_2,
    sound::BEATS_4,
    sound::SPLIT_AT_MARKERS,
    sound::FADE_NONE,
    sound::FADE_SHORT,
    sound::FADE_MEDIUM,
    sound::FADE_LONG,
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}

/// Keeps the mute of a recording alive for as long as it is held.
pub(crate) fn hush(app: &mut App) -> Arc<()> {
    let token = Arc::new(());
    app.ui.mixer.hush = Arc::downgrade(&token);
    token
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn fader_travel_goes_both_ways() {
        for db in [-60.0, -40.0, -18.0, -6.0, 0.0, 3.0, 12.0] {
            assert!((to_db(to_pos(db)) - db).abs() < 1e-9, "{db}");
        }
        assert_eq!(to_pos(0.0), 0.75);
        assert_eq!((to_db(-1.0), to_db(2.0)), (-60.0, 12.0));
    }

    #[test]
    fn strips_change_the_tracks() {
        let mut s = testing::Stage::new(|app| {
            app.set_project(testing::sample(), None);
            app.dock.close_panel(Panel::Timeline);
            app.dock.show_panel(Panel::Mixer);
            app.ed.edit("Names", |p| p.seq_mut().audio.iter_mut().for_each(|t| t.name = None));
        });
        s.click("Mute A1");
        assert!(!s.app().ed.project().seq().audio[0].on);
        s.click("Solo A2");
        assert!(s.app().ed.project().seq().audio[1].solo);
        s.click("Record to A2");
        let id = s.app().ed.project().seq().audio[1].id;
        assert_eq!(s.app().ui.mixer.armed, Some(id));
        let at = s.find("Volume A1");
        s.drag(at, (at.0, at.1 + 30.0));
        assert!(s.app().ed.project().seq().audio[0].gain < -2.0);
        s.app().run("undo");
        assert_eq!(s.app().ed.project().seq().audio[0].gain, 0.0, "a drag is one step");
    }
}
