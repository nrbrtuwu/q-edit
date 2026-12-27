//! Cropping on the picture: a clip, or the frame of the whole timeline.
use super::Mode;
use super::handles::note;
use super::view::View;
use crate::App;
use crate::theme::{Theme, theme};
use crate::widgets::{self as w, Btn};
use egui::{Color32, CursorIcon, Painter, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Ui, vec2};
use qedit_core::{ClipId, Project, Prop, Rect as Part};
use qedit_render::{Place, clip_place};

/// Shapes the box can be kept in; 0 = that of the whole picture.
const SHAPES: &[(Option<f64>, &str)] = &[
    (None, "Free"),
    (Some(0.0), "Original"),
    (Some(16.0 / 9.0), "16:9"),
    (Some(9.0 / 16.0), "9:16"),
    (Some(1.0), "1:1"),
    (Some(4.0 / 5.0), "4:5"),
];

/// Left, top, right, bottom.
type Box4 = [f64; 4];

/// A crop box being dragged: which edges move (-1 left / top, 1 right / bottom; 0, 0 = the whole box).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grab {
    edges: (i8, i8),
    was: Box4,
    from: (f64, f64),
}

/// The box after a drag by `d`. It stays in `room`, keeps its shape if it has one, and what isn't dragged stays put.
fn resize(b: Box4, edges: (i8, i8), d: (f64, f64), room: Box4, shape: Option<f64>, least: f64) -> Box4 {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    if edges == (0, 0) {
        let x = (b[0] + d.0).clamp(room[0], (room[2] - w).max(room[0]));
        let y = (b[1] + d.1).clamp(room[1], (room[3] - h).max(room[1]));
        return [x, y, x + w, y + h];
    }
    // the room there is from the side that stays, or from the middle when neither moves
    let most = |g: i8, a: f64, z: f64, from: f64, to: f64| match g {
        1 => to - a,
        -1 => z - from,
        _ => 2.0 * ((a + z) / 2.0 - from).min(to - (a + z) / 2.0),
    };
    let (mw, mh) = (most(edges.0, b[0], b[2], room[0], room[2]), most(edges.1, b[1], b[3], room[1], room[3]));
    let mut nw = (w + edges.0 as f64 * d.0).clamp(least.min(mw), mw);
    let mut nh = (h + edges.1 as f64 * d.1).clamp(least.min(mh), mh);
    if let Some(s) = shape {
        nw = match edges {
            (0, _) => nh * s,
            (_, 0) => nw,
            _ => nw.max(nh * s),
        };
        nw = nw.min(mw).min(mh * s);
        nh = nw / s;
    }
    let put = |g: i8, a: f64, z: f64, n: f64| match g {
        1 => (a, a + n),
        -1 => (z - n, z),
        _ => ((a + z - n) / 2.0, (a + z + n) / 2.0),
    };
    let ((l, r), (t, btm)) = (put(edges.0, b[0], b[2], nw), put(edges.1, b[1], b[3], nh));
    [l, t, r, btm]
}

/// The largest box of a shape, around the middle of the present one as far as the room allows.
fn shaped(b: Box4, room: Box4, shape: f64) -> Box4 {
    let (rw, rh) = (room[2] - room[0], room[3] - room[1]);
    let w = rw.min(rh * shape);
    let h = w / shape;
    let x = ((b[0] + b[2] - w) / 2.0).clamp(room[0], (room[2] - w).max(room[0]));
    let y = ((b[1] + b[3] - h) / 2.0).clamp(room[1], (room[3] - h).max(room[1]));
    [x, y, x + w, y + h]
}

/// What is being cropped: its place in the frame, the box and the room, from the middle of the picture.
struct Work {
    place: Place,
    now: Box4,
    room: Box4,
}

fn at_work(app: &App) -> Option<Work> {
    let p = app.ed.project();
    let s = p.seq();
    match app.ui.viewer.mode {
        Mode::Move | Mode::Pen(_) => None,
        Mode::CropFrame => {
            let (w, h) = (s.width as f64, s.height as f64);
            let place = Place { x: w / 2.0, y: h / 2.0, w, h, turn: 0.0 };
            let c = s.crop.unwrap_or(Part { x: 0.0, y: 0.0, w, h });
            let now = [c.x - w / 2.0, c.y - h / 2.0, c.x + c.w - w / 2.0, c.y + c.h - h / 2.0];
            Some(Work { place, now, room: [-w / 2.0, -h / 2.0, w / 2.0, h / 2.0] })
        }
        Mode::CropClip(id) => {
            let place = clip_place(p, s.id, id, app.playhead)?;
            let c = s.clip(id)?;
            let get = |x: Prop| c.get(x, app.playhead) / 100.0;
            let (w, h) = (place.w, place.h);
            let now = [
                (get(Prop::CropL) - 0.5) * w,
                (get(Prop::CropT) - 0.5) * h,
                (0.5 - get(Prop::CropR)) * w,
                (0.5 - get(Prop::CropB)) * h,
            ];
            Some(Work { place, now, room: [-w / 2.0, -h / 2.0, w / 2.0, h / 2.0] })
        }
    }
}

