//! A colour wheel: a disc whose puck pushes the colour towards a hue.
use crate::theme::theme;
use egui::{Color32, Pos2, Response, Sense, Stroke, Ui, Vec2, vec2};

/// Offsets of red, green and blue at the rim of the disc.
const REACH: f64 = 0.5;
/// Where red, green and blue lie, in degrees anticlockwise from the right.
const HUES: [f64; 3] = [105.0, 225.0, 345.0];

/// The puck (x right, y up, the rim at 1) of three channel offsets; their common part doesn't show.
pub fn puck(rgb: [f64; 3]) -> [f64; 2] {
    let mut at = [0.0; 2];
    for (v, hue) in rgb.iter().zip(HUES) {
        at[0] += v * hue.to_radians().cos() / (1.5 * REACH);
        at[1] += v * hue.to_radians().sin() / (1.5 * REACH);
    }
    at
}

/// The channel offsets of a puck, held inside the disc.
pub fn offsets(at: [f64; 2]) -> [f64; 3] {
    let far = at[0].hypot(at[1]).max(1.0);
    HUES.map(|h| REACH * (at[0] * h.to_radians().cos() + at[1] * h.to_radians().sin()) / far)
}

/// Draws the wheel. A drag senses as usual; the caller moves the puck by `drag_delta`.
pub fn disc(ui: &mut Ui, name: &str, side: f32, rgb: [f64; 3]) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
    let t = theme(ui);
    let p = ui.painter();
    let (c, rad) = (rect.center(), side / 2.0 - 2.0);
    p.circle_filled(c, rad, t.input);
    // the ring of hues
    let steps = 96;
    let point = |i: usize, r: f32| -> Pos2 {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        c + vec2(a.cos(), -a.sin()) * r
    };
    for i in 0..steps {
        let a = i as f64 / steps as f64 * 360.0;
        let channel = HUES.map(|h| (110.0 + 90.0 * (a - h).to_radians().cos()) as u8);
        let color = Color32::from_rgb(channel[0], channel[1], channel[2]);
        p.line_segment([point(i, rad - 2.0), point(i + 1, rad - 2.0)], Stroke::new(4.0, color));
    }
    let line = Stroke::new(1.0, t.faint.gamma_multiply(0.5));
    p.line_segment([c - vec2(rad - 6.0, 0.0), c + vec2(rad - 6.0, 0.0)], line);
    p.line_segment([c - vec2(0.0, rad - 6.0), c + vec2(0.0, rad - 6.0)], line);
    let at = puck(rgb);
    let far = at[0].hypot(at[1]).max(1.0);
    let at = c + vec2((at[0] / far) as f32, (-at[1] / far) as f32) * (rad - 6.0);
    let lit = r.hovered() || r.dragged() || r.has_focus();
    p.line_segment([c, at], Stroke::new(1.0, t.dim));
    p.circle_stroke(at, 5.0, Stroke::new(2.0, if lit { t.accent } else { t.text }));
    r.on_hover_text(format!("{name}\nDrag to tint, Shift for fine steps, double-click to reset."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puck_and_offsets_agree() {
        let at = [0.3, -0.5];
        let back = puck(offsets(at));
        assert!((back[0] - at[0]).abs() < 1e-9 && (back[1] - at[1]).abs() < 1e-9);
        assert!(offsets(at).iter().sum::<f64>().abs() < 1e-9);
    }
}
