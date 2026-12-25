//! The ruler: times, the marked part and markers. It also moves the playhead.
use super::mouse::{self, Grab, What};
use super::view::{self, Map};
use super::{Shown, menus::Menu};
use crate::App;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{
    Align, CornerRadius, CursorIcon, PointerButton, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use qedit_core::{MarkerId, Time};

/// What can be taken hold of on the ruler.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Time,
    In,
    Out,
    Marker(MarkerId),
}

/// The lane for marks and markers below the times.
fn lane(m: &Map) -> Rect {
    w::cut_bottom(m.ruler, 16.0).0
}

/// The flags of the markers in view, with room for their names up to the next one.
fn flags(ui: &Ui, m: &Map, p: &Shown) -> Vec<(usize, Rect)> {
    let lane = lane(m);
    let marks = &p.seq().markers;
    let mut out = vec![];
    for (i, k) in marks.iter().enumerate() {
        let x = m.x(k.t);
        let next = marks.get(i + 1).map_or(f32::INFINITY, |n| m.x(n.t) - 2.0);
        if next < m.ruler.left() - 200.0 || x > m.ruler.right() {
            continue;
        }
        let name = if k.name.is_empty() {
            0.0
        } else {
            w::text_width(ui.painter(), &k.name, theme::small()) + 11.0
        };
        let wide = name.min(180.0).max(m.x(k.t + k.dur) - x);
        let right = (x + wide).min(next).max(x + 9.0);
        out.push((i, Rect::from_min_max(pos2(x, lane.top() + 1.0), pos2(right, lane.bottom() - 2.0))));
    }
    out
}

fn spot(ui: &Ui, m: &Map, p: &Shown, pos: Pos2) -> Spot {
    if pos.y < lane(m).top() {
        return Spot::Time;
    }
    let seq = p.seq();
    let near = |t: Option<Time>, side: f32| {
        t.is_some_and(|t| {
            let d = (pos.x - m.x(t)) * side;
            (-3.0..7.0).contains(&d)
        })
    };
    if near(seq.mark_in, 1.0) {
        return Spot::In;
    }
    if near(seq.mark_out, -1.0) {
        return Spot::Out;
    }
    let flag = flags(ui, m, p).into_iter().rev().find(|f| f.1.expand2(vec2(1.0, 2.0)).contains(pos));
    flag.map_or(Spot::Time, |f| Spot::Marker(seq.markers[f.0].id))
}

/// Clicks and the start of drags on the ruler.
pub(super) fn mouse(app: &mut App, ui: &Ui, m: &Map, r: &Response) {
    let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let p = app.ed.project().clone();
    if app.ui.timeline.grab.is_some() || !(r.contains_pointer() || r.is_pointer_button_down_on()) {
        return;
    }
    let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
    let here = spot(ui, m, &p, if r.is_pointer_button_down_on() { origin } else { pos });
    let pressed = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
    match here {
        Spot::In | Spot::Out => {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            w::hint(ui.ctx(), "Drag to change the marked part: only that is exported and looped.");
        }
        Spot::Marker(_) => {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            w::hint(ui.ctx(), "Drag to move the marker, double-click for its name, colour and note.");
        }
        Spot::Time => {}
    }
    let marker = if let Spot::Marker(id) = here { Some(id) } else { None };
    if pressed {
        app.sel.marker = marker;
        if marker.is_some() {
            app.sel.clips.clear();
            (app.sel.gap, app.sel.transition) = (None, None);
        }
        if here == Spot::Time {
            mouse::grab(app, m, Grab::new(What::Playhead, m, origin));
        }
    }
    if r.drag_started_by(PointerButton::Primary) && app.ui.timeline.grab.is_none() {
        let seq = p.seq();
        let what = match here {
            Spot::In => What::Mark { start: true, from: seq.mark_in.unwrap_or_default() },
            Spot::Out => What::Mark { start: false, from: seq.mark_out.unwrap_or_default() },
            Spot::Marker(id) => {
                let at = seq.markers.iter().find(|k| k.id == id).map_or(Time::ZERO, |k| k.t);
                What::Marker { id, from: at }
            }
            Spot::Time => What::Playhead,
        };
        mouse::grab(app, m, Grab::new(what, m, origin));
    }
    if r.clicked()
        && let Some(id) = marker
        && let Some(k) = p.seq().markers.iter().find(|k| k.id == id)
    {
        app.seek(k.t);
    }
    if r.double_clicked() && marker.is_some() {
        app.run("marker-edit");
    }
    if r.secondary_clicked() {
        app.ui.timeline.menu = marker.map_or(Menu::Ruler, Menu::Marker);
        app.ui.timeline.menu_at = m.fps.round(m.time(pos.x).max(Time::ZERO));
        app.sel.marker = marker;
    }
}

