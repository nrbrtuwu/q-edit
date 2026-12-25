//! History: every change since the project was opened; a click goes back to it. Also a model for panels with a list.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::Action;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Picked};
use egui::{Align, Ui, vec2};
use serde::{Deserialize, Serialize};

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let (steps, done) = app.ed.steps();
    if steps.is_empty() {
        let text = "Everything you change is listed here. Click a line to go back to that point.";
        commands::empty(ui, app, Icon::History, "Nothing changed yet", text, "");
        return;
    }
    let names: Vec<String> = std::iter::once("Opened").chain(steps).map(str::to_owned).collect();
    let rows: Vec<usize> = (0..names.len()).collect();
    let mut here = Picked::new();
    here.only(done);
    let out = w::list(ui, "steps", &rows, t.row, &mut here, |ui, i, item| {
        // what was undone stays listed, but pale
        let color = if i > done { t.faint } else { t.text };
        let row = item.rect.shrink2(vec2(10.0, 0.0));
        let (mark, text) = w::cut_left(row, 20.0);
        let icon = if i == 0 { Icon::FolderOpen } else { Icon::Edit };
        w::icon_at(ui.painter(), icon, egui::Rect::from_min_size(mark.min, vec2(14.0, mark.height())), color);
        w::text_in(ui.painter(), text, names[i].as_str(), theme::body(), color, Align::Min);
    });
    if out.changed
        && let Some(n) = here.lead()
    {
        app.ed.go_to(n);
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "redo");
    commands::cmd_button_small(ui, app, "undo");
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}
