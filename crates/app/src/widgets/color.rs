//! Choosing colours: a swatch that opens a picker.
use super::*;
use egui::{Mesh, Popup, PopupCloseBehavior};
use qedit_core::Color;

/// Hue 0..360, saturation and value 0..1.
fn to_hsv(c: Color) -> [f32; 3] {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = match d {
        0.0 => 0.0,
        _ if max == r => 60.0 * ((g - b) / d).rem_euclid(6.0),
        _ if max == g => 60.0 * ((b - r) / d + 2.0),
        _ => 60.0 * ((r - g) / d + 4.0),
    };
    [h, if max == 0.0 { 0.0 } else { d / max }, max]
}

fn from_hsv([h, s, v]: [f32; 3], a: u8) -> Color {
    let f = |n: f32| {
        let k = (n + h / 60.0).rem_euclid(6.0);
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    Color { r: f(5.0), g: f(3.0), b: f(1.0), a }
}

/// An area filled from left to right.
fn blend_x(p: &Painter, rect: Rect, colors: &[Color32]) {
    let mut m = Mesh::default();
    let n = (colors.len() - 1) as f32;
    for (i, c) in colors.iter().enumerate() {
        let x = egui::lerp(rect.x_range(), i as f32 / n);
        m.colored_vertex(pos2(x, rect.top()), *c);
        m.colored_vertex(pos2(x, rect.bottom()), *c);
        if i > 0 {
            let k = i as u32 * 2;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k, k + 1);
        }
    }
    p.add(m);
}

/// A colour as a small area to click on, which opens a picker with hue, brightness, hex, the colours used last and an
/// eyedropper. `alpha`: also lets people choose how see-through it is.
pub fn swatch(ui: &mut Ui, color: &mut Color, name: &str, alpha: bool) -> Edit {
    let t = theme(ui);
    let (rect, mut r) = ui.allocate_exact_size(vec2(40.0, t.row), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColorWell, ui.is_enabled(), name));
    let inner = rect.shrink2(vec2(0.0, 2.0));
    paint_color(ui.painter(), inner, *color, &t);
    let line = theme::mix(t.line, t.dim, fade(ui, r.id.with("hover"), r.hovered()));
    ui.painter().rect_stroke(inner, theme::RADIUS, Stroke::new(1.0, line), StrokeKind::Inside);
    focus_ring(ui, &r, inner, theme::RADIUS);
    let mut edit = Edit { response: r.clone(), started: false, changed: false, ended: false };
    if let Some(c) = picked_color(ui, r.id) {
        *color = Color { a: color.a, ..c };
        (edit.started, edit.changed, edit.ended) = (true, true, true);
        remember(ui.ctx(), *color);
    }
    let popup = Popup::from_toggle_button_response(&r)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(theme::popup_frame(&t));
    let shown = popup.show(|ui| picker(ui, color, alpha, r.id));
    if let Some(shown) = shown {
        let inner = shown.inner;
        (edit.started, edit.changed, edit.ended) =
            (edit.started || inner.started, edit.changed || inner.changed, edit.ended || inner.ended);
    }
    if edit.changed {
        r.mark_changed();
    }
    edit.response = tip(r, name, "", "");
    edit
}

fn paint_color(p: &Painter, rect: Rect, c: Color, t: &Theme) {
    if c.a < 255 {
        p.rect_filled(rect, theme::RADIUS, t.dim);
        let s = rect.height() / 2.0;
        for i in 0..(rect.width() / s).ceil() as usize {
            let at = pos2(rect.left() + i as f32 * s, rect.top() + if i % 2 == 0 { 0.0 } else { s });
            p.rect_filled(Rect::from_min_size(at, vec2(s, s)).intersect(rect), 0.0, t.pressed);
        }
    }
    p.rect_filled(rect, theme::RADIUS, theme::color(c));
}

fn remember(ctx: &Context, c: Color) {
    kept(ctx, |k| {
        k.colors.retain(|o| *o != c);
        k.colors.insert(0, c);
        k.colors.truncate(16);
    });
}

