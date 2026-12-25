//! Viewer: the picture at the playhead.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::Action;
use egui::{Color32, Rect, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let seq = app.ed.project().seq();
    if seq.clips().next().is_none() {
        let text = "The picture at the playhead appears here.";
        return commands::empty(ui, app, Icon::Monitor, "Nothing to show", text, "import");
    }
    let (w, h) = (seq.width.max(1) as f32, seq.height.max(1) as f32);
    let room = ui.max_rect().shrink(8.0);
    // on whole pixels of the screen, so that nothing is blurred
    let ppp = ui.ctx().pixels_per_point();
    let k = (room.width() / w).min(room.height() / h).max(0.0) * ppp;
    let size = vec2((w * k).round().max(2.0), (h * k).round().max(2.0));
    let at = (room.center() * ppp - size / 2.0).round();
    let rect = Rect::from_min_size(at / ppp, size / ppp);
    let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match app.picture((size.x as u32, size.y as u32), None) {
        Some((id, _)) => drop(ui.painter().image(id, rect, all, Color32::WHITE)),
        None => drop(ui.painter().rect_filled(rect, 0.0, Color32::BLACK)),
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
