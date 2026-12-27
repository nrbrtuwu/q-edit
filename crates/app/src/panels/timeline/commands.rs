//! The commands of the timeline, with their keys and menus, and what they do.
use super::dialogs::{MarkerDialog, RenameClip, SpeedDialog};
use super::view::{self, View};
use super::{Rename, Tool, mouse::What, pace};
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::panels::{Action, Panel};
use crate::selection::{Edge as Cut, Gap};
use crate::settings::Follow;
use qedit_core::edit::{self, Edge, Place};
use qedit_core::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};

fn open(app: &App) -> bool {
    app.start.is_none()
}
fn some(app: &App) -> bool {
    !app.sel.clips.is_empty()
}
fn any(app: &App) -> bool {
    open(app) && app.ed.project().seq().clips().next().is_some()
}
fn marked(app: &App) -> bool {
    let s = app.ed.project().seq();
    open(app) && (s.mark_in.is_some() || s.mark_out.is_some())
}
fn has_markers(app: &App) -> bool {
    open(app) && !app.ed.project().seq().markers.is_empty()
}

#[allow(clippy::too_many_arguments)]
const fn cmd(
    id: &'static str,
    name: &'static str,
    (menu, at): (&'static str, u16),
    icon: Icon,
    keys: &'static [&'static str],
    help: &'static str,
    on: fn(&App) -> bool,
    run: fn(&mut App),
) -> Cmd {
    Cmd { id, name, help, menu, at, icon: Some(icon), keys, on, run, ..Cmd::NEW }
}

macro_rules! tool {
    ($id:literal, $name:literal, $at:literal, $icon:ident, $keys:expr, $tool:ident, $help:literal) => {
        Cmd {
            checked: Some(|app| app.ui.timeline.tool == Tool::$tool),
            ..cmd($id, $name, ("Timeline/Tools", $at), Icon::$icon, $keys, $help, open, |app| {
                app.ui.timeline.tool = Tool::$tool
            })
        }
    };
}

