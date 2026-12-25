//! The headers of the tracks: names, switches, levels; they are dragged into another order, their edges change the height.
use super::menus::{self, Menu};
use super::view::{self, Map, Row};
use super::{Rename, Shown, commands};
use crate::App;
use crate::icons::Icon;
use crate::panels::meters;
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn, Level};
use egui::{Align, CursorIcon, Id, Layout, Rect, Sense, Stroke, Ui, pos2, vec2};
use qedit_core::{Track, TrackKind, TrackRef, edit};

pub(super) fn show(app: &mut App, ui: &mut Ui, m: &Map, p: &Shown) {
    let t = theme(ui);
    let heads = m.area.heads;
    ui.painter().rect_filled(heads, 0.0, t.window);
    for half in [m.video, m.audio] {
        let column = Rect::from_x_y_ranges(heads.x_range(), half.y_range());
        w::at(ui, column, |ui| {
            for row in &m.rows {
                let mine = (row.track.kind == TrackKind::Video) == (half == m.video);
                if mine && row.bottom() > column.top() && row.top < column.bottom() {
                    one(app, ui, m, p, row);
                }
            }
        });
    }
    let edge = Rect::from_x_y_ranges(heads.right() - 3.0..=heads.right() + 2.0, m.area.corner.top()..=heads.bottom());
    let r = ui.interact(edge, ui.scope_id().with("head width"), Sense::click_and_drag());
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged()) {
        app.ui.timeline.head = (at.x - heads.left()).clamp(92.0, 340.0);
    }
    if r.double_clicked() {
        app.ui.timeline.head = 0.0;
    }
    let hot = w::fade(ui, r.id.with("hover"), r.hovered() || r.dragged());
    let line = theme::mix(t.window, t.accent, hot);
    ui.painter().vline(heads.right() - 0.5, edge.y_range(), Stroke::new(1.0 + hot, line));
    r.on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
}

/// What a track is called while nobody has named it.
pub(super) fn usual_name(r: TrackRef) -> String {
    let kind = if r.kind == TrackKind::Video { "Video" } else { "Audio" };
    format!("{kind} {}", r.index + 1)
}

/// The level of an audio track right now.
fn level(app: &App, track: usize) -> Level {
    let (Some(m), Some(t)) = (&app.ui.meters.feed, app.ed.project().seq().audio.get(track)) else {
        return Level::SILENT;
    };
    // the louder channel
    let [a, b] = [0, 1].map(|ch| meters::level(&m.track(t.id), ch));
    Level { peak: a.peak.max(b.peak), rms: a.rms.max(b.rms), hold: a.hold.max(b.hold) }
}

fn change(app: &mut App, r: TrackRef, what: &str, f: impl FnOnce(&mut Track)) {
    app.ed.edit(&format!("{what} {}", r.code()), |p| {
        if let Some(t) = p.seq_mut().track_mut(r) {
            f(t);
        }
    });
}