pub(super) fn draw(app: &App, ui: &Ui, m: &Map, p: &Shown) {
    let t = theme(ui);
    let r = m.ruler;
    let lane = lane(m);
    let paint = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    paint.rect_filled(r, 0.0, t.panel);
    paint.rect_filled(lane, 0.0, theme::mix(t.panel, t.window, 0.5));
    let style = view::ruler_style(app.settings.timeline.ruler, app.settings.look.timecode);
    let sample = view::time_text(style, m.fps, m.end.max(m.time(r.right())));
    let room = w::text_width(&paint, &sample, theme::small()) + 26.0;
    let (big, small) = view::ruler_steps(m.fps, m.view.zoom, room);
    let first = m.fps.frame(m.time(r.left() - room).max(Time::ZERO)) / small * small;
    let last = m.fps.frame(m.time(r.right())) + 1;
    let half = m.px() / 2.0;
    let base = lane.top();
    let (strong, weak) = (Stroke::new(m.px(), t.faint), Stroke::new(m.px(), t.faint.gamma_multiply(0.55)));
    let mut f = first;
    while f <= last {
        let at = m.fps.time(f);
        let x = m.x(at) + half;
        if f % big == 0 {
            paint.vline(x, r.top() + 4.0..=base, strong);
            let text = view::time_text(style, m.fps, at);
            let place = Rect::from_min_max(pos2(x + 5.0, r.top()), pos2(x + room, base - 4.0));
            // rather no time than half of one at the border
            if x + room - 20.0 < r.right() {
                w::text_in(&paint, place, text, theme::small(), t.dim, Align::Min);
            }
        } else {
            let h = if big / small % 2 == 0 && f % (big / 2) == 0 { 8.0 } else { 4.5 };
            paint.vline(x, base - h..=base, weak);
        }
        f += small;
    }
    paint.hline(r.x_range(), base, Stroke::new(m.px(), t.line));

    let seq = p.seq();
    if seq.mark_in.is_some() || seq.mark_out.is_some() {
        let (a, b) = seq.range();
        let band = Rect::from_min_max(pos2(m.x(a), lane.top() + 1.0), pos2(m.x(b), lane.bottom() - 1.0));
        paint.rect_filled(band, 0.0, t.accent.gamma_multiply(0.3));
        // brackets that open towards the marked part
        for (mark, side) in [(seq.mark_in, 1.0), (seq.mark_out, -1.0)] {
            let Some(at) = mark else { continue };
            let x = m.x(at);
            let bar = |w: f32, y0: f32, y1: f32| Rect::from_two_pos(pos2(x, y0), pos2(x + side * w, y1));
            paint.rect_filled(bar(2.5, band.top(), band.bottom()), 0.0, t.accent);
            paint.rect_filled(bar(6.0, band.top(), band.top() + 2.0), 0.0, t.accent);
            paint.rect_filled(bar(6.0, band.bottom() - 2.0, band.bottom()), 0.0, t.accent);
        }
    }
    for (i, r) in flags(ui, m, p) {
        let k = &seq.markers[i];
        let color = t.label(k.label).unwrap_or(t.dim);
        let round = CornerRadius { nw: 0, ne: 3, sw: 0, se: 3 };
        let selected = app.sel.marker == Some(k.id);
        let fill = if k.name.is_empty() && k.dur == Time::ZERO { color } else { theme::mix(color, t.window, 0.4) };
        paint.rect_filled(r, round, fill);
        paint.rect_filled(r.with_max_x(r.left() + 2.5), 0.0, color);
        if selected {
            paint.rect_stroke(r, round, Stroke::new(1.5, t.text), StrokeKind::Inside);
        }
        let name = r.with_min_x(r.left() + 6.0);
        if name.width() > 10.0 {
            w::text_in(&paint, name, k.name.as_str(), theme::small(), t.text, Align::Min);
        }
    }
    let x = (m.x(app.playhead) * m.ppp).floor() / m.ppp + half;
    if (r.left() - 7.0..r.right() + 7.0).contains(&x) {
        let (top, bottom) = (lane.top() + 1.0, r.bottom());
        let c = [
            pos2(x - 5.5, top),
            pos2(x + 5.5, top),
            pos2(x + 5.5, bottom - 6.0),
            pos2(x, bottom),
            pos2(x - 5.5, bottom - 6.0),
        ];
        paint.add(Shape::convex_polygon(c.to_vec(), t.playhead, Stroke::new(1.0, t.window)));
    }
}