/// Everything the timeline can do.
#[rustfmt::skip]
pub const CMDS: &[Cmd] = &[
    tool!("tool-select", "Select", 100, Select, &["V"], Select, "Selects, moves and trims clips."),
    tool!("tool-forward", "Select forward", 101, TrackSelect, &["A"], Forward,
        "Selects everything from the mouse on. Shift: only on that track."),
    tool!("tool-blade", "Blade", 102, Blade, &["B"], Blade, "Cuts where you click. Shift: all tracks."),
    tool!("tool-slip", "Slip", 103, Slip, &["Y"], Slip, "Shows another part of the file in the same place."),
    tool!("tool-slide", "Slide", 104, Slide, &["U"], Slide, "Moves a clip while its neighbours fill the room."),
    tool!("tool-hand", "Hand", 105, Hand, &["H"], Hand, "Moves the view. The middle mouse button always does."),
    tool!("tool-zoom", "Zoom", 106, ZoomTool, &["Z"], Zoom, "Click to zoom in, Alt+click to zoom out."),
    Cmd { checked: Some(|app| app.settings.timeline.snap),
        ..cmd("snap", "Snapping", ("Timeline", 200), Icon::Snap, &["S", "N"],
            "What you drag sticks to cuts, markers and the playhead. Shift turns it off while you drag.", open,
            |app| app.settings.timeline.snap ^= true) },
    Cmd { checked: Some(|app| app.settings.timeline.linked),
        ..cmd("linked-selection", "Linked selection", ("Timeline", 201), Icon::Link, &["Ctrl+Shift+L"],
            "A click on a picture also selects its sound. Alt+click does it the other way.", open,
            |app| app.settings.timeline.linked ^= true) },
    Cmd { checked: Some(|app| app.settings.timeline.follow != Follow::Off),
        ..cmd("follow", "Follow the playhead", ("Timeline", 202), Icon::ArrowRight, &["Ctrl+Shift+F"],
            "While playing, the timeline moves along.", open, |app| {
                let f = &mut app.settings.timeline.follow;
                *f = if *f == Follow::Off { Follow::Page } else { Follow::Off };
            }) },

    cmd("split", "Split at playhead", ("Clip", 100), Icon::Split, &["Ctrl+B"],
        "Cuts the selected clips in two, or all clips if none is selected there.", any, |app| split(app, false)),
    cmd("split-all", "Split all tracks", ("Clip", 101), Icon::Blade, &["Ctrl+Shift+B"],
        "Cuts everything at the playhead in two.", any, |app| split(app, true)),
    cmd("trim-start", "Trim start to playhead", ("Clip", 102), Icon::TrimStart, &["Q"],
        "Takes away what is before the playhead and closes the gap.", any, |app| trim_to(app, Edge::Start, true)),
    cmd("trim-end", "Trim end to playhead", ("Clip", 103), Icon::TrimEnd, &["W"],
        "Takes away what is after the playhead and closes the gap.", any, |app| trim_to(app, Edge::End, true)),
    cmd("trim-start-gap", "Trim start, leave a gap", ("Clip", 104), Icon::TrimStart, &["Alt+Q"],
        "Takes away what is before the playhead; nothing else moves.", any, |app| trim_to(app, Edge::Start, false)),
    cmd("trim-end-gap", "Trim end, leave a gap", ("Clip", 105), Icon::TrimEnd, &["Alt+W"],
        "Takes away what is after the playhead; nothing else moves.", any, |app| trim_to(app, Edge::End, false)),
    Cmd { checked: Some(|app| app.sel.lead(app.ed.project()).is_some_and(|c| c.on)),
        ..cmd("clip-on", "Switched on", ("Clip", 200), Icon::Eye, &["Shift+E"],
            "Clips that are switched off are neither seen nor heard.", some, |app| {
                let ids = picked(app);
                let on = !app.sel.lead(app.ed.project()).is_none_or(|c| c.on);
                app.ed.edit(if on { "Switch clips on" } else { "Switch clips off" }, |p| edit::set_on(p, &ids, on));
            }) },
    cmd("link", "Link", ("Clip", 201), Icon::Link, &["Ctrl+Alt+L"],
        "Linked clips are selected and moved together.", |app| app.sel.clips.len() > 1, |app| {
            let ids = picked(app);
            app.ed.edit("Link clips", |p| edit::link(p, &ids));
        }),
    cmd("unlink", "Unlink", ("Clip", 202), Icon::Unlink, &["Ctrl+Alt+U"],
        "Picture and sound can be moved on their own afterwards.",
        |app| app.sel.clips.iter().any(|c| app.ed.project().seq().clip(c).is_some_and(|c| c.link.is_some())), |app| {
            let ids = picked(app);
            app.ed.edit("Unlink clips", |p| edit::unlink(p, &ids));
        }),
    cmd("detach-audio", "Detach sound", ("Clip", 203), Icon::DetachAudio, &[],
        "Separates the sound of videos from their picture.", some, |app| {
            let ids = picked(app);
            app.ed.edit("Detach sound", |p| edit::detach_audio(p, &ids));
        }),
    cmd("replace-file", "Replace file…", ("Clip", 204), Icon::Replace, &[],
        "Shows another file in the selected clips, which keep their place and settings.",
        |app| app.sel.clips.iter().any(|c| app.ed.project().seq().clip(c).is_some_and(|c| c.media().is_some())),
        crate::panels::media::import::replace_file),
    cmd("speed", "Speed…", ("Clip/Speed", 300), Icon::Speed, &["Ctrl+R"],
        "Plays clips faster, slower or backwards.", moving, |app| {
            if let Some(d) = SpeedDialog::new(app) { app.open(d) }
        }),
    cmd("reverse", "Play backwards", ("Clip/Speed", 301), Icon::Reverse, &["Ctrl+Shift+R"],
        "Plays the selected clips backwards, or forwards again.", moving, |app| {
            let ids = picked(app);
            app.ed.edit("Reverse clips", |p| edit::reverse(p, &ids));
        }),
    cmd("freeze-frame", "Freeze frame", ("Clip/Speed", 302), Icon::Freeze, &["Shift+F"],
        "Holds the picture at the playhead for two seconds.", any, freeze),
    cmd("fit-to-fill", "Fit to fill", ("Clip/Speed", 303), Icon::Fill, &[],
        "Puts the file selected in the media panel into the gap (or between the marks) by changing its speed.",
        |app| !app.sel.media.is_empty() && fill_place(app).is_some(), fit_to_fill),
    cmd("transition-add", "Add transition", ("Clip", 400), Icon::Transition, &["Ctrl+T"],
        "Before the selected clips, or at the cut nearest to the playhead. Again: takes it off.", any, transition),
    cmd("transitions-remove", "Remove transitions", ("Clip", 401), Icon::Close, &[],
        "Takes the transitions off the selected clips.", some, |app| {
            let ids = picked(app);
            app.ed.edit("Remove transitions", |p| edit::remove_transitions(p, &ids));
        }),
    cmd("transition-speed", "Speed of transitions…", ("Clip", 402), Icon::Transition, &["Ctrl+Alt+T"],
        "Makes all transitions, or those of the selected clips, faster or slower.", any, |app| {
            let d = pace::Transitions::new(app);
            app.open(d);
        }),
    cmd("animation-speed", "Speed of animations…", ("Clip", 403), Icon::Keyframe, &[],
        "How fast titles and captions come and go, and keyframes made faster or slower.", any, |app| {
            let d = pace::Animations::new(app);
            app.open(d);
        }),
    Cmd { repeat: true, ..cmd("nudge-left", "Nudge left", ("Clip/Move", 500), Icon::ArrowLeft, &["Alt+Left"],
        "Moves the selected clips by a frame, as far as there is room.", some, |app| nudge(app, -1, false)) },
    Cmd { repeat: true, ..cmd("nudge-right", "Nudge right", ("Clip/Move", 501), Icon::ArrowRight, &["Alt+Right"],
        "Moves the selected clips by a frame, as far as there is room.", some, |app| nudge(app, 1, false)) },
    Cmd { repeat: true, ..cmd("nudge-left-far", "Nudge far left", ("Clip/Move", 502), Icon::ArrowLeft,
        &["Shift+Alt+Left"], "Moves the selected clips by several frames.", some, |app| nudge(app, -1, true)) },
    Cmd { repeat: true, ..cmd("nudge-right-far", "Nudge far right", ("Clip/Move", 503), Icon::ArrowRight,
        &["Shift+Alt+Right"], "Moves the selected clips by several frames.", some, |app| nudge(app, 1, true)) },
    cmd("track-up", "Up a track", ("Clip/Move", 510), Icon::ArrowUp, &["Alt+Up"],
        "Moves the selected clips to the track above.", some, |app| change_track(app, 1)),
    cmd("track-down", "Down a track", ("Clip/Move", 511), Icon::ArrowDown, &["Alt+Down"],
        "Moves the selected clips to the track below.", some, |app| change_track(app, -1)),
    cmd("nest", "Nest…", ("Clip", 600), Icon::Nest, &["Ctrl+Alt+N"],
        "Puts the selected clips into a sequence of their own, which takes their place.", some, nest),
    cmd("unnest", "Unnest", ("Clip", 601), Icon::Sequence, &[],
        "Puts the clips of a nested sequence back in its place.",
        |app| app.sel.lead(app.ed.project()).is_some_and(|c| matches!(c.source, Source::Sequence { .. })), |app| {
            let Some(id) = app.sel.clips.lead() else { return };
            let new = app.ed.edit("Unnest", |p| edit::unnest(p, id));
            if new.is_empty() {
                app.toasts.warn("Only nested sequences at normal speed can be unnested.");
            }
            app.sel.set_clips(new);
        }),

    cmd("paste-insert", "Paste and insert", ("Edit", 203), Icon::PasteInsert, &["Ctrl+Shift+V"],
        "Pastes at the playhead; what is there moves back.", can_paste, |app| {
            let (at, track) = (app.playhead, app.sel.track);
            paste(app, at, track, Place::Insert);
        }),
    cmd("ripple-delete", "Delete and close gap", ("Edit", 221), Icon::RippleDelete, &["Shift+Del", "Shift+Backspace"],
        "Deletes the selected clips; what follows moves up.", |app| can(app, Action::Delete), |app| delete(app, true)),
    cmd("select-forward", "Select from playhead", ("Edit", 302), Icon::TrackSelect, &["Ctrl+Shift+A"],
        "Selects everything after the playhead.", any, |app| { let t = app.playhead; select_from(app, t, None) }),
    cmd("select-track", "Select track", ("Edit", 303), Icon::Timeline, &[],
        "Selects everything on the chosen track.", |app| any(app) && a_track(app).is_some(), |app| {
            let r = a_track(app);
            select_from(app, Time::ZERO, r)
        }),

    cmd("close-gap", "Close gap", ("Timeline", 300), Icon::Append, &[],
        "Closes the selected gap, or the one at the playhead.", |app| gap(app).is_some(), |app| {
            let Some(g) = gap(app) else { return };
            if !app.ed.edit("Close gap", |p| edit::close_gap(p, g.track, g.from)) {
                app.toasts.warn("Clips on other tracks are in the way.");
            }
        }),
    cmd("close-gaps", "Close all gaps", ("Timeline", 301), Icon::Append, &[],
        "Takes out every stretch of time in which there is nothing at all.", any,
        |app| app.ed.edit("Close all gaps", edit::close_all_gaps)),
    cmd("track-add-video", "Add video track", ("Timeline/Tracks", 400), Icon::Video, &[], "", open,
        |app| add_track(app, TrackKind::Video)),
    cmd("track-add-audio", "Add audio track", ("Timeline/Tracks", 401), Icon::Audio, &[], "", open,
        |app| add_track(app, TrackKind::Audio)),
    cmd("track-delete", "Delete track", ("Timeline/Tracks", 402), Icon::Delete, &[],
        "Deletes the chosen track with its clips.", |app| app.sel.track.is_some(), |app| {
            let Some(r) = app.sel.track else { return };
            delete_track(app, r);
        }),
    cmd("tracks-delete-empty", "Delete empty tracks", ("Timeline/Tracks", 403), Icon::Close, &[],
        "One track of each kind always stays.", open, |app| app.ed.edit("Delete empty tracks", |p| {
            let all: Vec<TrackRef> = p.seq().all_tracks().filter(|(_, t)| t.clips.is_empty()).map(|x| x.0).collect();
            for r in all.into_iter().rev() { edit::remove_track(p, r); }
        })),
    cmd("sequence-new", "New sequence", ("Timeline", 500), Icon::Sequence, &[],
        "Another timeline in this project, in the same format.", open, |app| {
            let id = app.ed.edit("New sequence", |p| {
                let (w, h, fps) = (p.seq().width, p.seq().height, p.seq().fps);
                let name = free_name(p, "Sequence");
                let id = p.add_sequence(&name, w, h, fps, 2, 2);
                p.active = id;
                id
            });
            app.ui.timeline.rename = Some(Rename::Sequence(id));
        }),

    Cmd { repeat: true, ..cmd("zoom-in", "Zoom in", ("View", 300), Icon::ZoomIn, &["Plus"], "", open, |app| zoom(app, 1.4)) },
    Cmd { repeat: true, ..cmd("zoom-out", "Zoom out", ("View", 301), Icon::ZoomOut, &["Minus"], "", open,
        |app| zoom(app, 1.0 / 1.4)) },
    cmd("zoom-fit", "Show everything", ("View", 302), Icon::ZoomFit, &["Shift+Z"],
        "Fits the whole timeline into the panel.", open, |app| {
            let p = app.ed.project().clone();
            let st = &mut app.ui.timeline;
            let fit = View::fit(p.seq().end(), st.width());
            st.set_view(&p, fit);
            app.settings.timeline.fit_tracks = true;
        }),
    cmd("zoom-selection", "Zoom to selection", ("View", 303), Icon::Fit, &["Alt+Z"],
        "Fits the selected clips, or the marked part, into the panel.", |app| span(app).is_some(), |app| {
            let Some((a, b)) = span(app) else { return };
            let p = app.ed.project().clone();
            let st = &mut app.ui.timeline;
            let room = (b - a).secs() * 0.06;
            let (now, v) = (st.view(&p), View::of(a.secs() - room, b.secs() + room, st.width()));
            st.set_view(&p, View { up: now.up, down: now.down, ..v });
        }),
    Cmd { repeat: true, ..cmd("tracks-taller", "Taller tracks", ("View", 310), Icon::ArrowUp, &["Ctrl+Plus"], "", open,
        |app| taller(app, 8.0)) },
    Cmd { repeat: true, ..cmd("tracks-lower", "Lower tracks", ("View", 311), Icon::ArrowDown, &["Ctrl+Minus"], "", open,
        |app| taller(app, -8.0)) },

    cmd("mark-in", "Mark in", ("Mark", 100), Icon::MarkIn, &["I"],
        "The export and the loop begin at the playhead.", open, |app| mark(app, true)),
    cmd("mark-out", "Mark out", ("Mark", 101), Icon::MarkOut, &["O"],
        "The export and the loop end at the playhead.", open, |app| mark(app, false)),
    cmd("mark-clip", "Mark clip", ("Mark", 102), Icon::Fit, &["X"],
        "Marks the selected clips, or the one at the playhead.", any, |app| {
            let t = app.playhead;
            let Some((a, b)) = selected_span(app).or_else(|| {
                let p = app.ed.project();
                let c = p.seq().clips().map(|x| x.1).find(|c| c.covers(t))?;
                Some((c.start, c.end()))
            }) else { return };
            app.ed.edit("Mark clip", |p| (p.seq_mut().mark_in, p.seq_mut().mark_out) = (Some(a), Some(b)));
        }),
    cmd("mark-clear", "Clear marks", ("Mark", 103), Icon::MarkClear, &["Alt+X"], "", marked,
        |app| app.ed.edit("Clear marks", |p| (p.seq_mut().mark_in, p.seq_mut().mark_out) = (None, None))),
    cmd("go-in", "Go to in mark", ("Mark", 110), Icon::ArrowLeft, &["Shift+I"], "", marked, |app| {
        let t = app.ed.project().seq().range().0;
        app.seek(t);
    }),
    cmd("go-out", "Go to out mark", ("Mark", 111), Icon::ArrowRight, &["Shift+O"], "", marked, |app| {
        let t = app.ed.project().seq().range().1;
        app.seek(t);
    }),
    cmd("extract", "Cut out marked part", ("Mark", 200), Icon::RippleDelete, &["Ctrl+Shift+X"],
        "Removes everything between the marks and closes the gap.", marked, |app| {
            let t = app.ed.project().seq().range().0;
            app.ed.edit("Cut out marked part", edit::extract);
            app.seek(t);
        }),
    cmd("lift", "Empty marked part", ("Mark", 201), Icon::Delete, &[],
        "Removes everything between the marks and leaves a gap.", marked,
        |app| { app.ed.edit("Empty marked part", edit::lift); }),
    cmd("keep-only", "Keep only marked part", ("Mark", 202), Icon::Crop, &[],
        "Removes everything outside of the marks.", marked, |app| {
            app.ed.edit("Keep only marked part", edit::keep_only);
            app.seek(Time::ZERO);
        }),
    cmd("marker-add", "Add marker", ("Mark", 300), Icon::Marker, &["M"],
        "At the playhead, also while playing. On a marker: changes it.", open, |app| {
            let t = app.playhead;
            let there = app.ed.project().seq().markers.iter().find(|m| m.t == t).map(|m| m.id);
            match there {
                Some(id) => edit_marker(app, id),
                None => new_marker(app, t),
            }
        }),
    cmd("marker-edit", "Edit marker…", ("Mark", 301), Icon::Edit, &["Shift+M"],
        "Name, colour and note of the marker that is selected or nearest to the playhead.", has_markers, |app| {
            if let Some(id) = nearest_marker(app) { edit_marker(app, id) }
        }),
    cmd("marker-next", "Next marker", ("Mark", 302), Icon::ArrowRight, &["Shift+Down"], "", has_markers,
        |app| go_marker(app, true)),
    cmd("marker-previous", "Previous marker", ("Mark", 303), Icon::ArrowLeft, &["Shift+Up"], "", has_markers,
        |app| go_marker(app, false)),
    cmd("marker-delete", "Delete marker", ("Mark", 304), Icon::Delete, &["Alt+M"],
        "The marker that is selected or nearest to the playhead.", has_markers, |app| {
            if let Some(id) = nearest_marker(app) { app.ed.edit("Delete marker", |p| edit::remove_marker(p, id)); }
        }),
    cmd("markers-delete", "Delete all markers", ("Mark", 305), Icon::Delete, &[], "", has_markers,
        |app| app.ed.edit("Delete all markers", edit::remove_all_markers)),
];