fn set(app: &App, p: &mut Project, k: &Work, b: Box4) {
    let (w, h) = (k.place.w.max(1.0), k.place.h.max(1.0));
    match app.ui.viewer.mode {
        Mode::Move | Mode::Pen(_) => {}
        Mode::CropFrame => {
            // encoders want even numbers
            let even = |v: f64| (v / 2.0).round() * 2.0;
            let (x, y) = (even(b[0] + w / 2.0), even(b[1] + h / 2.0));
            let (cw, ch) = (even(b[2] - b[0]).clamp(2.0, w - x), even(b[3] - b[1]).clamp(2.0, h - y));
            let all = (x, y, cw, ch) == (0.0, 0.0, w, h);
            let s = p.seq_mut();
            s.crop = (!all).then_some(Part { x, y, w: cw, h: ch });
            // a size chosen for another shape would squeeze the picture
            s.out_size = s.out_size.filter(|o| (o.0 as f64 / o.1.max(1) as f64 - cw / ch).abs() < 0.01);
        }
        Mode::CropClip(id) => {
            let t = app.playhead;
            if let Some(c) = p.seq_mut().clip_mut(id) {
                let at = c.source_time(t);
                let share = |v: f64| (v.clamp(0.0, 1.0) * 1e4).round() / 100.0;
                c.props.set(Prop::CropL, at, share(b[0] / w + 0.5));
                c.props.set(Prop::CropT, at, share(b[1] / h + 0.5));
                c.props.set(Prop::CropR, at, share(0.5 - b[2] / w));
                c.props.set(Prop::CropB, at, share(0.5 - b[3] / h));
            }
        }
    }
}

/// Starts cropping a clip.
pub fn begin(app: &mut App, id: ClipId) {
    let s = app.ed.project().seq();
    let picture = s.clip(id).is_some_and(|c| {
        use qedit_core::Source::*;
        matches!(c.source, Media { .. } | Solid { .. } | Sequence { .. })
    });
    if !picture || clip_place(app.ed.project(), s.id, id, app.playhead).is_none() {
        app.toasts.info("Pictures, videos and colours can be cropped. Move the playhead onto the clip first.");
        return;
    }
    app.pause();
    app.sel.clips.remove(id);
    app.sel.clips.add(id);
    app.ui.viewer.start(Mode::CropClip(id));
}

/// Whether the mode still makes sense; else it ends by itself.
pub fn check(app: &mut App) {
    if !matches!(app.ui.viewer.mode, Mode::Move | Mode::Pen(_)) && at_work(app).is_none() {
        app.ui.viewer.mode = Mode::Move;
    }
}

fn shape(app: &App, k: &Work) -> Option<f64> {
    app.ui.viewer.shape.map(|s| if s == 0.0 { k.place.w / k.place.h.max(1.0) } else { s })
}

const GRIPS: [(i8, i8); 8] = [(-1, -1), (1, -1), (1, 1), (-1, 1), (0, -1), (1, 0), (0, 1), (-1, 0)];

fn grip(k: &Work, e: (i8, i8), view: &View) -> Pos2 {
    let at = |g: i8, a: f64, z: f64| match g {
        -1 => a,
        1 => z,
        _ => (a + z) / 2.0,
    };
    let (x, y) = k.place.to_frame(at(e.0, k.now[0], k.now[2]), at(e.1, k.now[1], k.now[3]));
    view.to_screen((x, y))
}

