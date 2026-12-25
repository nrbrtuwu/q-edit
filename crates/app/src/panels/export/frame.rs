//! What will be in the video: a large picture with the part that is exported, and the first, middle and last one.
use super::Plan;
use crate::App;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn};
use egui::{Align, Color32, CursorIcon, Id, Pos2, Rect, Sense, StrokeKind, TextureHandle, Ui, pos2, vec2};
use qedit_core::{Rect as Part, Sequence, Time, clock};
use qedit_engine::export::{Ask, Frame, Stills};

const NAMES: [&str; 4] = ["First", "Middle", "Last", "Playhead"];
const STRIP: f32 = 92.0;

/// State of the picture: which one is shown, and those that are made.
#[derive(Default)]
pub(super) struct View {
    shown: usize,
    stills: Option<Stills>,
    /// Large ones, then the small ones of the strip.
    pictures: [Option<TextureHandle>; 5],
    /// What each was asked for last.
    asked: [Option<(u64, Time)>; 5],
    error: Option<String>,
    /// The frame when a drag began, and where the mouse was in it.
    grab: Option<(Part, Pos2)>,
}

fn times(app: &App, now: &Plan) -> [Time; 4] {
    let fps = app.ed.project().seq().fps;
    let last = (now.to - fps.frame_dur()).max(now.from);
    let middle = fps.floor(now.from + (now.to - now.from).scale(0.5));
    [now.from, middle.min(last), last, app.playhead]
}

/// Asks for what isn't there yet and takes in what is ready.
fn renew(app: &mut App, times: &[Time; 4]) {
    let (project, revision) = (app.ed.project().clone(), app.ed.revision());
    let seq = project.seq();
    let quiet = app.ed.editing() || app.transport.playing();
    let ctx = app.ctx.clone();
    let v = &mut app.ui.export.view;
    let stills = v.stills.get_or_insert_with(|| Stills::new(move || ctx.request_repaint()));
    for (id, _, made) in stills.take() {
        match made {
            Ok(p) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba);
                let i = id as usize;
                v.pictures[i] = Some(app.ctx.load_texture(format!("still {i}"), image, egui::TextureOptions::LINEAR));
                v.error = None;
            }
            Err(e) => {
                log::warn!("still: {e:#}");
                v.error = Some(e.to_string());
            }
        }
    }
    if quiet {
        return;
    }
    let ask = |id: usize, t: Time, most: f64| {
        let (w, h) = (seq.width as f64, seq.height as f64);
        let k = (most / w.max(h)).min(1.0);
        let even = |v: f64| ((v * k / 2.0).round() as u32 * 2).max(2);
        let frame = Frame { view: Part { x: 0.0, y: 0.0, w, h }, width: even(w), height: even(h) };
        Ask { id: id as u64, project: project.clone(), sequence: seq.id, t, frame }
    };
    let large = times[v.shown];
    let all = [(large, 1280.0), (times[0], 200.0), (times[1], 200.0), (times[2], 200.0), (times[3], 200.0)];
    for (id, (t, most)) in all.into_iter().enumerate() {
        if v.asked[id] != Some((revision, t)) {
            v.asked[id] = Some((revision, t));
            stills.ask(ask(id, t, most));
        }
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, now: &Plan) {
    let t = theme(ui);
    let times = times(app, now);
    renew(app, &times);
    let all = ui.max_rect();
    let (strip, rest) = w::cut_bottom(all, STRIP);
    let (line, rest) = w::cut_bottom(rest, 26.0);
    ui.painter().rect_filled(rest, 0.0, t.window);
    let (width, height) = {
        let s = app.ed.project().seq();
        (s.width as f32, s.height as f32)
    };
    let room = rest.shrink(14.0);
    let k = (room.width() / width).min(room.height() / height).max(0.01);
    let whole = Rect::from_center_size(room.center(), vec2(width, height) * k);
    let v = &app.ui.export.view;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().rect_filled(whole, 0.0, Color32::BLACK);
    // the small one is there sooner
    let fits = |i: usize| v.pictures[i].as_ref();
    if let Some(p) = fits(0).or_else(|| fits(v.shown + 1)) {
        ui.painter().image(p.id(), whole, uv, Color32::WHITE);
    } else if let Some(e) = &v.error {
        w::text_in(ui.painter(), whole, e.as_str(), theme::small(), t.dim, Align::Center);
    } else {
        w::spinner_at(ui, Rect::from_center_size(whole.center(), vec2(24.0, 24.0)), t.dim);
    }
    crop(app, ui, whole, k, now);
    below(app, ui, line, now);
    small(app, ui, strip, &times, width / height);
}

