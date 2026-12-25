//! Scopes: brightness and colour of the picture as diagrams.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::{Action, color};
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Color32, Rect, Ui, pos2, vec2};
use qedit_render::Scope;
use serde::{Deserialize, Serialize};

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// How many scopes: 1, 2 or 4.
    pub count: u8,
    /// Which scope is where, as places in `Scope::ALL`.
    pub shown: [usize; 4],
    /// Brightness of the traces in percent.
    pub brightness: f64,
}

impl Default for State {
    fn default() -> State {
        State { count: 2, shown: [0, 2, 1, 3], brightness: 100.0 }
    }
}

fn whole() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

/// Numbers and letters on top of the graticule the shader draws.
fn labels(ui: &Ui, what: Scope, at: Rect) {
    let t = theme(ui);
    let p = ui.painter();
    let text = |x: f32, y: f32, s: &str| {
        p.text(pos2(x, y), egui::Align2::CENTER_CENTER, s, theme::small(), t.faint);
    };
    match what {
        Scope::Waveform | Scope::Parade => {
            for v in [0, 25, 50, 75, 100] {
                let y = at.top() + 6.0 + (1.0 - v as f32 / 100.0) * (at.height() - 12.0);
                let y = y.clamp(at.top() + 6.0, at.bottom() - 6.0);
                p.text(pos2(at.left() + 2.0, y), egui::Align2::LEFT_CENTER, v, theme::small(), t.faint);
            }
        }
        Scope::Vectorscope => {
            let half = at.width().min(at.height()) / 2.0 - 3.0;
            for (name, rgb) in [("R", 4), ("M", 5), ("B", 1), ("C", 3), ("G", 2), ("Y", 6)] {
                let c = [(rgb >> 2) & 1, (rgb >> 1) & 1, rgb & 1].map(|v| v as f32);
                let light = 0.75 * (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]);
                let q = vec2((0.75 * c[2] - light) / 1.8556, -(0.75 * c[0] - light) / 1.5748) / 0.6;
                let place = at.center() + q * half + q.normalized() * 19.0;
                text(place.x, place.y, name);
            }
            let skin = at.center() + vec2(-0.5446, -0.8387) * (half * 0.86) - vec2(14.0, 0.0);
            text(skin.x, skin.y, "Skin");
        }
        Scope::Histogram => {
            for v in [0, 64, 128, 192, 255] {
                let x = (at.left() + v as f32 / 255.0 * at.width()).clamp(at.left() + 10.0, at.right() - 10.0);
                text(x, at.top() + 8.0, &v.to_string());
            }
        }
    }
}

fn one(app: &mut App, ui: &mut Ui, slot: usize, area: Rect, picture: &wgpu::Texture) {
    let t = theme(ui);
    let (head, body) = w::cut_top(area, 24.0);
    let kind = app.ui.scopes.shown[slot].min(3);
    w::at(ui, head, |ui| {
        ui.push_id(slot, |ui| {
            let names = |i: usize| Scope::ALL[i].1.to_owned();
            if let Some(kind) = w::Combo::new(Scope::ALL[kind].1).name("Scope").width(130.0).show(ui, Some(kind), 4, names) {
                app.ui.scopes.shown[slot] = kind;
            }
        });
    });
    let what = Scope::ALL[app.ui.scopes.shown[slot].min(3)].0;
    let body = body.shrink(2.0);
    ui.painter().rect_filled(body, theme::RADIUS, t.input);
    let scale = ui.ctx().pixels_per_point();
    let (wide, high) = ((body.width() * scale) as u32, (body.height() * scale) as u32);
    let Some(lab) = color::lab::lab(app) else { return };
    if wide < 32 || high < 32 {
        return;
    }
    let mut lab = lab.lock();
    let sig = color::lab::sig((picture.width(), app.playhead.0, app.fps().frame(app.playhead) / 2, lab.generation(), {
        std::sync::Arc::as_ptr(app.ed.project()) as usize + usize::from(color::showing_before(app))
    }, crate::panels::viewer::measured(app).map(|m| m.1)));
    // room for the numbers beside the waveforms
    let gutter = if matches!(what, Scope::Waveform | Scope::Parade) { 24.0 } else { 0.0 };
    let (numbers, traces) = w::cut_left(body, gutter);
    let tex = lab.scope(picture, what, (traces.width() * scale) as u32, high, scale, sig);
    let light = (app.ui.scopes.brightness / 100.0) as f32;
    let dim = Color32::from_white_alpha((light.min(1.0) * 255.0) as u8);
    ui.painter().image(tex, traces, whole(), dim);
    if light > 1.0 {
        // brighter: the same once more, added on top
        let add = ((light - 1.0).min(1.0) * 255.0) as u8;
        ui.painter().image(tex, traces, whole(), Color32::from_rgba_premultiplied(add, add, add, 0));
    }
    labels(ui, what, if gutter > 0.0 { numbers.union(traces) } else { body });
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(picture) = color::viewer_picture(app) else {
        let text = "Waveform, parade, vectorscope and histogram of the picture in the viewer.";
        commands::empty(ui, app, Icon::Scopes, "No picture", text, "");
        return;
    };
    let meta = qedit_core::Meta { unit: qedit_core::Unit::Percent, ..w::number(100.0, 20.0, 200.0) };
    w::toolbar(ui, |ui| {
        w::segmented(ui, &mut app.ui.scopes.count, &[(1, "1"), (2, "2"), (4, "4")]);
        ui.add_space(8.0);
        w::row(ui, "Brightness", |ui| w::slider(ui, &mut app.ui.scopes.brightness, &meta));
    });
    let area = ui.available_rect_before_wrap().shrink(4.0);
    let count = app.ui.scopes.count;
    // side by side in a wide panel, else one above the other
    let wide = area.width() > area.height() * 1.05;
    let (columns, rows) = match count {
        1 => (1, 1),
        4 => (2, 2),
        _ if wide => (2, 1),
        _ => (1, 2),
    };
    let size = vec2(area.width() / columns as f32, area.height() / rows as f32);
    for slot in 0..columns * rows {
        let min = area.min + vec2((slot % columns) as f32 * size.x, (slot / columns) as f32 * size.y);
        one(app, ui, slot, Rect::from_min_size(min, size).shrink(2.0), &picture);
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(_app: &mut App, _ui: &mut Ui) {}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}
