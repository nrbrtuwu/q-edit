//! Effects: effects, colour looks and transitions to drag onto clips.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::Action;
use egui::Ui;
use serde::{Deserialize, Serialize};

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let text = "Effects, looks and transitions to drag onto clips will be listed here.";
    commands::empty(ui, app, Icon::Effects, "No effects here", text, "");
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