/// The line under the picture: what is cut off, and the way back.
fn below(app: &mut App, ui: &mut Ui, line: Rect, now: &Plan) {
    let t = theme(ui);
    let cropped = app.ed.project().seq().crop.is_some();
    let f = now.frame;
    let text = format!("{} x {}", f.width, f.height);
    w::at(ui, line.shrink2(vec2(12.0, 0.0)), |ui| {
        ui.horizontal_centered(|ui| {
            ui.label(egui::RichText::new(text).font(theme::small()).color(t.dim));
            w::right(ui, |ui| {
                let b = Btn::new("Whole frame").quiet().small().enabled(cropped).help("Exports everything again.");
                if b.show(ui).clicked() {
                    app.ed.edit("Remove crop", |p| p.seq_mut().crop = None);
                }
            });
        });
    });
}

fn small(app: &mut App, ui: &mut Ui, strip: Rect, times: &[Time; 4], shape: f32) {
    let t = theme(ui);
    let width = ((strip.width() - 24.0 - 18.0) / 4.0).clamp(40.0, 110.0);
    let left = strip.center().x - (width * 4.0 + 18.0) / 2.0;
    for (i, name) in NAMES.iter().enumerate() {
        let r = Rect::from_min_size(pos2(left + i as f32 * (width + 6.0), strip.top() + 4.0), vec2(width, 80.0));
        let hit = ui.interact(r, Id::unique("export still").with(i), Sense::click());
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *name));
        let on = app.ui.export.view.shown == i;
        let (picture, text) = w::cut_top(r, 60.0);
        ui.painter().rect_filled(picture, theme::RADIUS, w::react(ui, &hit, t.input, t.control, t.pressed));
        if let Some(p) = &app.ui.export.view.pictures[i + 1] {
            let room = picture.shrink(3.0);
            let h = room.height().min(room.width() / shape);
            let at = Rect::from_center_size(room.center(), vec2(h * shape, h));
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(p.id(), at, uv, Color32::WHITE);
        }
        if on {
            ui.painter().rect_stroke(picture, theme::RADIUS, (1.5, t.accent), StrokeKind::Inside);
        }
        let color = if on { t.text } else { t.dim };
        let label = if width > 90.0 { format!("{name} {}", clock(times[i])) } else { (*name).to_owned() };
        w::text_in(ui.painter(), text, label, theme::small(), color, Align::Center);
        if hit.clicked() {
            app.ui.export.view.shown = i;
        }
    }
}

/// Where a dragged frame ends up. `corner`: None = all of it is moved, else which one (right, bottom).
/// `shape`: width by height that has to stay. `snap`: how near the middle attracts it.
fn dragged(from: Part, by: (f64, f64), corner: Option<(bool, bool)>, shape: Option<f64>, all: (f64, f64), snap: f64) -> Part {
    let Some((right, bottom)) = corner else {
        let one = |at: f64, size: f64, by: f64, all: f64| {
            let to = (at + by).clamp(0.0, all - size);
            let middle = (all - size) / 2.0;
            if (to - middle).abs() < snap { middle } else { to.round() }
        };
        return Part { x: one(from.x, from.w, by.0, all.0), y: one(from.y, from.h, by.1, all.1), ..from };
    };
    // the corner across stays where it is
    let fixed = (if right { from.x } else { from.x + from.w }, if bottom { from.y } else { from.y + from.h });
    let room = (if right { all.0 - fixed.0 } else { fixed.0 }, if bottom { all.1 - fixed.1 } else { fixed.1 });
    let mut w = (from.w + if right { by.0 } else { -by.0 }).clamp(16.0, room.0);
    let mut h = (from.h + if bottom { by.1 } else { -by.1 }).clamp(16.0, room.1);
    if let Some(s) = shape {
        w = w.max(h * s).min(room.0).min(room.1 * s);
        h = w / s;
    } else {
        (w, h) = (w.round(), h.round());
    }
    let (x, y) = (if right { fixed.0 } else { fixed.0 - w }, if bottom { fixed.1 } else { fixed.1 - h });
    Part { x, y, w, h }
}

fn set(seq: &mut Sequence, to: Part) {
    let all = to.x <= 0.5 && to.y <= 0.5 && to.w >= seq.width as f64 - 1.0 && to.h >= seq.height as f64 - 1.0;
    seq.crop = (!all).then_some(to);
}