/// The picker on its own, for panels that show one all the time. `id` is for the eyedropper.
pub fn picker(ui: &mut Ui, color: &mut Color, alpha: bool, id: Id) -> Edit {
    const W: f32 = 216.0;
    let t = theme(ui);
    ui.set_width(W);
    ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
    let before = *color;
    // hue and saturation get lost in black and grey, so they are kept next to the colour
    let state_id = id.with("hsv");
    let mut hsv = ui.data(|d| d.get_temp::<[f32; 3]>(state_id)).filter(|h| {
        let c = from_hsv(*h, before.a);
        c == before
    });
    let mut hsv = hsv.take().unwrap_or_else(|| to_hsv(before));
    let (mut started, mut ended) = (false, false);

    let (area, r) = ui.allocate_exact_size(vec2(W, 136.0), Sense::drag());
    let pure = theme::color(from_hsv([hsv[0], 1.0, 1.0], 255));
    blend_x(ui.painter(), area, &[Color32::WHITE, pure]);
    let mut m = Mesh::default();
    m.colored_vertex(area.left_top(), Color32::TRANSPARENT);
    m.colored_vertex(area.right_top(), Color32::TRANSPARENT);
    m.colored_vertex(area.left_bottom(), Color32::BLACK);
    m.colored_vertex(area.right_bottom(), Color32::BLACK);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    ui.painter().add(m);
    if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged()) {
        hsv[1] = ((p.x - area.left()) / area.width()).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((p.y - area.top()) / area.height()).clamp(0.0, 1.0);
    }
    (started, ended) = (started || r.drag_started(), ended || r.drag_stopped());
    let at = pos2(egui::lerp(area.x_range(), hsv[1]), egui::lerp(area.y_range(), 1.0 - hsv[2]));
    let clip = ui.painter().with_clip_rect(area.expand(6.0));
    clip.circle(at, 5.5, theme::color(from_hsv(hsv, 255)), Stroke::new(2.0, Color32::WHITE));
    clip.circle_stroke(at, 6.8, Stroke::new(0.8, Color32::from_black_alpha(140)));

    let mut bar = |ui: &mut Ui, colors: &[Color32], value: &mut f32, checks: bool| {
        let (rect, r) = ui.allocate_exact_size(vec2(W, 12.0), Sense::drag());
        if checks {
            paint_color(ui.painter(), rect, Color { r: 0, g: 0, b: 0, a: 0 }, &t);
        }
        blend_x(ui.painter(), rect, colors);
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged()) {
            *value = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        }
        (started, ended) = (started || r.drag_started(), ended || r.drag_stopped());
        let x = egui::lerp(rect.left() + 2.0..=rect.right() - 2.0, *value);
        let knob = Rect::from_center_size(pos2(x, rect.center().y), vec2(5.0, 16.0));
        ui.painter().rect(
            knob,
            2.0,
            Color32::WHITE,
            Stroke::new(1.0, Color32::from_black_alpha(140)),
            StrokeKind::Outside,
        );
    };
    let rainbow: Vec<Color32> =
        (0..=12).map(|i| theme::color(from_hsv([i as f32 * 30.0, 1.0, 1.0], 255))).collect();
    let mut hue = hsv[0] / 360.0;
    bar(ui, &rainbow, &mut hue, false);
    hsv[0] = hue.min(0.9999) * 360.0;
    let mut a = before.a as f32 / 255.0;
    if alpha {
        let solid = theme::color(from_hsv(hsv, 255));
        bar(ui, &[solid.gamma_multiply(0.0), solid], &mut a, true);
    }
    if from_hsv(hsv, 255) != (Color { a: 255, ..before }) || (a * 255.0).round() as u8 != before.a {
        *color = from_hsv(hsv, (a * 255.0).round() as u8);
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(vec2(t.row, t.row), Sense::hover());
        paint_color(ui.painter(), rect, *color, &t);
        let hex_id = id.with("hex");
        let mut text: String = ui.data(|d| d.get_temp(hex_id)).unwrap_or_else(|| String::from(*color));
        let r = text_field_sized(ui, &mut text, "#rrggbb", W - 2.0 * (t.row + 8.0));
        if r.has_focus() {
            if let Some(c) = Color::hex(&text).filter(|c| r.changed() && *c != *color) {
                *color = if alpha { c } else { Color { a: 255, ..c } };
                (started, ended) = (true, true);
            }
            ui.data_mut(|d| d.insert_temp(hex_id, text));
        } else {
            ui.data_mut(|d| d.remove_temp::<String>(hex_id));
        }
        let pick =
            IconBtn::new(Icon::Eyedropper, "Pick from the picture").help("Then click a spot in the viewer.");
        if pick.show(ui).clicked() {
            ui.data_mut(|d| d.insert_temp(Id::unique("eyedropper"), id));
        }
    });
    let recent = kept(ui.ctx(), |k| k.colors.clone());
    if !recent.is_empty() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for c in recent.iter().take(9) {
                let (rect, r) = ui.allocate_exact_size(vec2(20.4, 18.0), Sense::click());
                paint_color(ui.painter(), rect, *c, &t);
                let line = Stroke::new(1.0, if r.hovered() { t.text } else { t.line });
                ui.painter().rect_stroke(rect, theme::RADIUS, line, StrokeKind::Inside);
                if r.clicked() && *c != *color {
                    *color = if alpha { *c } else { Color { a: 255, ..*c } };
                    (started, ended) = (true, true);
                }
            }
        });
    }
    let changed = *color != before;
    ui.data_mut(|d| {
        d.insert_temp(
            state_id,
            if changed && from_hsv(hsv, color.a) != *color { to_hsv(*color) } else { hsv },
        )
    });
    if ended {
        remember(ui.ctx(), *color);
    }
    let response = ui.response();
    Edit { started, changed, ended, response }
}

/// Whether somebody pressed the eyedropper and is about to click into the picture. The viewer then shows a cross and
/// calls [`pick_color`] with the colour under the mouse, or None for Esc.
pub fn eyedropper(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Id>(Id::unique("eyedropper")).is_some())
}

/// Ends the eyedropper: the control that asked for it takes this colour.
pub fn pick_color(ctx: &Context, c: Option<Color>) {
    let me = Id::unique("eyedropper");
    let id = ctx.data(|d| d.get_temp::<Id>(me));
    ctx.data_mut(|d| d.remove::<Id>(me));
    if let (Some(id), Some(c)) = (id, c) {
        ctx.data_mut(|d| d.insert_temp(id.with("picked"), c));
        ctx.request_repaint();
    }
}

fn picked_color(ui: &Ui, id: Id) -> Option<Color> {
    let id = id.with("picked");
    let c = ui.data(|d| d.get_temp(id));
    if c.is_some() {
        ui.data_mut(|d| d.remove::<Color>(id));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_and_back() {
        for c in [0x000000, 0xffffff, 0x4c8dff, 0xff0000, 0x00ff01, 0x123456, 0x808080, 0xfedcba] {
            let c = Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
            assert_eq!(from_hsv(to_hsv(c), 255), c);
        }
    }
}