/// The mouse on the picture while cropping.
pub fn interact(app: &mut App, ui: &Ui, r: &Response, view: &View) {
    let Some(k) = at_work(app) else { return };
    let Some(mouse) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let to = view.to_frame(mouse);
    let to = k.place.from_frame(to.0, to.1);
    let near = GRIPS.into_iter().find(|e| (grip(&k, *e, view) - mouse).length() < 11.0);
    let inside = (k.now[0]..=k.now[2]).contains(&to.0) && (k.now[1]..=k.now[3]).contains(&to.1);
    // anywhere along an edge will do
    let reach = 7.0 / view.k;
    let edge = |v: f64, a: f64, z: f64| match () {
        _ if (v - a).abs() < reach => -1,
        _ if (v - z).abs() < reach => 1,
        _ => 0,
    };
    let grown = (k.now[0] - reach..=k.now[2] + reach).contains(&to.0)
        && (k.now[1] - reach..=k.now[3] + reach).contains(&to.1);
    let on_edge = Some((edge(to.0, k.now[0], k.now[2]), edge(to.1, k.now[1], k.now[3])));
    let over = near.or(on_edge.filter(|e| grown && *e != (0, 0))).or(inside.then_some((0, 0)));
    let primary = egui::PointerButton::Primary;
    if r.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
        app.ui.viewer.crop = over.map(|edges| Grab { edges, was: k.now, from: to });
    }
    let Some(g) = app.ui.viewer.crop else {
        if let Some(e) = over.filter(|_| r.contains_pointer()) {
            ui.ctx().set_cursor_icon(cursor(e));
        }
        return;
    };
    ui.ctx().set_cursor_icon(cursor(g.edges));
    if r.drag_started_by(primary) {
        app.ed.begin("Crop");
    }
    if r.dragged_by(primary) && !app.drag_cancelled() {
        let mut d = (to.0 - g.from.0, to.1 - g.from.1);
        let shape = shape(app, &k);
        if !ui.input(|i| i.modifiers.alt) {
            d = snapped(&g, d, &k.room, 6.0 / view.k);
        }
        let b = resize(g.was, g.edges, d, k.room, shape, 8.0f64.min(k.place.w).min(k.place.h));
        if b != k.now {
            let mut p = (**app.ed.project()).clone();
            set(app, &mut p, &k, b);
            app.ed.live(|q| *q = p);
        }
    }
    if ui.input(|i| !i.pointer.primary_down()) {
        if !app.drag_cancelled() {
            app.ed.end();
        }
        app.ui.viewer.crop = None;
    }
}

/// Edges and the middle of the box stick to those of the picture.
fn snapped(g: &Grab, d: (f64, f64), room: &Box4, reach: f64) -> (f64, f64) {
    let one = |edge: i8, a: f64, z: f64, d: f64, from: f64, to: f64| {
        let lines = [from, (from + to) / 2.0, to];
        let points = match edge {
            -1 => vec![a],
            1 => vec![z],
            _ => vec![a, (a + z) / 2.0, z],
        };
        let all = points.iter().flat_map(|p| lines.iter().map(move |l| l - (p + d)));
        let best = all.filter(|s| s.abs() < reach).min_by(|a, b| a.abs().total_cmp(&b.abs()));
        d + best.unwrap_or(0.0)
    };
    (
        one(g.edges.0, g.was[0], g.was[2], d.0, room[0], room[2]),
        one(g.edges.1, g.was[1], g.was[3], d.1, room[1], room[3]),
    )
}