/// Darkens what is cut off; the frame can be moved, and pulled at its corners.
fn crop(app: &mut App, ui: &mut Ui, whole: Rect, k: f32, now: &Plan) {
    let t = theme(ui);
    let v = now.frame.view;
    let at = |x: f64, y: f64| whole.min + vec2(x as f32, y as f32) * k;
    let r = Rect::from_min_max(at(v.x, v.y), at(v.x + v.w, v.y + v.h));
    let p = ui.painter().with_clip_rect(whole.expand(6.0));
    let shade = Color32::from_black_alpha(165);
    for part in [
        Rect::from_min_max(whole.min, pos2(whole.right(), r.top())),
        Rect::from_min_max(pos2(whole.left(), r.bottom()), whole.max),
        Rect::from_min_max(pos2(whole.left(), r.top()), pos2(r.left(), r.bottom())),
        Rect::from_min_max(pos2(r.right(), r.top()), pos2(whole.right(), r.bottom())),
    ] {
        if part.is_positive() {
            p.rect_filled(part, 0.0, shade);
        }
    }
    let seq = app.ed.project().seq();
    let size = (seq.width as f64, seq.height as f64);
    let shape = app.ui.export.settings.shape.map(|(a, b)| a as f64 / b as f64);
    let id = Id::unique("export crop");
    let mut acts = vec![(None, ui.interact(r, id, Sense::drag()))];
    for (n, corner) in [(false, false), (true, false), (false, true), (true, true)].into_iter().enumerate() {
        let c = pos2(if corner.0 { r.right() } else { r.left() }, if corner.1 { r.bottom() } else { r.top() });
        let hit = ui.interact(Rect::from_center_size(c, vec2(18.0, 18.0)), id.with(n), Sense::drag());
        acts.push((Some(corner), hit));
    }
    let any = ui.rect_contains_pointer(whole.expand(8.0)) || app.ui.export.view.grab.is_some();
    let line = if any { t.accent } else { Color32::from_white_alpha(150) };
    p.rect_stroke(r, 0.0, (1.0, line), StrokeKind::Outside);
    for (corner, hit) in &acts {
        if let Some((right, bottom)) = corner {
            // brackets, as in a viewfinder
            let c = hit.rect.center();
            let (dx, dy) = (if *right { -12.0 } else { 12.0 }, if *bottom { -12.0 } else { 12.0 });
            let stroke = egui::Stroke::new(3.0, if hit.hovered() || hit.dragged() { t.accent } else { Color32::WHITE });
            p.line_segment([c, c + vec2(dx, 0.0)], stroke);
            p.line_segment([c, c + vec2(0.0, dy)], stroke);
        }
        if hit.hovered() || hit.dragged() {
            ui.ctx().set_cursor_icon(match corner {
                None => CursorIcon::Move,
                Some((a, b)) if a == b => CursorIcon::ResizeNwSe,
                _ => CursorIcon::ResizeNeSw,
            });
            w::hint(ui.ctx(), "Drag to choose what is exported. Shift: without catching on the middle.");
        }
    }
    let free = ui.input(|i| i.modifiers.shift);
    for (corner, hit) in acts {
        let mouse = ui.input(|i| i.pointer.interact_pos());
        if hit.drag_started()
            && let Some(m) = ui.input(|i| i.pointer.press_origin()).or(mouse)
        {
            app.ui.export.view.grab = Some((v, m));
            app.ed.begin("Change crop");
        }
        if hit.dragged()
            && !app.drag_cancelled()
            && let (Some((from, start)), Some(m)) = (app.ui.export.view.grab, mouse)
        {
            let by = (m - start) / k;
            let snap = if free { 0.0 } else { 8.0 / k as f64 };
            let to = dragged(from, (by.x as f64, by.y as f64), corner, shape, size, snap);
            app.ed.restart();
            app.ed.live(|p| set(p.seq_mut(), to));
        }
        if hit.drag_stopped() {
            app.ui.export.view.grab = None;
            if !app.drag_cancelled() {
                app.ed.end();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: (f64, f64) = (1920.0, 1080.0);

    #[test]
    fn the_frame_is_moved_and_pulled() {
        let from = Part { x: 600.0, y: 0.0, w: 607.5, h: 1080.0 };
        let shape = Some(9.0 / 16.0);
        let to = dragged(from, (-900.0, 50.0), None, shape, HD, 8.0);
        assert_eq!((to.x, to.y, to.w), (0.0, 0.0, 607.5));
        assert_eq!(dragged(from, (54.0, 0.0), None, shape, HD, 8.0).x, 656.25); // the middle
        assert_eq!(dragged(from, (54.0, 0.0), None, shape, HD, 0.0).x, 654.0);
        // the shape stays, and the corner across, too
        let to = dragged(from, (-300.0, -540.0), Some((true, true)), shape, HD, 0.0);
        assert_eq!((to.x, to.y, to.w, to.h), (600.0, 0.0, 307.5, 307.5 / 9.0 * 16.0));
        let whole = Part { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 };
        let to = dragged(whole, (100.4, 80.0), Some((false, false)), None, HD, 0.0);
        assert_eq!(to, Part { x: 100.0, y: 80.0, w: 1820.0, h: 1000.0 });
        let to = dragged(whole, (5000.0, 0.0), Some((false, false)), None, HD, 0.0);
        assert_eq!((to.x, to.w), (1904.0, 16.0));
    }
}