/// The selected clips.
pub(super) fn picked(app: &App) -> Vec<ClipId> {
    app.sel.clips.iter().collect()
}

/// Whether something with a speed is selected.
fn moving(app: &App) -> bool {
    let p = app.ed.project();
    app.sel.clips.iter().filter_map(|c| p.seq().clip(c)).any(|c| match &c.source {
        Source::Media { .. } => p.media_of(c).is_some_and(|m| m.kind != MediaKind::Image),
        s => matches!(s, Source::Sequence { .. }),
    })
}

fn can_paste(app: &App) -> bool {
    open(app) && !app.ui.timeline.clipboard.clips.is_empty()
}

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(app: &App, what: Action) -> bool {
    let s = &app.sel;
    match what {
        Action::Cut | Action::Copy | Action::Duplicate => some(app),
        Action::Paste => can_paste(app),
        Action::Delete => some(app) || s.gap.is_some() || s.transition.is_some() || s.marker.is_some(),
        Action::SelectAll => any(app),
        Action::Deselect => {
            can(app, Action::Delete) || s.track.is_some() || app.ui.timeline.grab.is_some()
        }
        Action::Rename => s.clips.len() == 1 || s.track.is_some() || (some(app) && s.lead(app.ed.project()).is_some()),
    }
}

/// Carries out a common command; only called if [`can`] says so.
pub fn act(app: &mut App, what: Action) {
    let ids = picked(app);
    match what {
        Action::Copy => copy(app),
        Action::Cut => {
            copy(app);
            let ripple = app.settings.editing.close_gaps;
            app.ed.edit("Cut clips", |p| edit::delete(p, &ids, ripple));
        }
        Action::Paste => {
            let (at, track) = (app.playhead, app.sel.track);
            paste(app, at, track, Place::Overwrite);
        }
        Action::Duplicate => {
            // right behind the selection; what follows makes room
            let Some((a, b)) = selected_span(app) else { return };
            let new = app.ed.edit("Duplicate clips", |p| edit::duplicate(p, &ids, b - a, (0, 0), Place::Insert));
            app.sel.set_clips(new);
        }
        Action::Delete => delete(app, app.settings.editing.close_gaps),
        Action::SelectAll => select_from(app, Time::ZERO, None),
        Action::Deselect => {
            let grab = &mut app.ui.timeline.grab;
            if grab.as_ref().is_some_and(|g| matches!(g.what, What::Band { .. } | What::Zoom)) {
                *grab = None;
            }
            app.sel.clear();
            app.sel.track = None;
        }
        Action::Rename => match (app.sel.lead(app.ed.project()), app.sel.track) {
            (Some(c), _) => {
                let d = RenameClip::new(app.ed.project(), c.id);
                app.open(d);
            }
            (None, Some(r)) => app.ui.timeline.rename = Some(Rename::Track(r)),
            _ => {}
        },
    }
}

