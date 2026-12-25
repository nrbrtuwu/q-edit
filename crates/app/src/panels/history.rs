//! History: every change since the project was opened, and snapshots with names to go back to.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::Action;
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn, Picked};
use egui::{Align, Rect, Sense, Ui, vec2};
use qedit_core::Project;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// What the panel remembers: snapshots live as long as the project is open.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(skip)]
    snapshots: Vec<(String, Arc<Project>)>,
    #[serde(skip)]
    taken: u32,
}

/// The icon of a step, told by its first words.
fn icon_of(label: &str) -> Icon {
    let l = label.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| l.contains(w));
    match () {
        _ if has(&["delete", "remove", "clear", "lift", "extract"]) => Icon::Delete,
        _ if has(&["split", "cut", "trim"]) => Icon::Cut,
        _ if has(&["paste", "duplicate", "copy"]) => Icon::Paste,
        _ if has(&["add", "insert", "import", "new"]) => Icon::Plus,
        _ if has(&["marker"]) => Icon::Marker,
        _ if has(&["restore"]) => Icon::History,
        _ => Icon::Edit,
    }
}

fn line(ui: &Ui, rect: Rect, icon: Icon, text: &str, color: egui::Color32) {
    let row = rect.shrink2(vec2(10.0, 0.0));
    let (mark, rest) = w::cut_left(row, 22.0);
    w::icon_at(ui.painter(), icon, Rect::from_center_size(mark.left_center() + vec2(7.0, 0.0), vec2(14.0, 14.0)), color);
    w::text_in(ui.painter(), rest, text, theme::body(), color, Align::Min);
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    if app.start.is_some() {
        return;
    }
    let (mut restore, mut gone) = (None, None);
    for (n, (name, snap)) in app.ui.history.snapshots.iter().enumerate() {
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), t.row), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if r.hovered() {
            ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
        }
        let (end, rest) = w::cut_right(rect, 26.0);
        line(ui, rest, Icon::History, name, t.text);
        w::at(ui, end.shrink2(vec2(2.0, 0.0)), |ui| {
            if IconBtn::new(Icon::Close, &format!("Forget {name}")).small().show(ui).clicked() {
                gone = Some(n);
            }
        });
        if w::tip(r, name, "", "Click to bring the project back to this snapshot. Undo returns.").clicked() {
            restore = Some((name.clone(), snap.clone()));
        }
    }
    if let Some(n) = gone {
        app.ui.history.snapshots.remove(n);
    }
    if let Some((name, snap)) = restore {
        app.ed.edit(&format!("Restore {name}"), |p| {
            // ids given out since then stay taken
            let last = p.last_id;
            *p = (*snap).clone();
            p.last_id = p.last_id.max(last);
        });
    }
    if !app.ui.history.snapshots.is_empty() {
        w::separator(ui);
    }
    let (steps, done) = app.ed.steps();
    if steps.is_empty() {
        let text = "Everything you change is listed here. Click a line to go back to that point.";
        commands::empty(ui, app, Icon::History, "Nothing changed yet", text, "snapshot-take");
        return;
    }
    let names: Vec<String> = std::iter::once("Opened").chain(steps).map(str::to_owned).collect();
    let rows: Vec<usize> = (0..names.len()).collect();
    let mut here = Picked::new();
    here.only(done);
    let out = w::list(ui, "steps", &rows, t.row, &mut here, |ui, i, item| {
        // what was undone stays listed, but pale
        let color = if i > done { t.faint } else { t.text };
        let icon = if i == 0 { Icon::FolderOpen } else { icon_of(&names[i]) };
        line(ui, item.rect, icon, &names[i], color);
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
    commands::cmd_button_small(ui, app, "snapshot-take");
}

fn take(app: &mut App) {
    let state = &mut app.ui.history;
    state.taken += 1;
    state.snapshots.push((format!("Snapshot {}", state.taken), app.ed.project().clone()));
    app.dock.show_panel(crate::panels::Panel::History);
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[Cmd {
    id: "snapshot-take",
    name: "Take a snapshot",
    help: "Keeps the project as it is now, to come back to it later from the history.",
    menu: "Edit",
    at: 400,
    icon: Some(Icon::Plus),
    on: |app| app.start.is_none(),
    run: take,
    ..Cmd::NEW
}];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn a_snapshot_brings_the_project_back() {
        let mut app = testing::app(testing::sample());
        app.start = None;
        assert!(app.run("snapshot-take"));
        let then = app.ed.project().clone();
        app.ed.edit("Rename", |p| p.seq_mut().name = "Other".into());
        assert_eq!(app.ui.history.snapshots[0].1, then);
        assert_eq!(icon_of("Delete clip"), Icon::Delete);
    }
}
