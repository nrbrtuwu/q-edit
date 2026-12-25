//! The overview at the bottom: the whole sequence in small, with a frame around what is seen. The frame scrolls, its ends
//! zoom.
use super::view::{Map, View, zoom_limits};
use super::{Shown, clip};
use crate::App;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::epaint::Mesh;
use egui::{CursorIcon, Id, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    Left,
    Right,
    All,
}

/// A drag of the frame: what is held, where it began, and the view and scale of that moment.
#[derive(Clone, Copy)]
struct Drag {
    hold: Hold,
    x: f32,
    view: View,
    all: f64,
}

pub(super) fn show(app: &mut App, ui: &mut Ui, m: &Map, p: &Shown) {
    let t = theme(ui);
    let bar = m.area.bar;
    let paint = ui.painter().with_clip_rect(bar.intersect(ui.clip_rect()));
    paint.rect_filled(bar, 0.0, t.panel);
    let rail = bar.shrink2(vec2(5.0, 2.5));
    paint.rect_filled(rail, 3.0, t.input);
    let id: Id = ui.scope_id().with("overview");
    let drag: Option<Drag> = ui.data(|d| d.get_temp(id));
    let seen = m.lanes.width() as f64 / m.view.zoom;
    let all = drag.map_or_else(|| (m.end.secs() * 1.02).max(m.view.left + seen).max(1.0), |d| d.all);
    let scale = rail.width() as f64 / all;
    let x = |secs: f64| rail.left() + (secs * scale) as f32;

    let seq = p.seq();
    let inner = rail.shrink2(vec2(0.0, 1.0));
    let line = inner.height() / m.rows.len().max(1) as f32;
    let mut mesh = Mesh::default();
    let colors = clip::Facts::default();
    let none = Default::default();
    let cx = clip::Cx {
        art: &app.art,
        t: &t,
        s: &app.settings.timeline,
        p,
        m,
        facts: &colors,
        hover: None,
        ghosts: &[],
        picked: &none,
        transition: None,
    };
    for (i, row) in m.rows.iter().enumerate() {
        let Some(track) = seq.track(row.track) else { continue };
        let top = inner.top() + i as f32 * line;
        let mut last = f32::MIN;
        for c in &track.clips {
            let (a, b) = (x(c.start.secs()), x(c.end().secs()));
            if b - last < 0.5 {
                continue;
            }
            let color = if app.sel.clips.contains(c.id) {
                clip::picked(&t)
            } else {
                theme::mix(clip::color(&cx, row.track, track, c), t.text, 0.1)
            };
            let r = Rect::from_min_max(pos2(a.max(last), top), pos2((b - 0.5).max(a + 0.5), top + (line - 0.5).max(0.5)));
            mesh.add_colored_rect(r, color);
            last = b;
        }
    }
    paint.add(Shape::mesh(mesh));
    let head = x(app.playhead.secs());
    paint.vline(head, rail.y_range(), Stroke::new(1.0, t.playhead));

    let (a, b) = (x(m.view.left), x(m.view.left + seen).min(rail.right()));
    let frame = Rect::from_x_y_ranges(a..=b.max(a + 18.0), bar.shrink2(vec2(0.0, 1.0)).y_range());
    let r = ui.interact(bar, id, Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, "Overview"));
    let mouse = r.interact_pointer_pos().or(r.hover_pos());
    let part = |x: f32| match x {
        x if (x - frame.left()).abs() < 6.0 => Some(Hold::Left),
        x if (x - frame.right()).abs() < 6.0 => Some(Hold::Right),
        x if frame.x_range().contains(x) => Some(Hold::All),
        _ => None,
    };
    let hot = r.hovered() || drag.is_some();
    paint.rect_filled(frame, 3.0, t.text.gamma_multiply(if hot { 0.14 } else { 0.08 }));
    let edge = Stroke::new(1.0, t.text.gamma_multiply(if hot { 0.65 } else { 0.35 }));
    paint.rect_stroke(frame, 3.0, edge, StrokeKind::Inside);
    for x in [frame.left() + 3.5, frame.right() - 3.5] {
        let grip = Rect::from_center_size(pos2(x, frame.center().y), vec2(1.5, 7.0));
        paint.rect_filled(grip, 0.0, t.text.gamma_multiply(if hot { 0.9 } else { 0.5 }));
    }
    let set = |app: &mut App, v: View| app.ui.timeline.set_view(p, v);
    if let Some(pos) = mouse {
        let hold = drag.map(|d| d.hold).or(part(pos.x));
        if matches!(hold, Some(Hold::Left | Hold::Right)) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        w::hint(ui.ctx(), "Drag to scroll, drag an end to zoom, double-click to see everything.");
        if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            let mut view = m.view;
            if hold.is_none() {
                view.left = ((pos.x - rail.left()) as f64 / scale - seen / 2.0).max(0.0);
                set(app, view);
            }
            let d = Drag { hold: hold.unwrap_or(Hold::All), x: pos.x, view, all };
            ui.data_mut(|x| x.insert_temp(id, d));
        }
        if let Some(d) = drag.filter(|_| r.dragged()) {
            let by = (pos.x - d.x) as f64 / scale;
            let (from, to) = (d.view.left, d.view.left + m.lanes.width() as f64 / d.view.zoom);
            let limits = zoom_limits(m.end, m.fps, m.lanes.width());
            let least = m.lanes.width() as f64 / limits.1;
            let v = match d.hold {
                Hold::All => View { left: (from + by).max(0.0), ..d.view },
                Hold::Left => View::of((from + by).clamp(0.0, to - least), to, m.lanes.width()),
                Hold::Right => View::of(from, (to + by).max(from + least), m.lanes.width()),
            };
            set(app, View { up: m.view.up, down: m.view.down, ..v });
        }
    }
    if drag.is_some() && !ui.input(|i| i.pointer.any_down()) {
        ui.data_mut(|d| d.remove::<Drag>(id));
        ui.ctx().request_repaint();
    }
    if r.double_clicked() {
        app.run("zoom-fit");
    }
}