/// Opens what a clip shows: a nested sequence in its own tab, a file in the source viewer, else the inspector.
pub fn open_clip(app: &mut App, id: ClipId) {
    let p = app.ed.project().clone();
    let Some(c) = p.seq().clip(id) else { return };
    match &c.source {
        Source::Sequence { id } => open_sequence(app, *id),
        Source::Media { id, .. } => {
            app.sel.media.only(*id);
            let at = if c.covers(app.playhead) { app.playhead } else { c.start };
            crate::panels::source::open(app, *id, Some(c.source_time(at)));
        }
        _ => app.dock.show_panel(Panel::Inspector),
    }
}

/// Opens a sequence of the project in its own tab.
pub fn open_sequence(app: &mut App, id: SeqId) {
    if app.ed.project().sequence(id).is_some() && app.ed.project().active != id {
        // looking at something else isn't an edit
        app.ed.live(|p| p.active = id);
    }
}

/// "Sequence 2", or the next number that is free.
fn free_name(p: &Project, base: &str) -> String {
    let taken = |n: &String| p.sequences.iter().any(|s| &s.name == n);
    (p.sequences.len() + 1..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap_or_default()
}

/// Selects everything that ends after t, on one track or on all that aren't locked.
pub(super) fn select_from(app: &mut App, t: Time, track: Option<TrackRef>) {
    let p = app.ed.project().clone();
    let tracks = p.seq().all_tracks().filter(|(r, x)| !x.lock && track.is_none_or(|t| t == *r));
    let ids = tracks.flat_map(|(_, x)| &x.clips).filter(|c| c.end() > t).map(|c| c.id);
    app.sel.set_clips(ids.collect::<Vec<_>>());
}

/// The track that is chosen, or the one of the selected clip.
fn a_track(app: &App) -> Option<TrackRef> {
    app.sel.track.or_else(|| Some(app.ed.project().seq().find(app.sel.clips.lead()?)?.0))
}

fn span_of<'a>(clips: impl Iterator<Item = &'a Clip>) -> Option<(Time, Time)> {
    clips.fold(None, |s: Option<(Time, Time)>, c| {
        let (a, b) = s.unwrap_or((c.start, c.end()));
        Some((a.min(c.start), b.max(c.end())))
    })
}

