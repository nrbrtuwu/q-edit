//! Meters: how loud it is.
use crate::App;
use crate::commands::Cmd;
use crate::panels::Action;
use crate::theme::theme;
use crate::widgets::{self as w, Level};
use egui::{Ui, vec2};
use serde::{Deserialize, Serialize};

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {}

/// Draws the panel into `ui`, which fills it.
pub fn show(_app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    // nothing plays, so there is no level; the engine will tell
    const RANGE: f32 = -60.0;
    const SCALE: f32 = 20.0;
    let room = ui.available_rect_before_wrap().shrink2(vec2(8.0, 14.0));
    let bar = ((room.width() - SCALE - 7.0) / 2.0).clamp(4.0, 22.0).round();
    let left = (room.center().x - (2.0 * bar + 7.0 + SCALE) / 2.0).round();
    for i in 0..2 {
        let x = left + i as f32 * (bar + 2.0);
        w::meter(ui.painter(), room.with_min_x(x).with_max_x(x + bar), Level::SILENT, RANGE, &t);
    }
    let x = left + 2.0 * bar + 7.0;
    w::meter_scale(ui.painter(), room.with_min_x(x).with_max_x(x + SCALE), RANGE, &t);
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
