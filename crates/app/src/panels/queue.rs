//! Export queue: what is exported, what waits and what is done.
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
    let text = "Exports you start run here in the background while you go on editing.";
    commands::empty(ui, app, Icon::Queue, "Nothing to export", text, "");
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(_app: &mut App, _ui: &mut Ui) {}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[Cmd {
    id: "export",
    name: "Export…",
    help: "Makes a video file of the timeline.",
    menu: "File",
    at: 300,
    icon: Some(Icon::Export),
    keys: &["Ctrl+E"],
    on: |app| app.ed.project().seq().end() > qedit_core::Time::ZERO,
    run: |app| app.dock.show_workspace("Export"),
    ..Cmd::NEW
}];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}