fn one(app: &mut App, ui: &mut Ui, m: &Map, p: &Shown, row: &Row) {
    let t = theme(ui);
    let Some(track) = p.seq().track(row.track) else { return };
    let audio = row.track.kind == TrackKind::Audio;
    let all = Rect::from_x_y_ranges(m.area.heads.left()..=m.area.heads.right() - 1.0, row.y());
    let all = if audio { all.with_max_y(all.bottom() - 1.0) } else { all.with_min_y(all.top() + 1.0) };
    let id = ui.scope_id().with(("track", track.id));
    let r = ui.interact(all, id, Sense::click_and_drag());
    let code = row.track.code();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Track {code}")));
    let paint = ui.painter().clone();
    let target = app.sel.track == Some(row.track);
    let hot = w::fade(ui, id.with("hover"), r.contains_pointer());
    let mut fill = theme::mix(t.header, t.hover, hot * 0.35);
    if target {
        fill = theme::mix(fill, t.accent, 0.1);
    }
    paint.rect_filled(all, 0.0, fill);
    if let Some(c) = t.label(track.label) {
        paint.rect_filled(all.with_max_x(all.left() + 3.0), 0.0, c);
    }
    let meter = if audio { 9.0 } else { 0.0 };
    let inner = Rect::from_x_y_ranges(all.left() + 9.0..=all.right() - 6.0 - meter, all.y_range());
    let two = all.height() >= 45.0;
    let line = |top: f32| Rect::from_x_y_ranges(inner.x_range(), top..=top + 20.0);
    let first = line(all.center().y - if two { 21.0 } else { 10.0 });
    let tools = if two { line(first.bottom() + 2.0) } else { first };

    // the code: lit on the track where things are added and pasted
    let (badge, mut name) = w::cut_left(first, 26.0);
    let badge = Rect::from_center_size(badge.center(), vec2(26.0, (all.height() - 3.0).clamp(10.0, 17.0)));
    let (ground, ink) = if target { (t.accent_fill, t.on_accent) } else { (t.control, t.dim) };
    paint.rect_filled(badge, 3.0, ground);
    w::text_in(&paint, badge, code.as_str(), theme::bold(11.0), ink, Align::Center);

    let n = if audio { 4 } else { 2 };
    let width = n as f32 * 21.0;
    let tools = if two { tools.translate(vec2(-2.0, 0.0)) } else { w::cut_right(tools, width).0 };
    if !two {
        name.max.x = tools.left() - 4.0;
    }
    name.min.x += 8.0;
    let given = track.name.clone();
    let text = given.clone().unwrap_or_else(|| usual_name(row.track));
    let start = app.ui.timeline.rename == Some(Rename::Track(row.track));
    // "A1" says it all where "Audio 1" doesn't fit
    let whole = given.is_some() || start || w::text_width(&paint, &text, theme::body()) <= name.width();
    if name.width() > 24.0 && whole {
        if start {
            app.ui.timeline.rename = None;
        }
        let color = if given.is_some() { t.text } else { t.dim };
        if let Some(new) = w::rename(ui, id, name, &text, theme::body(), color, start) {
            let new = (new != usual_name(row.track)).then_some(new);
            app.ed.edit("Rename track", |p| edit::rename_track(p, row.track, new.as_deref()));
        }
    }
    if tools.right() <= inner.right() + 3.0 || !two {
        w::at(ui, tools.with_max_x(tools.left() + width + 4.0), |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                buttons(app, ui, row.track, track);
            });
        });
    }
    if audio && all.height() > 14.0 {
        let bar = Rect::from_x_y_ranges(all.right() - 9.0..=all.right() - 5.0, all.shrink2(vec2(0.0, 4.0)).y_range());
        w::meter(&paint, bar, level(app, row.track.index), -60.0, &t);
    }

    if r.clicked() {
        app.sel.track = if target { None } else { Some(row.track) };
    }
    if r.secondary_clicked() {
        app.sel.track = Some(row.track);
        app.ui.timeline.menu = Menu::Track(row.track);
    }
    if r.hovered() {
        w::hint(ui.ctx(), "Click: new things go here. Double-click the name to change it, drag to reorder.");
    }
    reorder(app, ui, m, row, &r);
    r.context_menu(|ui| menus::show(app, ui));
    height(app, ui, m, row, id);
}