fn selected_span(app: &App) -> Option<(Time, Time)> {
    let seq = app.ed.project().seq();
    span_of(app.sel.clips.iter().filter_map(|c| seq.clip(c)))
}

/// The selected clips from start to end, else the marked part.
fn span(app: &App) -> Option<(Time, Time)> {
    selected_span(app).or_else(|| marked(app).then(|| app.ed.project().seq().range()))
}

/// The gap that is selected, or the one at the playhead.
fn gap(app: &App) -> Option<Gap> {
    let seq = app.ed.project().seq();
    app.sel.gap.or_else(|| {
        let at = |r| edit::gap_at(seq, r, app.playhead).map(|(from, to)| Gap { track: r, from, to });
        match app.sel.track {
            Some(r) => at(r),
            None => seq.all_tracks().find_map(|(r, _)| at(r)),
        }
    })
}

fn split(app: &mut App, all: bool) {
    let (t, p) = (app.playhead, app.ed.project().clone());
    let mut ids = picked(app);
    ids.retain(|c| p.seq().clip(*c).is_some_and(|c| c.start < t && t < c.end()));
    let only = (!all && !ids.is_empty()).then_some(ids);
    let new = app.ed.edit("Split clips", |p| edit::split(p, t, only.as_deref()));
    if new.is_empty() {
        app.toasts.info("There is nothing to split at the playhead.");
    } else if only.is_some() {
        // the right pieces, so that the next split goes on with them
        app.sel.set_clips(new);
    }
}

fn trim_to(app: &mut App, edge: Edge, ripple: bool) {
    let (t, p) = (app.playhead, app.ed.project().clone());
    let mut ids = picked(app);
    ids.retain(|c| p.seq().clip(*c).is_some_and(|c| c.start < t && t < c.end()));
    let only = (!ids.is_empty()).then_some(ids);
    let label = if edge == Edge::Start { "Trim start" } else { "Trim end" };
    match app.ed.edit(label, |p| edit::trim_to(p, t, edge, only.as_deref(), ripple)) {
        Some(t) => app.seek(t),
        None => app.toasts.info("There is no clip at the playhead."),
    }
}