fn cursor(e: (i8, i8)) -> CursorIcon {
    match e {
        (0, 0) => CursorIcon::Move,
        (_, 0) => CursorIcon::ResizeHorizontal,
        (0, _) => CursorIcon::ResizeVertical,
        (a, b) if a == b => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

/// Darkens what is cut away and draws the box with its grips.
pub fn draw(app: &App, p: &Painter, view: &View, t: &Theme) {
    let Some(k) = at_work(app) else { return };
    let quad = |b: Box4| {
        [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|(x, y)| {
            let q = k.place.to_frame(x, y);
            view.to_screen(q)
        })
    };
    let (r, b) = (k.room, k.now);
    for part in [
        [r[0], r[1], r[2], b[1]],
        [r[0], b[3], r[2], r[3]],
        [r[0], b[1], b[0], b[3]],
        [b[2], b[1], r[2], b[3]],
    ] {
        if part[2] - part[0] > 0.0 && part[3] - part[1] > 0.0 {
            p.add(Shape::convex_polygon(quad(part).to_vec(), Color32::from_black_alpha(150), Stroke::NONE));
        }
    }
    let q = quad(b);
    let mid = |a: usize, z: usize, s: f32| q[a] + (q[z] - q[a]) * s;
    if app.ui.viewer.crop.is_some() {
        // thirds help while the box moves
        for s in [1.0 / 3.0, 2.0 / 3.0] {
            let faint = Stroke::new(1.0, Color32::from_white_alpha(90));
            p.line_segment([mid(0, 1, s), mid(3, 2, s)], faint);
            p.line_segment([mid(0, 3, s), mid(1, 2, s)], faint);
        }
    }
    p.add(Shape::closed_line(q.to_vec(), Stroke::new(3.0, Color32::from_black_alpha(90))));
    p.add(Shape::closed_line(q.to_vec(), Stroke::new(1.5, Color32::WHITE)));
    for e in GRIPS {
        let c = grip(&k, e, view);
        p.rect(
            Rect::from_center_size(c, vec2(9.0, 9.0)),
            2.0,
            Color32::WHITE,
            Stroke::new(1.25, t.accent),
            StrokeKind::Middle,
        );
    }
    if app.ui.viewer.crop.is_some()
        && let Some(mouse) = p.ctx().input(|i| i.pointer.latest_pos())
    {
        note(p, view.area, mouse, &format!("{:.0} × {:.0}", b[2] - b[0], b[3] - b[1]), t);
    }
}

/// The bar shown while cropping: shape, back to the whole picture, done.
pub fn bar(app: &mut App, ui: &mut Ui) {
    let Some(k) = at_work(app) else { return };
    let t = theme(ui);
    let whole = app.ui.viewer.mode == Mode::CropFrame;
    let wide = ui.max_rect().width() > 560.0;
    if wide {
        ui.label(if whole { "Crop the frame" } else { "Crop the clip" });
        w::gap(ui);
    }
    let mut shape = app.ui.viewer.shape;
    let changed = if wide {
        w::segmented(ui, &mut shape, SHAPES).changed()
    } else {
        w::combo(ui, &mut shape, SHAPES).changed()
    };
    if changed {
        app.ui.viewer.shape = shape;
        if let Some(s) = self::shape(app, &k) {
            let mut p = (**app.ed.project()).clone();
            set(app, &mut p, &k, shaped(k.now, k.room, s));
            app.ed.edit("Crop", |q| *q = p);
        }
    }
    let size = format!("{:.0} × {:.0}", k.now[2] - k.now[0], k.now[3] - k.now[1]);
    if ui.available_width() > 250.0 {
        ui.label(egui::RichText::new(size).color(t.dim));
    }
    w::right(ui, |ui| {
        if Btn::new("Done").primary().keys("Enter").show(ui).clicked() {
            app.ui.viewer.mode = Mode::Move;
        }
        let name = if whole { "Whole frame" } else { "Whole picture" };
        if Btn::new(name).enabled(k.now != k.room).show(ui).clicked() {
            app.ui.viewer.shape = None;
            let mut p = (**app.ed.project()).clone();
            set(app, &mut p, &k, k.room);
            app.ed.edit("Remove crop", |q| *q = p);
        }
    });
}

/// The project without the crop that is being changed, so that all of the picture can be seen.
pub fn uncropped(p: &Project, id: ClipId) -> Project {
    let mut p = p.clone();
    if let Some(c) = p.seq_mut().clip_mut(id) {
        [Prop::CropL, Prop::CropT, Prop::CropR, Prop::CropB].into_iter().for_each(|x| c.props.reset(x));
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Box4 = [0.0, 0.0, 200.0, 100.0];

    #[test]
    fn a_box_stays_in_the_room_and_in_shape() {
        let b = [50.0, 20.0, 150.0, 80.0];
        assert_eq!(resize(b, (0, 0), (100.0, -50.0), ROOM, None, 8.0), [100.0, 0.0, 200.0, 60.0]);
        assert_eq!(resize(b, (1, 0), (500.0, 3.0), ROOM, None, 8.0), [50.0, 20.0, 200.0, 80.0]);
        assert_eq!(resize(b, (-1, 1), (500.0, 10.0), ROOM, None, 8.0), [142.0, 20.0, 150.0, 90.0]);
        // 1:1 from the lower right corner: as far as the room below allows
        assert_eq!(resize(b, (1, 1), (0.0, 50.0), ROOM, Some(1.0), 8.0), [50.0, 20.0, 130.0, 100.0]);
        // a side keeps the middle of the other direction
        assert_eq!(resize(b, (1, 0), (-60.0, 0.0), ROOM, Some(1.0), 8.0), [50.0, 30.0, 90.0, 70.0]);
        assert_eq!(shaped(b, ROOM, 1.0), [50.0, 0.0, 150.0, 100.0]);
        assert_eq!(shaped([0.0, 0.0, 20.0, 20.0], ROOM, 1.0), [0.0, 0.0, 100.0, 100.0]);
    }
}
