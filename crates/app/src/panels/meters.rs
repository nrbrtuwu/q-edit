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
    let room = ui.available_rect_before_wrap().shrink2(vec2(14.0, 10.0));
    let (left, right) = room.split_left_right_at_fraction(0.5);
    for r in [left.with_max_x(left.right() - 1.5), right.with_min_x(right.left() + 1.5)] {
        w::meter(ui.painter(), r, Level::SILENT, -60.0, &t);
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