fn copy(app: &mut App) {
    let p = app.ed.project().clone();
    let ids = picked(app);
    app.ui.timeline.clipboard = edit::copy(&p, &ids);
    // "Paste attributes" works after an ordinary copy too
    app.run("copy-attributes");
    // the names, for other programs; Windows also only tells of Ctrl+V while its clipboard holds something
    let names: Vec<String> = ids.iter().filter_map(|c| p.seq().clip(*c)).map(|c| p.clip_name(c)).collect();
    app.ctx.copy_text(names.join("\n"));
}

pub(super) fn paste(app: &mut App, at: Time, track: Option<TrackRef>, mode: Place) {
    let board = app.ui.timeline.clipboard.clone();
    let new = app.ed.edit("Paste clips", |p| edit::paste(p, &board, at, mode, track));
    if new.is_empty() {
        app.toasts.warn("Nothing was pasted: the track is locked.");
        return;
    }
    app.sel.set_clips(new);
    if app.settings.editing.paste_moves_playhead
        && let Some((_, end)) = selected_span(app)
    {
        app.seek(end);
    }
}

fn delete(app: &mut App, ripple: bool) {
    let ids = picked(app);
    if !ids.is_empty() {
        app.ed.edit("Delete clips", |p| edit::delete(p, &ids, ripple));
    } else if let Some(cut) = app.sel.transition.take() {
        app.ed.edit("Remove transition", |p| remove_transition(p, cut));
    } else if let Some(g) = app.sel.gap {
        if !app.ed.edit("Close gap", |p| edit::close_gap(p, g.track, g.from)) {
            app.toasts.warn("Clips on other tracks are in the way.");
        }
    } else if let Some(id) = app.sel.marker.take() {
        app.ed.edit("Delete marker", |p| edit::remove_marker(p, id));
    }
}

/// The transition at one end of a clip.
pub(super) fn transition_of(p: &Project, cut: Cut) -> Option<Transition> {
    let c = p.seq().clip(cut.clip)?;
    if cut.start { c.trans_in } else { c.trans_out }
}

/// The same end of a clip and of the sound linked to it.
fn transition_family(p: &Project, cut: Cut) -> Vec<ClipId> {
    let place = |c: &Clip| if cut.start { c.start } else { c.end() };
    let Some(at) = p.seq().clip(cut.clip).map(place) else { return vec![] };
    let ids = edit::linked(p.seq(), &[cut.clip]);
    ids.into_iter().filter(|c| p.seq().clip(*c).is_some_and(|c| place(c) == at)).collect()
}

/// Changes a transition, and that of the linked sound, as far as the clips are long enough.
pub(crate) fn change_transition(p: &mut Project, cut: Cut, f: impl Fn(&mut Transition)) {
    let frame = p.seq().fps.frame_dur();
    for id in transition_family(p, cut) {
        let seq = p.seq();
        let Some((r, i)) = seq.find(id) else { continue };
        let clips = &seq.track(r).map(|t| &t.clips).unwrap();
        let mut most = clips[i].dur;
        if let Some(b) = i.checked_sub(1).map(|i| &clips[i]).filter(|b| cut.start && b.end() == clips[i].start) {
            most = most.min(b.dur);
        }
        let Some(c) = p.seq_mut().clip_mut(id) else { continue };
        if let Some(t) = if cut.start { &mut c.trans_in } else { &mut c.trans_out } {
            let kind = t.kind;
            f(t);
            t.dur = t.dur.clamp(frame, most.max(frame));
            if r.kind == TrackKind::Audio {
                t.kind = kind;
            }
        }
    }
}

pub(super) fn remove_transition(p: &mut Project, cut: Cut) {
    for id in transition_family(p, cut) {
        if let Some(c) = p.seq_mut().clip_mut(id) {
            *(if cut.start { &mut c.trans_in } else { &mut c.trans_out }) = None;
        }
    }
}

fn transition(app: &mut App) {
    let s = &app.settings.editing;
    let kind = s.default_transition;
    let p = app.ed.project().clone();
    let seq = p.seq();
    let ids = picked(app);
    let sound = |id: &ClipId| seq.find(*id).is_some_and(|x| x.0.kind == TrackKind::Audio);
    let dur = Time::from_secs(if !ids.is_empty() && ids.iter().all(sound) { s.crossfade } else { s.transition });
    if ids.is_empty() {
        // cuts between two clips first; without any, the start or end of a clip
        let cuts = seq.video.iter().enumerate().filter(|(_, t)| !t.lock).flat_map(|(i, t)| {
            let pairs = t.clips.windows(2).filter(|w| w[0].end() == w[1].start && w[1].text().is_none());
            pairs.map(move |w| (w[1].start, Some(TrackRef::video(i))))
        });
        let now = app.playhead;
        let near = cuts.filter(|_| app.sel.track.is_none()).min_by_key(|c| (c.0 - now).abs());
        let (t, track) = near.unwrap_or((now, app.sel.track));
        if app.ed.edit("Add transition", |p| edit::add_transition_at(p, t, track, kind, dur)) == 0 {
            app.toasts.info("There is no cut for a transition.");
        }
    } else if ids.iter().all(|c| seq.clip(*c).is_some_and(|c| c.trans_in.is_some())) {
        app.ed.edit("Remove transitions", |p| edit::remove_transitions(p, &ids));
    } else {
        app.ed.edit("Add transition", |p| edit::add_transition(p, &ids, kind, dur));
    }
}

