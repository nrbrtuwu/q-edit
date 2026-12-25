//! Markers: the markers of the timeline as a list, edited in place and written out as chapters or a table.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::Action;
use crate::panels::timeline::time_text;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, Edit, Picked};
use egui::{Align, Response, Sense, Ui, vec2};
use qedit_core::{Label, Marker, MarkerId, Sequence, Time, edit};
use serde::{Deserialize, Serialize};

const COLORS: &[Label] = &[
    Label::Blue,
    Label::Teal,
    Label::Green,
    Label::Yellow,
    Label::Orange,
    Label::Red,
    Label::Pink,
    Label::Purple,
    Label::Gray,
];

/// What the panel remembers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(skip)]
    filter: String,
}

/// "1:05.3" or "1:02:05.3": a place as people say it.
pub(crate) fn clock(t: Time) -> String {
    let tenths = (t.secs().max(0.0) * 10.0).round() as u64;
    let (s, d) = (tenths / 10, tenths % 10);
    match s / 3600 {
        0 => format!("{}:{:02}.{d}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}.{d}", s / 60 % 60, s % 60),
    }
}

/// The markers as a table that spreadsheets read.
pub(crate) fn csv(seq: &Sequence) -> String {
    let quoted = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = String::from("Start (s),Length (s),Name,Note,Colour\r\n");
    for m in &seq.markers {
        let color = format!("{:?}", m.label);
        let (start, dur) = (m.t.secs(), m.dur.secs());
        out += &format!("{start:.3},{dur:.3},{},{},{color}\r\n", quoted(&m.name), quoted(&m.note));
    }
    out
}

fn typed(r: Response) -> Edit {
    let (started, changed, ended) = (r.gained_focus(), r.changed(), r.lost_focus());
    Edit { started, changed, ended, response: r }
}

fn change(app: &mut App, e: &Edit, id: MarkerId, f: impl FnOnce(&mut Marker)) {
    app.change(e, "Change marker", |p| edit::change_marker(p, id, f));
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    if app.start.is_some() || app.ed.project().seq().markers.is_empty() {
        let text = "Press M while playing to remember a place.";
        commands::empty(ui, app, Icon::Marker, "No markers yet", text, "marker-add");
        return;
    }
    w::toolbar(ui, |ui| {
        w::search_field(ui, &mut app.ui.markers.filter, "Search markers");
    });
    let p = app.ed.project().clone();
    let needle = app.ui.markers.filter.to_lowercase();
    let shown: Vec<&Marker> = (p.seq().markers.iter())
        .filter(|m| format!("{} {}", m.name, m.note).to_lowercase().contains(&needle))
        .collect();
    let chosen = app.sel.marker.and_then(|id| p.seq().markers.iter().find(|m| m.id == id));
    let all = ui.available_rect_before_wrap();
    let below = if chosen.is_some() { 188.0_f32.min(all.height() * 0.65) } else { 0.0 };
    let (details, list) = w::cut_bottom(all, below);

    let ids: Vec<MarkerId> = shown.iter().map(|m| m.id).collect();
    let mut picked = Picked::new();
    if let Some(m) = chosen {
        picked.only(m.id);
    }
    let out = w::at(ui, list, |ui| {
        w::list(ui, "markers", &ids, t.row + 2.0, &mut picked, |ui, i, item| {
            let m = shown[i];
            let row = item.rect.shrink2(vec2(10.0, 0.0));
            let (dot, rest) = w::cut_left(row, 18.0);
            ui.painter().circle_filled(dot.left_center() + vec2(5.0, 0.0), 5.0, t.label(m.label).unwrap_or(t.faint));
            let (time, rest) = w::cut_left(rest, 78.0);
            w::text_in(ui.painter(), time, time_text(app.settings.look.timecode, p.seq().fps, m.t), theme::small(), t.dim, Align::Min);
            let length = if m.dur.0 > 0 { clock(m.dur) } else { String::new() };
            w::text_in(ui.painter(), rest, length.as_str(), theme::small(), t.faint, Align::Max);
            let name = rest.with_max_x(rest.right() - 56.0);
            let (text, color) = match (m.name.as_str(), m.note.as_str()) {
                ("", "") => ("Marker", t.faint),
                ("", note) => (note, t.dim),
                (name, _) => (name, t.text),
            };
            w::text_in(ui.painter(), name, text, theme::body(), color, Align::Min);
        })
    });
    if out.changed
        && let Some(id) = picked.lead()
        && let Some(m) = p.seq().markers.iter().find(|m| m.id == id)
    {
        app.sel.marker = Some(id);
        app.seek(m.t);
    }
    let Some(m) = chosen else { return };
    w::at(ui, details.shrink2(vec2(10.0, 4.0)), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        w::separator(ui);
        let id = m.id;
        let mut name = m.name.clone();
        let e = typed(w::text_field(ui, &mut name, "Name"));
        change(app, &e, id, |m| m.name = name);
        let mut note = m.note.clone();
        let e = typed(w::text_area(ui, &mut note, "Note", 2));
        change(app, &e, id, |m| m.note = note);
        ui.horizontal(|ui| {
            ui.label("Length");
            let mut secs = m.dur.secs();
            let meta = qedit_core::Meta { decimals: 2, step: 0.1, ..w::number(0.0, 0.0, 36000.0) };
            let e = w::NumberField::new(&mut secs, &meta).name("Marker length").width(80.0).show(ui);
            change(app, &e, id, |m| m.dur = Time::from_secs(secs));
            ui.label(egui::RichText::new("s").color(t.faint));
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for label in COLORS {
                let (rect, r) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                let name = format!("{label:?}");
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, m.label == *label, &name));
                let color = t.label(*label).unwrap_or(t.faint);
                let size = if m.label == *label { 8.0 } else if r.hovered() { 7.0 } else { 6.0 };
                ui.painter().circle_filled(rect.center(), size, color);
                if m.label == *label {
                    ui.painter().circle_filled(rect.center(), 3.0, t.text);
                }
                if r.on_hover_text(name).clicked() {
                    app.ed.edit("Change marker colour", |p| edit::change_marker(p, id, |m| m.label = *label));
                }
            }
        });
        ui.horizontal(|ui| {
            if Btn::new("Delete").small().show(ui).clicked() {
                app.ed.edit("Delete marker", |p| edit::remove_marker(p, id));
            }
        });
    });
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "markers-save");
    commands::cmd_button_small(ui, app, "chapters-copy");
    commands::cmd_button_small(ui, app, "marker-add");
}

