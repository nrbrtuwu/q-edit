//! What a click with the right mouse button offers, by what is under the mouse.
use super::pace::{PACES, pace};
use super::{Rename, commands, tabs};
use crate::App;
use crate::commands as cmds;
use crate::theme::theme;
use crate::widgets::{self as w, MenuItem};
use egui::Ui;
use qedit_core::{Label, MarkerId, SeqId, Time, TrackKind, TrackRef, TransitionKind, edit};

/// What the menu is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Menu {
    Empty(Option<TrackRef>),
    Clip,
    Gap(TrackRef),
    Transition,
    Track(TrackRef),
    Ruler,
    Marker(MarkerId),
    Sequence(SeqId),
}

impl Default for Menu {
    fn default() -> Menu {
        Menu::Empty(None)
    }
}

pub(super) const LABELS: &[(Label, &str)] = &[
    (Label::None, "None"),
    (Label::Red, "Red"),
    (Label::Orange, "Orange"),
    (Label::Yellow, "Yellow"),
    (Label::Green, "Green"),
    (Label::Teal, "Teal"),
    (Label::Blue, "Blue"),
    (Label::Purple, "Purple"),
    (Label::Pink, "Pink"),
    (Label::Gray, "Grey"),
];

/// A submenu of colours; gives the one that was clicked.
fn colours(ui: &mut Ui, now: Label) -> Option<Label> {
    let t = theme(ui);
    let mut chosen = None;
    w::submenu(ui, None, "Colour", |ui| {
        for (l, name) in LABELS {
            let mut item = MenuItem::new(name).checked(*l == now);
            if let Some(c) = t.label(*l) {
                item = item.dot(c);
            }
            if item.show(ui).clicked() {
                chosen = Some(*l);
            }
        }
    });
    chosen
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    ui.set_min_width(200.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let p = app.ed.project().clone();
    match app.ui.timeline.menu {
        Menu::Clip => {
            cmds::menu(ui, app, &["cut", "copy", "copy-attributes", "paste-attributes", "duplicate", "delete", "ripple-delete", "-"]);
            cmds::menu(ui, app, &["split", ">Clip/Speed", ">Clip/Speed curve", ">Clip/Hits", "transition-add", "transitions-remove", ">Clip/Sound", "beats-find", "captions-create", "cut-to-beat"]);
            w::menu_line(ui);
            cmds::menu(ui, app, &["clip-on", "link", "unlink", "detach-audio", "nest", "unnest"]);
            w::menu_line(ui);
            if MenuItem::new("Open").show(ui).clicked()
                && let Some(id) = app.sel.clips.lead()
            {
                commands::open_clip(app, id);
            }
            cmds::menu(ui, app, &["replace-file", "rename"]);
            let now = app.sel.lead(&p).map_or(Label::None, |c| c.label);
            if let Some(l) = colours(ui, now) {
                let ids = commands::picked(app);
                app.ed.edit("Colour clips", |p| {
                    for id in ids {
                        if let Some(c) = p.seq_mut().clip_mut(id) {
                            c.label = l;
                        }
                    }
                });
            }
        }
        Menu::Empty(track) => {
            here(app, ui, track);
            cmds::menu(ui, app, &["-", "select-all", "close-gaps", "zoom-fit", "-"]);
            w::menu_line(ui);
            cmds::menu(ui, app, &["track-add-video", "track-add-audio", "tracks-delete-empty"]);
        }
        Menu::Gap(track) => {
            cmds::menu(ui, app, &["close-gap", "close-gaps", "fit-to-fill"]);
            w::menu_line(ui);
            here(app, ui, Some(track));
        }
        Menu::Transition => transition(app, ui),
        Menu::Track(r) => track(app, ui, r),
        Menu::Ruler => {
            let at = app.ui.timeline.menu_at;
            if MenuItem::new("Go here").show(ui).clicked() {
                app.seek(at);
            }
            if MenuItem::new("Add marker here").show(ui).clicked() {
                let id = app.ed.edit("Add marker", |p| edit::add_marker(p, at, ""));
                commands::edit_marker(app, id);
            }
            cmds::menu(ui, app, &["marker-previous", "marker-next", "markers-delete"]);
            w::menu_line(ui);
            for (text, start) in [("Mark in here", true), ("Mark out here", false)] {
                if MenuItem::new(text).show(ui).clicked() {
                    app.seek(at);
                    app.run(if start { "mark-in" } else { "mark-out" });
                }
            }
            cmds::menu(ui, app, &["mark-clear"]);
            w::menu_line(ui);
            cmds::menu(ui, app, &["extract", "lift", "keep-only"]);
        }
        Menu::Marker(id) => {
            cmds::menu(ui, app, &["marker-edit", "marker-delete"]);
            let now = p.seq().markers.iter().find(|m| m.id == id).map_or(Label::None, |m| m.label);
            if let Some(l) = colours(ui, now) {
                app.ed.edit("Colour marker", |p| edit::change_marker(p, id, |m| m.label = l));
            }
            w::menu_line(ui);
            cmds::menu(ui, app, &["marker-previous", "marker-next", "markers-delete"]);
        }
        Menu::Sequence(id) => {
            if MenuItem::new("Rename").show(ui).clicked() {
                app.ui.timeline.rename = Some(Rename::Sequence(id));
            }
            if MenuItem::new("Close tab").show(ui).clicked() {
                tabs::close_tab(app, id);
            }
            w::menu_line(ui);
            cmds::menu(ui, app, &["sequence-new", "project-settings"]);
        }
    }
}

fn here(app: &mut App, ui: &mut Ui, track: Option<TrackRef>) {
    let full = !app.ui.timeline.clipboard.clips.is_empty();
    if MenuItem::new("Paste here").enabled(full).show(ui).clicked() {
        commands::paste_here(app, track);
    }
    cmds::menu(ui, app, &["paste", "paste-insert"]);
    w::menu_line(ui);
    for (text, id) in [("Add title here", "title-add"), ("Add blur box here", "blur-box")] {
        if MenuItem::new(text).show(ui).clicked() {
            let at = app.ui.timeline.menu_at;
            app.seek(at);
            app.run(id);
        }
    }
}

fn transition(app: &mut App, ui: &mut Ui) {
    let Some(cut) = app.sel.transition else { return };
    let Some(now) = commands::transition_of(app.ed.project(), cut) else { return };
    let mut group = "";
    let kinds = |ui: &mut Ui, app: &mut App, which: &str| {
        for (kind, _, name) in TransitionKind::ALL.iter().filter(|k| k.1 == which) {
            if MenuItem::new(name).checked(*kind == now.kind).show(ui).clicked() {
                app.ed.edit("Change transition", |p| commands::change_transition(p, cut, |t| t.kind = *kind));
            }
        }
    };
    for (_, g, _) in TransitionKind::ALL {
        if *g != group {
            group = g;
            w::submenu(ui, None, g, |ui| kinds(ui, app, g));
        }
    }
    w::menu_line(ui);
    w::submenu(ui, None, "Speed", |ui| {
        for (i, (secs, name)) in PACES.into_iter().enumerate() {
            let same = pace(now.dur) == Some(i);
            if MenuItem::new(&format!("{name} ({secs} s)")).checked(same).show(ui).clicked() {
                let d = app.ed.project().seq().fps.round(Time::from_secs(secs));
                app.ed.edit("Change transition", |p| commands::change_transition(p, cut, |t| t.dur = d));
            }
        }
    });
    if MenuItem::new("Same speed for all transitions").show(ui).clicked() {
        app.ed.edit("Change speed of transitions", |p| {
            edit::change_transitions(p, None, |t| (t.dur, t.ease) = (now.dur, now.ease))
        });
    }
    w::menu_line(ui);
    if MenuItem::new("Remove").show(ui).clicked() {
        app.sel.transition = None;
        app.ed.edit("Remove transition", |p| commands::remove_transition(p, cut));
    }
}

fn track(app: &mut App, ui: &mut Ui, r: TrackRef) {
    let p = app.ed.project().clone();
    let Some(t) = p.seq().track(r) else { return };
    let set = |app: &mut App, label: &str, f: &dyn Fn(&mut qedit_core::Track)| {
        app.ed.edit(&format!("{label} {}", r.code()), |p| {
            if let Some(t) = p.seq_mut().track_mut(r) {
                f(t);
            }
        });
    };
    if MenuItem::new("Rename").show(ui).clicked() {
        app.ui.timeline.rename = Some(Rename::Track(r));
    }
    if let Some(l) = colours(ui, t.label) {
        set(app, "Colour", &|t| t.label = l);
    }
    w::menu_line(ui);
    let on = if r.kind == TrackKind::Video { "Shown" } else { "Heard" };
    if MenuItem::new(on).checked(t.on).show(ui).clicked() {
        set(app, "Switch", &|t| t.on ^= true);
    }
    if r.kind == TrackKind::Audio {
        if MenuItem::new("Solo").checked(t.solo).show(ui).clicked() {
            set(app, "Solo", &|t| t.solo ^= true);
        }
        if MenuItem::new("Duck under voice").checked(t.duck).show(ui).clicked() {
            set(app, "Duck", &|t| t.duck ^= true);
        }
        if t.duck {
            w::submenu(ui, None, "Ducking", |ui| {
                for (name, by) in [("A little quieter", 50.0), ("Quieter", 100.0), ("Much quieter", 170.0)] {
                    if MenuItem::new(name).checked(t.duck_by == by).show(ui).clicked() {
                        set(app, "Ducking of", &|t| t.duck_by = by);
                    }
                }
            });
        }
    }
    if MenuItem::new("Locked").checked(t.lock).show(ui).clicked() {
        set(app, "Lock", &|t| t.lock ^= true);
    }
    w::menu_line(ui);
    let (up, down) = (r.kind == TrackKind::Video, r.kind == TrackKind::Audio);
    for (text, outward) in [("Move up", up), ("Move down", down)] {
        let to = if outward { Some(r.index + 1) } else { r.index.checked_sub(1) };
        let to = to.filter(|i| *i < p.seq().tracks(r.kind).len());
        if MenuItem::new(text).enabled(to.is_some()).show(ui).clicked()
            && let Some(to) = to
        {
            app.ed.edit("Move track", |p| edit::move_track(p, r, to));
            app.sel.track = Some(TrackRef { index: to, ..r });
        }
    }
    if MenuItem::new("Insert track here").show(ui).clicked() {
        let new = app.ed.edit("Add track", |p| edit::insert_track(p, r));
        app.sel.track = Some(new);
    }
    cmds::menu(ui, app, &["select-track", "tracks-delete-empty"]);
    w::menu_line(ui);
    if MenuItem::new("Delete track").danger().show(ui).clicked() {
        commands::delete_track(app, r);
    }
}