/// The last nudge: when, the state after it, how far in all, and which clips. The next one goes on with it, so that a
/// row of nudges is one step to undo.
pub(super) struct Nudged {
    at: Instant,
    revision: u64,
    frames: i64,
    ids: Vec<ClipId>,
}

fn nudge(app: &mut App, side: i64, far: bool) {
    let s = &app.settings.editing;
    let mut n = side * if far { s.nudge_big } else { s.nudge }.max(1) as i64;
    let ids = picked(app);
    if let Some(x) = app.ui.timeline.nudged.take()
        && (x.revision, &x.ids) == (app.ed.revision(), &ids)
        && x.at.elapsed() < Duration::from_millis(1200)
    {
        n += x.frames;
        app.ed.undo();
    }
    let p = app.ed.project().clone();
    let n = room(p.seq(), &ids, n);
    if n != 0 {
        let dt = p.seq().fps.time(n);
        app.ed.edit("Nudge clips", |p| edit::move_clips(p, &ids, dt, (0, 0), Place::Overwrite));
    }
    let revision = app.ed.revision();
    app.ui.timeline.nudged = (n != 0).then(|| Nudged { at: Instant::now(), revision, frames: n, ids });
}

/// How many of n frames these clips can move before one touches a clip that stays.
fn room(seq: &Sequence, ids: &[ClipId], n: i64) -> i64 {
    let ids: HashSet<ClipId> = ids.iter().copied().collect();
    let mut most = n.abs();
    for (_, t) in seq.all_tracks().filter(|(_, t)| !t.lock) {
        for (i, c) in t.clips.iter().enumerate().filter(|(_, c)| ids.contains(&c.id)) {
            let free = if n > 0 {
                t.clips.get(i + 1).filter(|x| !ids.contains(&x.id)).map(|x| x.start - c.end())
            } else {
                let before = i.checked_sub(1).map(|i| &t.clips[i]);
                match before {
                    Some(x) if ids.contains(&x.id) => None,
                    x => Some(c.start - x.map_or(Time::ZERO, |x| x.end())),
                }
            };
            most = free.map_or(most, |f| most.min(seq.fps.frame(f)));
        }
    }
    most.max(0) * n.signum()
}

fn change_track(app: &mut App, up: i32) {
    let ids = picked(app);
    let p = app.ed.project().clone();
    let on = |k| p.seq().tracks(k).iter().flat_map(|t| &t.clips).any(|c| ids.contains(&c.id));
    // as with the mouse, sound stays where it is when pictures move; audio tracks count downwards
    let by = if on(TrackKind::Video) { (up, 0) } else { (0, -up) };
    let low = |k| p.seq().tracks(k).iter().position(|t| t.clips.iter().any(|c| ids.contains(&c.id))).unwrap_or(0) as i32;
    let by = (by.0.max(-low(TrackKind::Video)), by.1.max(-low(TrackKind::Audio)));
    if by != (0, 0) {
        app.ed.edit("Move clips", |p| edit::move_clips(p, &ids, Time::ZERO, by, Place::Overwrite));
    }
}

fn nest(app: &mut App) {
    let ids = picked(app);
    let name = free_name(app.ed.project(), "Nested");
    if let Some(id) = app.ed.edit("Nest clips", |p| edit::nest(p, &ids, &name)) {
        let new = edit::linked(app.ed.project().seq(), &[id]);
        app.sel.set_clips(new);
    }
}

fn add_track(app: &mut App, kind: TrackKind) {
    let r = app.ed.edit("Add track", |p| edit::add_track(p, kind));
    app.sel.track = Some(r);
}

pub(super) fn delete_track(app: &mut App, r: TrackRef) {
    if app.ed.edit(&format!("Delete track {}", r.code()), |p| edit::remove_track(p, r)) {
        app.sel.track = None;
    } else {
        app.toasts.warn("A locked track, or the last one of its kind, can't be deleted.");
    }
}

/// The height of a track; not a step to undo.
pub(super) fn set_height(app: &mut App, r: TrackRef, h: f32) {
    // the height new tracks have means "the usual one"
    let h = if h == Track::default().height { h + 0.5 } else { h };
    app.ed.live(|p| {
        if let Some(t) = p.seq_mut().track_mut(r) {
            t.height = h;
        }
    });
}

fn taller(app: &mut App, by: f32) {
    let fit = |h: f32| (h + by).clamp(view::MIN_TRACK, view::MAX_TRACK);
    let s = &mut app.settings.timeline;
    // whoever wants other heights doesn't want them to be chosen for him
    s.fit_tracks = false;
    (s.video_height, s.audio_height) = (fit(s.video_height), fit(s.audio_height));
    let own = |t: &&mut Track| t.height != Track::default().height;
    if app.ed.project().seq().all_tracks().any(|(_, t)| t.height != Track::default().height) {
        app.ed.live(|p| p.seq_mut().all_tracks_mut().map(|x| x.1).filter(own).for_each(|t| t.height = fit(t.height)));
    }
}

/// Closer by the factor k, around the playhead if it is in view.
pub(super) fn zoom(app: &mut App, k: f64) {
    let (p, now) = (app.ed.project().clone(), app.playhead);
    let st = &mut app.ui.timeline;
    let (v, width) = (st.view(&p), st.width());
    let x = ((now.secs() - v.left) * v.zoom) as f32;
    let at = if (0.0..width).contains(&x) { x } else { width / 2.0 };
    st.set_view(&p, v.zoomed(k, at, view::zoom_limits(p.seq().end(), p.seq().fps, width)));
}