fn buttons(app: &mut App, ui: &mut Ui, r: TrackRef, track: &Track) {
    let t = theme(ui);
    let code = r.code();
    let one = |ui: &mut Ui, icon: Icon, name: &str, help: &str, color: Option<egui::Color32>| {
        let mut b = IconBtn::new(icon, name).small().help(help);
        if let Some(c) = color {
            b = b.color(c);
        }
        b.show(ui).clicked()
    };
    if r.kind == TrackKind::Video {
        let (icon, name) = if track.on { (Icon::Eye, "Hide track") } else { (Icon::EyeOff, "Show track") };
        let color = (!track.on).then_some(t.warn);
        if one(ui, icon, name, "Hidden tracks aren't exported either.", color) {
            change(app, r, if track.on { "Hide" } else { "Show" }, |t| t.on ^= true);
        }
    } else {
        let (icon, name) = if track.on { (Icon::Volume, "Mute") } else { (Icon::VolumeMute, "Unmute") };
        if one(ui, icon, name, "Silences the track, in the export too.", (!track.on).then_some(t.error)) {
            change(app, r, name, |t| t.on ^= true);
        }
        let color = track.solo.then_some(t.warn);
        if one(ui, Icon::Headphones, "Solo", "Only solo tracks are heard.", color) {
            change(app, r, "Solo", |t| t.solo ^= true);
        }
        let help = "For music: gets quieter while the other tracks are heard.";
        if one(ui, Icon::Duck, "Duck under voice", help, track.duck.then_some(t.accent)) {
            change(app, r, "Duck", |t| t.duck ^= true);
        }
    }
    let (icon, name) = if track.lock { (Icon::Lock, "Unlock") } else { (Icon::Unlock, "Lock") };
    let help = format!("Nothing on a locked track can be changed. This is {code}.");
    if one(ui, icon, name, &help, track.lock.then_some(t.accent)) {
        change(app, r, name, |t| t.lock ^= true);
    }
}

/// Dragging a header up or down moves its track there.
fn reorder(app: &mut App, ui: &Ui, m: &Map, row: &Row, r: &egui::Response) {
    let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged() || r.drag_stopped()) else { return };
    let half = m.half(row.track.kind);
    let y = at.y.clamp(half.top() + 1.0, half.bottom() - 1.0);
    let rows = m.rows.iter().filter(|x| x.track.kind == row.track.kind);
    let near = |x: &&Row| ((x.top + x.height / 2.0 - y).abs() * 10.0) as i32;
    let Some(to) = rows.min_by_key(near).copied() else { return };
    if to.track == row.track {
        return;
    }
    let t = theme(ui);
    let below = to.top > row.top;
    let line = if below { to.bottom() } else { to.top };
    let place = Rect::from_x_y_ranges(m.area.heads.left()..=m.lanes.right(), line - 1.0..=line + 1.0);
    let paint = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("track place")));
    paint.rect_filled(place, 0.0, t.accent);
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if r.drag_stopped() {
        app.ed.edit("Move track", |p| edit::move_track(p, row.track, to.track.index));
        app.sel.track = Some(to.track);
    }
}

/// The outer edge of a header, away from the middle of the panel, changes the track's height.
fn height(app: &mut App, ui: &mut Ui, m: &Map, row: &Row, id: Id) {
    let audio = row.track.kind == TrackKind::Audio;
    let y = if audio { row.bottom() } else { row.top };
    let edge = Rect::from_x_y_ranges(m.area.heads.x_range(), y - 3.0..=y + 3.0);
    let r = ui.interact(edge, id.with("height"), Sense::click_and_drag());
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged()) {
        let h = if audio { at.y - row.top } else { row.bottom() - at.y };
        commands::set_height(app, row.track, h.clamp(view::MIN_TRACK, view::MAX_TRACK).round());
        app.ui.timeline.hold = Some(m.hold());
    }
    if r.drag_stopped() {
        app.ui.timeline.hold = None;
    }
    if r.double_clicked() {
        app.ed.live(|p| {
            if let Some(t) = p.seq_mut().track_mut(row.track) {
                t.height = Track::default().height;
            }
        });
    }
    if r.hovered() || r.dragged() {
        let line = Rect::from_center_size(pos2(edge.center().x, y), vec2(edge.width(), 2.0));
        ui.painter().rect_filled(line, 0.0, theme(ui).accent);
    }
    r.on_hover_and_drag_cursor(CursorIcon::ResizeVertical);
}
