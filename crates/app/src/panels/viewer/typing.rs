//! Typing on the picture. An invisible text field takes the keys; what is seen is the text as it is rendered, with a
//! cursor and a selection drawn where the text engine says the letters are.
use super::handles::{text_marks, text_place};
use super::view::View;
use crate::App;
use crate::theme::theme;
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, Context, CursorIcon, Frame, Id, Key, Modifiers, Rect, Response, Shape, Stroke, TextEdit, Ui, vec2};
use qedit_core::{Clip, ClipId};
use qedit_render::clip_place;

/// A text being edited.
#[derive(Clone, Copy, Debug)]
pub struct Typing {
    pub clip: ClipId,
    /// Everything is selected and the keyboard asked for in the first frame.
    fresh: bool,
    /// When the cursor moved last: it doesn't blink right after.
    moved: f64,
    last: (usize, usize),
}

fn field() -> Id {
    Id::unique("typing on the picture")
}

/// Starts editing a text clip in place.
pub fn begin(app: &mut App, ctx: &Context, clip: ClipId) {
    app.pause();
    app.ui.viewer.grab = None;
    app.ui.viewer.start(super::Mode::Move);
    app.ed.begin("Edit text");
    app.ui.viewer.text = Some(Typing { clip, fresh: true, moved: 0.0, last: (0, 0) });
    ctx.request_repaint();
}

/// Ends it; what was typed stays, as one step.
pub fn end(app: &mut App, ctx: &Context) {
    if app.ui.viewer.text.take().is_some() {
        app.ed.end();
        ctx.memory_mut(|m| m.surrender_focus(field()));
    }
}

fn cursor(ctx: &Context) -> (usize, usize) {
    let state = egui::text_edit::TextEditState::load(ctx, field());
    state.and_then(|s| s.cursor.char_range()).map_or((0, 0), |r| (r.secondary.index.0, r.primary.index.0))
}

fn set_cursor(ctx: &Context, from: usize, to: usize) {
    let mut s = egui::text_edit::TextEditState::load(ctx, field()).unwrap_or_default();
    let mut range = CCursorRange::two(CCursor::new(from), CCursor::new(to));
    (range.secondary, range.primary) = (CCursor::new(from), CCursor::new(to));
    s.cursor.set_char_range(Some(range));
    s.store(ctx, field());
}

/// Takes the keys and the mouse. `r` is the whole picture.
pub fn interact(app: &mut App, ui: &mut Ui, r: &Response, view: &View) {
    let Some(mut st) = app.ui.viewer.text else { return };
    let ctx = ui.ctx().clone();
    let p = app.ed.project().clone();
    let clip = p.seq().clip(st.clip);
    let place = clip_place(&p, p.active, st.clip, app.playhead);
    let (Some(text), Some(place)) = (clip.and_then(Clip::text), place) else { return end(app, &ctx) };
    if !app.ed.editing() {
        // something else ended the step, undo for example
        app.ed.begin("Edit text");
    }
    let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|_| r.contains_pointer());
    if let Some(mouse) = mouse {
        let at = view.to_frame(mouse);
        let (x, y) = place.from_frame(at.0, at.1);
        let near = 14.0 / view.k;
        let inside = x.abs() <= place.w / 2.0 + near && y.abs() <= place.h / 2.0 + near;
        if inside {
            ctx.set_cursor_icon(CursorIcon::Text);
        }
        let (pressed, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        if pressed && !inside && !st.fresh {
            return end(app, &ctx);
        }
        if inside
            && down
            && !st.fresh
            && let Some(i) = text_place(app, st.clip, at)
        {
            let from = if pressed && !ui.input(|i| i.modifiers.shift) { i } else { cursor(&ctx).0 };
            set_cursor(&ctx, from, i);
            ctx.memory_mut(|m| m.request_focus(field()));
        }
        if r.double_clicked() && inside && !st.fresh {
            let chars: Vec<char> = text.text.chars().collect();
            let i = cursor(&ctx).1.min(chars.len());
            let a = chars[..i].iter().rposition(|c| c.is_whitespace()).map_or(0, |a| a + 1);
            let b = chars[i..].iter().position(|c| c.is_whitespace()).map_or(chars.len(), |b| i + b);
            set_cursor(&ctx, a, b);
        }
    }
    if st.fresh {
        set_cursor(&ctx, 0, text.text.chars().count());
        ctx.memory_mut(|m| m.request_focus(field()));
    }
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        return end(app, &ctx);
    }
    let mut now = text.text.clone();
    let at = text_marks(app, st.clip, cursor(&ctx)).map_or(view.area.center(), |m| view.to_screen(m.1[0]));
    let rect = Rect::from_min_size(at.clamp(view.area.min, view.area.max - vec2(3.0, 3.0)), vec2(2.0, 2.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect);
    let v = child.visuals_mut();
    v.text_cursor.stroke = Stroke::NONE;
    v.selection.bg_fill = Color32::TRANSPARENT;
    v.selection.stroke = Stroke::NONE;
    let edit = TextEdit::multiline(&mut now)
        .id(field())
        .frame(Frame::NONE)
        .text_color(Color32::TRANSPARENT)
        .desired_width(f32::INFINITY)
        .show(&mut child);
    let out = edit.response.response;
    out.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, "Text on the picture"));
    if now != text.text {
        let id = st.clip;
        app.ed.live(|p| {
            if let Some(t) = p.seq_mut().clip_mut(id).and_then(Clip::text_mut) {
                t.text = now;
            }
        });
    }
    if out.lost_focus() && !st.fresh {
        return end(app, &ctx);
    }
    let (time, now) = (ui.input(|i| i.time), cursor(&ctx));
    if now != st.last {
        (st.last, st.moved) = (now, time);
    }
    st.fresh = false;
    app.ui.viewer.text = Some(st);
}

/// The selection and the blinking cursor.
pub fn draw(app: &App, ui: &Ui, view: &View) {
    let Some(st) = app.ui.viewer.text else { return };
    let (t, p) = (theme(ui), ui.painter().with_clip_rect(view.area));
    let range = cursor(ui.ctx());
    let Some((marks, line, _)) = text_marks(app, st.clip, range) else { return };
    for q in marks {
        let q = q.map(|c| view.to_screen(c)).to_vec();
        p.add(Shape::convex_polygon(q, t.accent.gamma_multiply(0.4), Stroke::NONE));
    }
    let since = ui.input(|i| i.time) - st.moved;
    if (since * 1.6) as i64 % 2 == 0 || since < 0.5 {
        let line = line.map(|c| view.to_screen(c));
        p.line_segment(line, Stroke::new(3.5, Color32::from_black_alpha(150)));
        p.line_segment(line, Stroke::new(1.75, Color32::WHITE));
    }
    ui.ctx().request_repaint_after_secs(0.3);
}