fn has(app: &App) -> bool {
    app.start.is_none() && !app.ed.project().seq().markers.is_empty()
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "chapters-copy",
        name: "Copy YouTube chapters",
        help: "The markers as a list of chapters for the text under a video.",
        menu: "Mark",
        at: 400,
        icon: Some(Icon::Copy),
        on: has,
        run: |app| {
            let text = edit::chapters(app.ed.project().seq());
            app.ctx.copy_text(text);
            app.toasts.good("Chapters copied");
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "markers-save",
        name: "Save markers as a table…",
        help: "Writes a CSV file that spreadsheets open.",
        menu: "Mark",
        at: 401,
        icon: Some(Icon::Save),
        on: has,
        run: |app| {
            let text = csv(app.ed.project().seq());
            let name = format!("{} markers.csv", app.name());
            app.ask_save("export", "Save markers", &[("Table", &["csv"])], &name, move |app, f| {
                // the mark at the start tells spreadsheets that it is UTF-8
                match qedit_core::paths::write_file(&f, format!("\u{feff}{text}").as_bytes()) {
                    Ok(()) => app.toasts.good("Markers saved"),
                    Err(e) => {
                        log::error!("saving markers: {e}");
                        app.toasts.error("The file couldn't be written. Try another folder.");
                    }
                }
            });
        },
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(app: &App, what: Action) -> bool {
    matches!(what, Action::Delete | Action::Deselect) && app.sel.marker.is_some()
}

/// Carries it out; only called if [`can`] says so.
pub fn act(app: &mut App, what: Action) {
    let Some(id) = app.sel.marker.take() else { return };
    if what == Action::Delete {
        app.ed.edit("Delete marker", |p| edit::remove_marker(p, id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn markers_are_written_as_a_table() {
        let mut app = testing::app(testing::sample());
        app.ed.edit("Add", |p| edit::add_marker(p, Time::from_secs(3725.5), "Say \"hi\""));
        assert!(csv(app.ed.project().seq()).contains("3725.500,0.000,\"Say \"\"hi\"\"\",\"\","));
        assert_eq!(clock(Time::from_secs(3725.5)), "1:02:05.5");
    }
}