fn mark(app: &mut App, start: bool) {
    let t = app.playhead;
    app.ed.edit(if start { "Mark in" } else { "Mark out" }, |p| {
        let s = p.seq_mut();
        if start {
            (s.mark_in, s.mark_out) = (Some(t), s.mark_out.filter(|o| *o > t));
        } else if t > Time::ZERO {
            (s.mark_in, s.mark_out) = (s.mark_in.filter(|i| *i < t), Some(t));
        }
    });
}

fn nearest_marker(app: &App) -> Option<MarkerId> {
    let markers = &app.ed.project().seq().markers;
    app.sel.marker.or_else(|| markers.iter().min_by_key(|m| (m.t - app.playhead).abs()).map(|m| m.id))
}

pub(super) fn edit_marker(app: &mut App, id: MarkerId) {
    if let Some(d) = MarkerDialog::new(app.ed.project(), id) {
        app.open(d);
    }
}

/// A marker as the settings want new ones.
fn new_marker(app: &mut App, t: Time) {
    let s = &app.settings.editing;
    let (color, ask) = (s.marker_color, s.marker_ask);
    let name = match s.marker_number {
        true => format!("Marker {}", app.ed.project().seq().markers.len() + 1),
        false => String::new(),
    };
    let id = app.ed.edit("Add marker", |p| {
        let id = edit::add_marker(p, t, &name);
        edit::change_marker(p, id, |m| m.label = color);
        id
    });
    if ask && !app.transport.playing() {
        edit_marker(app, id);
    }
}

fn go_marker(app: &mut App, next: bool) {
    let p = app.ed.project().clone();
    let m = if next { edit::next_marker(p.seq(), app.playhead) } else { edit::prev_marker(p.seq(), app.playhead) };
    if let Some(m) = m {
        app.sel.marker = Some(m.id);
        app.seek(m.t);
    }
}

/// Where "Fit to fill" puts a file: the gap that is selected, or the marked part.
fn fill_place(app: &App) -> Option<Gap> {
    let seq = app.ed.project().seq();
    let (from, to) = seq.range();
    let marks = seq.mark_in.is_some() && seq.mark_out.is_some();
    let track = app.sel.track.unwrap_or(TrackRef::video(0));
    app.sel.gap.or(marks.then_some(Gap { track, from, to }))
}

fn fit_to_fill(app: &mut App) {
    let (Some(g), Some(media)) = (fill_place(app), app.sel.media.lead()) else { return };
    let new = app.ed.edit("Fit to fill", |p| edit::fit_to_fill(p, media, Some(g.track), g.from, g.to));
    if new.is_empty() {
        app.toasts.warn("This file can't be stretched to that length.");
    } else {
        app.sel.set_clips(new);
    }
}

/// Holds the frame at the playhead: a picture of it is taken from the file, which can take a moment.
fn freeze(app: &mut App) {
    const HOLD: Time = Time(2 * TICKS);
    let (t, p) = (app.playhead, app.ed.project().clone());
    let seq = p.seq();
    let video = |c: &&Clip| c.covers(t) && p.media_of(c).is_some_and(|m| m.kind == MediaKind::Video && !m.offline);
    let chosen = app.sel.clips.iter().filter_map(|c| seq.clip(c)).find(video);
    let on_video = |c: &&Clip| seq.find(c.id).is_some_and(|x| x.0.kind == TrackKind::Video);
    let top = || seq.video.iter().rev().filter(|t| t.on && !t.lock).filter_map(|x| x.at(t)).find(video);
    let Some(c) = chosen.filter(on_video).or_else(top) else {
        app.toasts.info("Put the playhead on a video first.");
        return;
    };
    let Some(m) = p.media_of(c) else { return };
    // the same picture, in the same colours, as the viewer shows
    let size = (m.info.width, m.info.height);
    let spec = qedit_media::FrameSpec::of(m, false, c.source_time(t), m.info.fps.unwrap_or(seq.fps), size);
    let (id, name) = (c.id, m.name.clone());
    let info = MediaInfo { width: size.0, height: size.1, alpha: m.info.alpha, ..Default::default() };
    let still = format!("{} {}", name.rsplit_once('.').map_or(&*name, |x| x.0), clock(c.source_time(t)));
    app.jobs.start(
        "Freeze frame",
        move |_| {
            let dir = paths::user_dir().join("frames");
            std::fs::create_dir_all(&dir)?;
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let file = dir.join(format!("frame-{}.png", stamp.as_millis()));
            let frame = qedit_media::still(&spec)?;
            let picture = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba());
            picture.ok_or_else(|| anyhow::anyhow!("the picture is empty"))?.save(&file)?;
            Ok(file)
        },
        move |app, file| match file {
            Ok(file) => {
                let new = app.ed.edit("Freeze frame", |p| {
                    let image = MediaId(p.new_id());
                    p.media.push(Media {
                        id: image,
                        path: file,
                        rel: None,
                        name: still,
                        kind: MediaKind::Image,
                        info,
                        bin: None,
                        label: Label::None,
                        mark_in: None,
                        mark_out: None,
                        proxy: None,
                        beats: None,
                        offline: false,
                    });
                    edit::freeze(p, id, t, image, HOLD)
                });
                app.sel.set_clips(new);
            }
            Err(e) => app.toasts.error(format!("The frame could not be read: {e}")),
        },
    );
}

/// Pastes where the mouse opened the menu.
pub(super) fn paste_here(app: &mut App, track: Option<TrackRef>) {
    let at = app.ui.timeline.menu_at;
    paste(app, at, track, Place::Overwrite);
}
