//! What the hand does on the tracks: pointing, selecting, and everything that is dragged.
use super::clip as look;
use super::commands;
use super::menus::Menu;
use super::view::{self, Map, SPARE, View, Zone};
use super::{Tool, draw};
use crate::App;
use crate::icons::Icon;
use crate::panels::Panel;
use crate::panels::inspector::ramp::{level, moved, percent, speed_at};
use crate::selection::{Edge as Cut, Gap};
use crate::settings::{DropMode, Wheel, ZoomAt, DoubleClick};
use crate::widgets::{self as w, Picked};
use egui::{CursorIcon, Modifiers, PointerButton, Pos2, Rangef, Response, Ui, Vec2, vec2};
use qedit_core::edit::{self, Edge, Place, Trim};
use qedit_core::{Clip, ClipId, Key, MarkerId, MediaKind, Project, Prop, Source, Time, TrackKind, TrackRef};
use std::collections::HashSet;

/// What the mouse points at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Clip {
        id: ClipId,
        track: TrackRef,
        part: Part,
    },
    /// `length`: its end, which makes it longer or shorter.
    Transition {
        edge: Cut,
        length: bool,
    },
    Gap {
        track: TrackRef,
        from: Time,
        to: Time,
    },
    /// An empty place, or a locked track.
    Track(TrackRef),
    Above,
    Below,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Body,
    Start,
    End,
    /// The cut between this clip and the next one.
    Cut,
    FadeIn,
    FadeOut,
    Volume,
    /// A keyframe of the volume, by its number.
    Key(usize),
    /// The line of a speed that changes.
    Speed,
    /// A point of it, by its number.
    SpeedPoint(usize),
}

/// What is being dragged.
#[derive(Clone, Debug)]
pub(super) enum What {
    Move {
        /// All that move, and the track of the one under the mouse.
        ids: Vec<ClipId>,
        track: TrackRef,
        /// Starts and ends of the clips: they snap.
        edges: Vec<Time>,
        /// The lowest video and audio track with clips that move, and the number of tracks at the start.
        low: (usize, usize),
        tracks: (usize, usize),
    },
    Trim {
        edge: Edge,
        roll: bool,
    },
    Slip,
    Slide,
    Fade {
        start: bool,
    },
    Length {
        edge: Cut,
    },
    Volume {
        ids: Vec<ClipId>,
        was: f64,
    },
    Key {
        key: Key,
        /// It stays between its neighbours.
        between: (Time, Time),
    },
    /// One point of the speed curve, or the two beside a part of the line. The clips get the same curve.
    Speed {
        ids: Vec<ClipId>,
        points: Vec<usize>,
        /// How fast it is where the line was taken.
        was: f64,
    },
    /// A frame that selects what it touches, together with these.
    Band {
        keep: Picked<ClipId>,
    },
    Zoom,
    Pan,
    Playhead,
    Mark {
        start: bool,
        from: Time,
    },
    Marker {
        id: MarkerId,
        from: Time,
    },
}

/// A tag beside the mouse; without lines only its icon.
#[derive(Clone, Debug, Default)]
pub(super) struct Note {
    pub at: Pos2,
    pub lines: Vec<String>,
    pub icon: Option<Icon>,
    pub warn: bool,
}

/// What tells one step of a drag from another.
type Step = (i64, i64, u8);

/// A drag that is going on.
#[derive(Clone, Debug)]
pub(super) struct Grab {
    pub what: What,
    pub button: PointerButton,
    /// Where it began, and the time there.
    pub from: Pos2,
    pub time: Time,
    /// Where the mouse is now.
    pub at: Pos2,
    /// Places of clips before the drag, shown as outlines.
    pub was: Vec<(TrackRef, Time, Time)>,
    /// The clip that is held, as it was, and its track.
    clip: Option<(TrackRef, Clip)>,
    /// Clips whose own edges are no places to snap to.
    own: HashSet<ClipId>,
    /// What can be snapped to: with and without the own edges.
    points: (Vec<Time>, Vec<Time>),
    view: View,
    label: &'static str,
    done: Option<Step>,
    /// The last step changed nothing.
    idle: bool,
    note: Option<Note>,
}

impl Grab {
    pub fn new(what: What, m: &Map, from: Pos2) -> Grab {
        Grab {
            what,
            button: PointerButton::Primary,
            from,
            time: m.time(from.x),
            at: from,
            was: vec![],
            clip: None,
            own: HashSet::new(),
            points: (vec![], vec![]),
            view: m.view,
            label: "",
            done: None,
            idle: true,
            note: None,
        }
    }
    /// Holds this clip; it, and what is linked to it, is nothing to snap to.
    fn with(mut self, app: &App, p: &Project, id: ClipId) -> Grab {
        let seq = p.seq();
        let Some((r, i)) = seq.find(id) else { return self };
        let c = seq.track(r).map(|t| t.clips[i].clone());
        if let Some(c) = c {
            self.was = vec![(r, c.start, c.end())];
            self.clip = Some((r, c));
        }
        self.own = if app.settings.timeline.linked { edit::linked(seq, &[id]) } else { vec![id] }.into_iter().collect();
        self
    }
}

/// Begins a drag; the halves of the panel stay as high as they are until it ends.
pub(super) fn grab(app: &mut App, m: &Map, mut g: Grab) {
    let p = app.ed.project().clone();
    let playhead = !matches!(g.what, What::Playhead);
    g.points = (points(app, &p, &HashSet::new(), playhead), points(app, &p, &g.own, playhead));
    let st = &mut app.ui.timeline;
    st.hold = Some(m.hold());
    st.grab = Some(g);
}

/// Every time that attracts what is dragged, by the settings; sorted.
pub(super) fn points(app: &App, p: &Project, without: &HashSet<ClipId>, playhead: bool) -> Vec<Time> {
    let (s, seq) = (&app.settings.timeline, p.seq());
    let mut v = vec![Time::ZERO];
    if s.snap_clips {
        let clips = seq.clips().map(|x| x.1).filter(|c| !without.contains(&c.id));
        v.extend(clips.flat_map(|c| [c.start, c.end()]));
    }
    if s.snap_playhead && playhead {
        v.push(app.playhead);
    }
    if s.snap_markers {
        v.extend(seq.markers.iter().flat_map(|k| [k.t, k.t + k.dur]));
    }
    if s.snap_marks {
        v.extend([seq.mark_in, seq.mark_out].into_iter().flatten());
    }
    if s.snap_beats {
        let clips = seq.audio.iter().flat_map(|t| &t.clips).filter(|c| !without.contains(&c.id));
        v.extend(clips.flat_map(|c| edit::clip_beats(p, c, qedit_core::Rhythm::Every)).map(|b| seq.fps.round(b.t)));
    }
    v.sort_unstable();
    v.dedup();
    v
}

/// The time at x as the hand means it: on a frame, or on something close by.
pub(super) fn aim(app: &App, m: &Map, t: Time, points: &[Time], free: bool) -> (Time, Option<Time>) {
    let s = &app.settings.timeline;
    let to = if s.snap && !free { edit::snap(t, points, m.span(s.snap_reach)) } else { None };
    (to.unwrap_or_else(|| m.fps.round(t.max(Time::ZERO))), to)
}

/// What is at a place on the tracks.
pub(super) fn hit(app: &App, m: &Map, p: &Project, pos: Pos2) -> Hit {
    let track = match m.zone(pos.y) {
        Zone::Row(r) => r,
        Zone::Above | Zone::Bar => return Hit::Above,
        Zone::Below => return Hit::Below,
    };
    let (Some(row), Some(t)) = (m.row(track), p.seq().track(track)) else { return Hit::Above };
    if t.lock {
        return Hit::Track(track);
    }
    let at = m.time(pos.x);
    let next = t.clips.partition_point(|c| c.start <= at);
    let (before, after) = (next.checked_sub(1).map(|i| &t.clips[i]), t.clips.get(next));
    let on = |c: &Clip, part: Part| Hit::Clip { id: c.id, track, part };
    let Some(c) = before.filter(|c| at < c.end()) else {
        // an edge can be taken from outside too
        if let Some(c) = before.filter(|c| pos.x - m.x(c.end()) < 4.0) {
            return on(c, Part::End);
        }
        if let Some(c) = after.filter(|c| m.x(c.start) - pos.x < 4.0) {
            return on(c, Part::Start);
        }
        let gap = edit::gap_at(p.seq(), track, at);
        return gap.map_or(Hit::Track(track), |(from, to)| Hit::Gap { track, from, to });
    };
    let names = app.settings.timeline.clip_names;
    let r = m.clip(row, c);
    let below = look::parts(r, names).body;
    let body = if below.height() < 12.0 { r } else { below };
    for start in [true, false] {
        let place = look::transition_rect(m, row, c, start, names);
        if let Some(x) = place.filter(|x| x.contains(pos)) {
            let inner = if start { x.right() - pos.x } else { pos.x - x.left() };
            let edge = Cut { clip: c.id, start };
            return Hit::Transition { edge, length: inner < (x.width() * 0.3).min(6.0) };
        }
    }
    if look::has_handles(r, body) {
        let ends = [(true, c.trans_in, Part::FadeIn), (false, c.trans_out, Part::FadeOut)];
        for (start, taken, part) in ends {
            if taken.is_none() && look::fade_handle(m, c, r, body, start).distance(pos) < 6.5 {
                return on(c, part);
            }
        }
    }
    let (dl, dr) = (pos.x - r.left(), r.right() - pos.x);
    if r.width() >= 8.0 {
        let grip = (r.width() * 0.25).min(7.0);
        let previous = next.checked_sub(2).map(|i| &t.clips[i]).filter(|x| x.end() == c.start);
        if let Some(x) = previous.filter(|_| dl < 2.5) {
            return on(x, Part::Cut);
        }
        if dr < 2.5 && after.is_some_and(|x| x.start == c.end()) {
            return on(c, Part::Cut);
        }
        if dl < grip {
            return on(c, Part::Start);
        }
        if dr < grip {
            return on(c, Part::End);
        }
    }
    let heard = track.kind == TrackKind::Audio && below.height() >= 12.0 && r.width() > 12.0;
    if heard && below.y_range().contains(pos.y) {
        let near = |k: &(usize, (Key, Pos2))| k.1.1.distance(pos) < 6.0;
        if let Some((i, _)) = look::volume_keys(m, c, below).enumerate().find(near) {
            return on(c, Part::Key(i));
        }
        if (look::volume_y(below, c.get(Prop::Gain, at)) - pos.y).abs() < 4.0 {
            return on(c, Part::Volume);
        }
    }
    if look::has_speed_line(c, track.kind, body) && body.contains(pos) {
        if let Some((i, _)) = look::speed_points(m, c, body).find(|k| k.1.distance(pos) < 6.5) {
            return on(c, Part::SpeedPoint(i));
        }
        if (look::speed_y(body, c.speed_at(at)) - pos.y).abs() < 4.0 {
            return on(c, Part::Speed);
        }
    }
    on(c, Part::Body)
}

/// Selects a clip, with those linked to it unless `alone`.
pub(super) fn pick(app: &mut App, p: &Project, id: ClipId, alone: bool) {
    let mut ids = family(app, p, id, alone);
    // the one that was clicked leads: the inspector shows it
    ids.retain(|x| *x != id);
    ids.push(id);
    app.sel.set_clips(ids);
}

fn family(app: &App, p: &Project, id: ClipId, alone: bool) -> Vec<ClipId> {
    if alone || !app.settings.timeline.linked { vec![id] } else { edit::linked(p.seq(), &[id]) }
}

/// Selects everything between two clips, on the tracks between them.
fn range(app: &mut App, m: &Map, p: &Project, from: ClipId, to: ClipId) {
    let seq = p.seq();
    let place = |id| m.rows.iter().position(|r| Some(r.track) == seq.find(id).map(|x| x.0));
    let (Some(a), Some(b), Some(ca), Some(cb)) = (place(from), place(to), seq.clip(from), seq.clip(to)) else {
        return pick(app, p, to, false);
    };
    let (start, end) = (ca.start.min(cb.start), ca.end().max(cb.end()));
    let tracks = m.rows[a.min(b)..=a.max(b)].iter().filter_map(|r| seq.track(r.track)).filter(|t| !t.lock);
    let ids: Vec<ClipId> =
        tracks.flat_map(|t| &t.clips).filter(|c| c.start < end && c.end() > start).map(|c| c.id).collect();
    let ids = if app.settings.timeline.linked { edit::linked(seq, &ids) } else { ids };
    app.sel.set_clips(ids);
}

/// Pointing, clicking and the beginning of drags. Returns the sign beside the mouse.
pub(super) fn lanes(app: &mut App, ui: &Ui, m: &Map, r: &Response) -> Option<Note> {
    let (pos, mods) = ui.input(|i| (i.pointer.latest_pos(), i.modifiers));
    let pos = pos?;
    if app.ui.timeline.grab.is_some() {
        return None;
    }
    let mine = r.contains_pointer() && crate::drag::active(ui.ctx()).is_none();
    if !mine && !r.is_pointer_button_down_on() && !r.clicked() && !r.secondary_clicked() {
        app.ui.timeline.hover = None;
        return None;
    }
    let p = app.ed.project().clone();
    let here = hit(app, m, &p, pos);
    app.ui.timeline.hover = Some(here);
    let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
    if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
        app.ui.timeline.pressed = Some(here);
        press(app, m, &p, here, pos, mods);
    }
    let tool = app.ui.timeline.tool;
    if r.drag_started_by(PointerButton::Middle) {
        grab(app, m, Grab { button: PointerButton::Middle, ..Grab::new(What::Pan, m, origin) });
    } else if r.drag_started_by(PointerButton::Primary) {
        let from = app.ui.timeline.pressed.unwrap_or(here);
        let p = app.ed.project().clone();
        if let Some(g) = start(app, m, &p, from, (origin, pos), mods) {
            grab(app, m, g);
        }
    }
    if r.double_clicked() && tool == Tool::Select && !mods.any() {
        twice(app, here);
    } else if r.clicked() {
        click(app, m, &p, here, pos, mods);
    }
    if r.secondary_clicked() {
        menu(app, m, &p, here, pos);
    }
    cursor(app, ui, m, here, pos, mods)
}

fn press(app: &mut App, m: &Map, p: &Project, here: Hit, pos: Pos2, mods: Modifiers) {
    match (app.ui.timeline.tool, here) {
        (Tool::Blade, _) => {
            let Some((t, _, all)) = blade(app, m, p, here, pos, mods) else { return };
            let only = match here {
                Hit::Clip { id, .. } if !all => Some(family(app, p, id, mods.alt)),
                _ => None,
            };
            app.ed.edit("Split clips", |p| edit::split(p, t, only.as_deref()));
        }
        (Tool::Forward, _) => {
            let row = if let Zone::Row(r) = m.zone(pos.y) { Some(r) } else { None };
            commands::select_from(app, m.time(pos.x), row.filter(|_| mods.shift));
        }
        (Tool::Hand | Tool::Zoom, _) => {}
        (Tool::Select, Hit::Clip { id, part: Part::Volume, .. }) if mods.command => {
            let Some(c) = p.seq().clip(id) else { return };
            let at = m.fps.round(m.time(pos.x)).clamp(c.start, c.end());
            let t = c.source_time(at);
            let i = app.ed.edit("Add keyframe", |p| {
                let c = p.seq_mut().clip_mut(id)?;
                let v = c.get(Prop::Gain, at);
                let gain = c.props.param_mut(Prop::Gain);
                gain.set_key(t, v);
                gain.key_at(t)
            });
            if let (Some(i), Some(Hit::Clip { part, .. })) = (i, &mut app.ui.timeline.pressed) {
                *part = Part::Key(i);
            }
        }
        (Tool::Select, Hit::Clip { id, part: Part::Speed, .. }) if mods.command => {
            let Some(c) = p.seq().clip(id) else { return };
            let (ramp, i) = edit::with_point(c, c.source_time(m.time(pos.x)));
            let ids = family(app, p, id, false);
            app.ed.edit("Add speed point", |p| edit::set_ramp(p, &ids, true, |_| ramp.clone()));
            if let Some(Hit::Clip { part, .. }) = &mut app.ui.timeline.pressed {
                *part = Part::SpeedPoint(i);
            }
        }
        (tool, Hit::Clip { id, part, .. }) => {
            // with a key held it depends on what comes next, a click or a drag
            let later = tool == Tool::Select && part == Part::Body && (mods.any());
            if !later && !app.sel.clips.contains(id) {
                pick(app, p, id, mods.alt);
            }
        }
        _ => {}
    }
}

fn click(app: &mut App, m: &Map, p: &Project, here: Hit, pos: Pos2, mods: Modifiers) {
    match app.ui.timeline.tool {
        Tool::Zoom => {
            let k = if mods.alt { 0.5 } else { 2.0 };
            let limits = view::zoom_limits(m.end, m.fps, m.lanes.width());
            let v = m.view.zoomed(k, pos.x - m.lanes.left(), limits);
            app.ui.timeline.set_view(p, v);
            return;
        }
        Tool::Select | Tool::Slip | Tool::Slide => {}
        _ => return,
    }
    match here {
        Hit::Clip { id, part, .. } => {
            let anchor = app.ui.timeline.anchor.filter(|a| p.seq().clip(*a).is_some());
            if mods.command && part == Part::Body {
                let ids = family(app, p, id, mods.alt);
                let gone = app.sel.clips.contains(id);
                let mut all = app.sel.clips.clone();
                for x in ids {
                    if gone { all.remove(x) } else { all.add(x) };
                }
                app.sel.set_clips(all.iter());
            } else if let (true, Some(a)) = (mods.shift, anchor) {
                return range(app, m, p, a, id);
            } else {
                pick(app, p, id, mods.alt);
            }
            app.ui.timeline.anchor = Some(id);
        }
        Hit::Transition { edge, .. } => {
            app.sel.clear();
            app.sel.transition = Some(edge);
        }
        Hit::Gap { .. } | Hit::Track(_) | Hit::Above | Hit::Below => {
            if mods.command || mods.shift {
                return;
            }
            app.sel.clear();
            if let Hit::Gap { track, from, to } = here {
                app.sel.gap = Some(Gap { track, from, to });
            }
            if app.settings.timeline.click_seeks {
                let all = points(app, p, &HashSet::new(), false);
                let t = aim(app, m, m.time(pos.x), &all, false).0;
                app.seek(t);
            }
        }
    }
}

fn twice(app: &mut App, here: Hit) {
    match here {
        Hit::Clip { id, part: Part::Key(i), .. } => {
            app.ed.edit("Remove keyframe", |p| {
                if let Some(c) = p.seq_mut().clip_mut(id) {
                    c.props.param_mut(Prop::Gain).remove_key(i);
                    c.props.tidy(Prop::Gain);
                }
            });
        }
        Hit::Clip { id, part: Part::SpeedPoint(i), .. } => {
            let p = app.ed.project().clone();
            let Some(mut ramp) = p.seq().clip(id).map(|c| c.ramp.clone()).filter(|r| i < r.len()) else { return };
            ramp.remove(i);
            let ids = family(app, &p, id, false);
            app.ed.edit("Remove speed point", |p| edit::set_ramp(p, &ids, true, |_| ramp.clone()));
        }
        Hit::Clip { id, part: Part::Volume, .. } => {
            app.ed.edit("Reset volume", |p| {
                if let Some(c) = p.seq_mut().clip_mut(id) {
                    c.props.reset(Prop::Gain);
                }
            });
        }
        Hit::Clip { id, .. } => match app.settings.timeline.double_click {
            DoubleClick::Open => commands::open_clip(app, id),
            DoubleClick::Inspector => app.dock.show_panel(Panel::Inspector),
            DoubleClick::Rename => drop(app.run("rename")),
            DoubleClick::Speed => drop(app.run("clip-speed")),
            DoubleClick::Nothing => {}
        },
        Hit::Transition { edge, .. } => {
            app.sel.clear();
            app.sel.transition = Some(edge);
            app.dock.show_panel(Panel::Inspector);
        }
        Hit::Above => app.ed.edit("Add track", |p| {
            edit::add_track(p, TrackKind::Video);
        }),
        Hit::Below => app.ed.edit("Add track", |p| {
            edit::add_track(p, TrackKind::Audio);
        }),
        Hit::Gap { .. } | Hit::Track(_) => {}
    }
}

fn menu(app: &mut App, m: &Map, p: &Project, here: Hit, pos: Pos2) {
    app.ui.timeline.menu_at = m.fps.round(m.time(pos.x).max(Time::ZERO));
    app.ui.timeline.menu = match here {
        Hit::Clip { id, .. } => {
            if !app.sel.clips.contains(id) {
                pick(app, p, id, false);
            }
            Menu::Clip
        }
        Hit::Transition { edge, .. } => {
            app.sel.clear();
            app.sel.transition = Some(edge);
            Menu::Transition
        }
        Hit::Gap { track, from, to } => {
            app.sel.clear();
            app.sel.gap = Some(Gap { track, from, to });
            Menu::Gap(track)
        }
        Hit::Track(r) => Menu::Empty(Some(r)),
        Hit::Above | Hit::Below => Menu::Empty(None),
    };
}

/// The cut the blade would make here: its time, the track, and whether through all of them.
fn blade(app: &App, m: &Map, p: &Project, here: Hit, pos: Pos2, mods: Modifiers) -> Option<(Time, TrackRef, bool)> {
    let track = match (here, m.zone(pos.y)) {
        (Hit::Clip { track, .. }, _) => track,
        (Hit::Transition { .. }, Zone::Row(r)) => r,
        (_, _) if mods.shift => TrackRef::video(0),
        _ => return None,
    };
    let seq = p.seq();
    let mut marks: Vec<Time> = seq.markers.iter().map(|k| k.t).collect();
    marks.extend([Some(app.playhead), seq.mark_in, seq.mark_out].into_iter().flatten());
    marks.sort_unstable();
    Some((aim(app, m, m.time(pos.x), &marks, false).0, track, mods.shift))
}

/// The shape of the mouse, a hint in the status bar, and a sign beside the mouse where the shape alone doesn't tell.
fn cursor(app: &mut App, ui: &Ui, m: &Map, here: Hit, pos: Pos2, mods: Modifiers) -> Option<Note> {
    use CursorIcon as C;
    let sign = |icon| Some(Note { at: pos, icon: Some(icon), ..Default::default() });
    let shape = |c| ui.ctx().set_cursor_icon(c);
    let hint = |t: &str| w::hint(ui.ctx(), t);
    match app.ui.timeline.tool {
        Tool::Select => match here {
            Hit::Clip { part, .. } => match part {
                Part::Body => {
                    hint("Drag to move, Ctrl+drag to insert, Alt+drag to copy. Alt+click: without what is linked.");
                    if mods.alt {
                        shape(C::Copy);
                    }
                }
                Part::Start | Part::End => {
                    hint("Drag to trim. Ctrl: what follows moves along. Alt: without what is linked.");
                    shape(C::ResizeHorizontal);
                    if mods.command {
                        return sign(Icon::Ripple);
                    }
                }
                Part::Cut => {
                    hint("Drag to move the cut: one clip gets longer, the other one shorter.");
                    shape(C::ResizeColumn);
                    return sign(Icon::Roll);
                }
                Part::FadeIn | Part::FadeOut => {
                    hint("Drag to fade.");
                    shape(C::PointingHand);
                }
                Part::Volume => {
                    hint("Drag to change the volume, Shift for small steps. Ctrl+click adds a keyframe.");
                    shape(C::ResizeVertical);
                }
                Part::Key(_) => {
                    hint("Drag to move the keyframe, double-click to remove it.");
                    shape(C::PointingHand);
                }
                Part::Speed => {
                    hint("Drag to make this part faster or slower. Ctrl+click adds a speed point.");
                    shape(C::ResizeVertical);
                }
                Part::SpeedPoint(_) => {
                    hint("Drag up for faster, down for slower, or sideways. Double-click removes the point.");
                    shape(C::PointingHand);
                }
            },
            Hit::Transition { length, .. } => {
                hint("Drag its end to change the length, double-click for more.");
                shape(if length { C::ResizeHorizontal } else { C::PointingHand });
            }
            Hit::Gap { .. } => hint("Click and press Del to close the gap."),
            _ => {}
        },
        Tool::Forward => {
            hint("Selects everything from here on. Shift: only on this track.");
            return sign(Icon::TrackSelect);
        }
        Tool::Blade => {
            hint("Click to cut. Shift: all tracks. Alt: without what is linked.");
            let p = app.ed.project().clone();
            app.ui.timeline.blade = blade(app, m, &p, here, pos, mods);
            shape(C::None);
            draw::razor(ui, pos);
        }
        Tool::Slip | Tool::Slide => {
            let slip = app.ui.timeline.tool == Tool::Slip;
            hint(if slip {
                "Drag a clip to show another part of its file in the same place."
            } else {
                "Drag a clip between its neighbours: they get longer and shorter."
            });
            if matches!(here, Hit::Clip { .. }) {
                shape(C::ResizeHorizontal);
            }
            return sign(if slip { Icon::Slip } else { Icon::Slide });
        }
        Tool::Hand => shape(C::Grab),
        Tool::Zoom => {
            hint("Click to zoom in, Alt+click to zoom out, or drag over what you want to see.");
            return sign(if mods.alt { Icon::ZoomOut } else { Icon::ZoomIn });
        }
    }
    None
}

fn movement(app: &App, m: &Map, p: &Project, id: ClipId, from: Pos2) -> Option<Grab> {
    let seq = p.seq();
    let ids: HashSet<ClipId> = app.sel.clips.iter().collect();
    let open = seq.all_tracks().filter(|(_, t)| !t.lock);
    let all: Vec<(TrackRef, &Clip)> =
        open.flat_map(|(r, t)| t.clips.iter().map(move |c| (r, c))).filter(|x| ids.contains(&x.1.id)).collect();
    let track = all.iter().find(|x| x.1.id == id)?.0;
    let low = |k| all.iter().filter(|x| x.0.kind == k).map(|x| x.0.index).min().unwrap_or(0);
    let mut edges: Vec<Time> = all.iter().flat_map(|x| [x.1.start, x.1.end()]).collect();
    edges.sort_unstable();
    edges.dedup();
    let list: Vec<ClipId> = all.iter().map(|x| x.1.id).collect();
    let what = What::Move {
        track,
        edges,
        low: (low(TrackKind::Video), low(TrackKind::Audio)),
        tracks: (seq.video.len(), seq.audio.len()),
        ids: list,
    };
    let mut g = Grab::new(what, m, from).with(app, p, id);
    g.was = all.iter().map(|(r, c)| (*r, c.start, c.end())).collect();
    g.own = ids;
    Some(g)
}

/// The drag that begins at a place, if there is one for it.
fn start(
    app: &mut App,
    m: &Map,
    p: &Project,
    from: Hit,
    (origin, pos): (Pos2, Pos2),
    mods: Modifiers,
) -> Option<Grab> {
    let band = |app: &App| {
        let keep = if mods.shift || mods.command { app.sel.clips.clone() } else { Picked::default() };
        Some(Grab::new(What::Band { keep }, m, origin))
    };
    let tool = app.ui.timeline.tool;
    let Hit::Clip { id, part, track } = from else {
        return match (tool, from) {
            (Tool::Hand, _) => Some(Grab::new(What::Pan, m, origin)),
            (Tool::Zoom, _) => Some(Grab::new(What::Zoom, m, origin)),
            (Tool::Forward, _) => {
                let first = app.sel.clips.iter().filter_map(|c| p.seq().clip(c)).min_by_key(|c| c.start);
                movement(app, m, p, first?.id, origin)
            }
            (Tool::Select, Hit::Transition { edge, length: true }) => {
                Some(Grab::new(What::Length { edge }, m, origin).with(app, p, edge.clip))
            }
            (Tool::Select | Tool::Slip | Tool::Slide, Hit::Gap { .. } | Hit::Track(_) | Hit::Above | Hit::Below) => {
                band(app)
            }
            _ => None,
        };
    };
    let hold = |what, at| Some(Grab::new(what, m, at).with(app, p, id));
    match (tool, part) {
        (Tool::Hand, _) => hold(What::Pan, origin),
        (Tool::Zoom, _) => hold(What::Zoom, origin),
        (Tool::Blade, _) => None,
        (Tool::Slip, _) => hold(What::Slip, origin),
        (Tool::Slide, _) => hold(What::Slide, origin),
        (Tool::Forward, _) | (_, Part::Body) => {
            if !app.sel.clips.contains(id) {
                pick(app, p, id, false);
            }
            movement(app, m, p, id, origin)
        }
        (_, Part::Start) => hold(What::Trim { edge: Edge::Start, roll: false }, origin),
        (_, Part::End) => hold(What::Trim { edge: Edge::End, roll: false }, origin),
        (_, Part::Cut) => {
            let mut g = hold(What::Trim { edge: Edge::End, roll: true }, origin)?;
            // the clip on the other side of the cut gives way
            let end = g.clip.as_ref()?.1.end();
            let next = p.seq().track(track)?.clips.iter().find(|c| c.start == end)?;
            g.own.extend(family(app, p, next.id, false));
            g.was.push((track, next.start, next.end()));
            Some(g)
        }
        (_, Part::FadeIn) => hold(What::Fade { start: true }, origin),
        (_, Part::FadeOut) => hold(What::Fade { start: false }, origin),
        (_, Part::Volume) => {
            let c = p.seq().clip(id)?;
            let audio = p.seq().audio.iter().flat_map(|t| &t.clips);
            let ids = audio.filter(|c| app.sel.clips.contains(c.id)).map(|c| c.id).collect();
            hold(What::Volume { ids, was: c.get(Prop::Gain, m.time(pos.x)) }, pos)
        }
        (_, Part::Key(i)) => {
            let keys = p.seq().clip(id)?.props.param(Prop::Gain).keys;
            let key = *keys.get(i)?;
            let before = i.checked_sub(1).map_or(-Time::MAX, |i| keys[i].t + Time(1));
            let after = keys.get(i + 1).map_or(Time::MAX, |k| k.t - Time(1));
            hold(What::Key { key, between: (before, after) }, pos)
        }
        (_, Part::Speed | Part::SpeedPoint(_)) => {
            let c = p.seq().clip(id)?;
            let ids = family(app, p, id, false);
            let (was, points) = if let Part::SpeedPoint(i) = part {
                (c.ramp.get(i)?.speed * c.speed, vec![i])
            } else {
                let at = m.time(pos.x);
                let after = c.ramp.partition_point(|k| k.at <= c.source_time(at));
                let beside = [after.checked_sub(1), Some(after).filter(|i| *i < c.ramp.len())];
                (c.speed_at(at), beside.into_iter().flatten().collect())
            };
            hold(What::Speed { ids, points, was }, pos)
        }
    }
}

/// Goes on with the drag and ends it when the button is let go. Returns the tag beside the mouse.
pub(super) fn drag(app: &mut App, ui: &Ui, m: &Map) -> Option<Note> {
    let mut g = app.ui.timeline.grab.take()?;
    if app.drag_cancelled() {
        app.ui.timeline.hold = None;
        return None;
    }
    let (down, pos, mods) =
        ui.input(|i| (i.pointer.button_down(g.button), i.pointer.latest_pos(), i.modifiers));
    g.at = pos.unwrap_or(g.at);
    creep(app, ui, m, &g);
    step(app, ui, m, &mut g, mods);
    if down {
        let note = g.note.clone().map(|n| Note { at: g.at, ..n });
        app.ui.timeline.grab = Some(g);
        return note;
    }
    let st = &mut app.ui.timeline;
    (st.hold, st.snapped) = (None, None);
    if matches!(g.what, What::Zoom) && (g.at.x - g.from.x).abs() > 5.0 {
        let (a, b) = (g.time.secs(), m.time(g.at.x).secs());
        let v = View::of(a.min(b), a.max(b), m.lanes.width());
        let most = view::zoom_limits(m.end, m.fps, m.lanes.width()).1;
        let p = app.ed.project().clone();
        st.set_view(&p, View { zoom: v.zoom.min(most), up: m.view.up, down: m.view.down, ..v });
    }
    if g.done.is_some() {
        if g.idle { app.ed.cancel() } else { app.ed.end() }
    }
    None
}

/// Near a border the view moves along.
fn creep(app: &mut App, ui: &Ui, m: &Map, g: &Grab) {
    let margin = match g.what {
        What::Move { .. } | What::Trim { .. } | What::Slide | What::Band { .. } => 18.0,
        What::Playhead | What::Mark { .. } | What::Marker { .. } => 0.0,
        _ => return,
    };
    let l = m.lanes.shrink2(vec2(margin, 0.0));
    let out = if g.at.x < l.left() { g.at.x - l.left() } else { (g.at.x - l.right()).max(0.0) };
    let mut v = m.view;
    if (g.at.x - g.from.x).abs() > 8.0 && out != 0.0 {
        let dt = ui.input(|i| i.stable_dt).min(0.05) as f64;
        v.left = (v.left + (out * 16.0).clamp(-2600.0, 2600.0) as f64 * dt / v.zoom).max(0.0);
    }
    if matches!(g.what, What::Move { .. } | What::Band { .. }) {
        let (top, bottom) = (m.rows.first().map_or(0.0, |r| r.top), m.rows.last().map_or(0.0, |r| r.bottom()));
        if g.at.y < m.video.top() + 8.0 && top - SPARE < m.video.top() - 1.0 {
            v.up += 5.0;
        } else if g.at.y > m.audio.bottom() - 8.0 && bottom + SPARE > m.audio.bottom() + 1.0 {
            v.down += 5.0;
        }
    }
    if v != m.view {
        let p = app.ed.project().clone();
        app.ui.timeline.set_view(&p, v);
        ui.ctx().request_repaint();
    }
}

/// One step of a drag, always applied to how things were at its start. None if it is the one already done.
fn redo<R>(
    app: &mut App,
    g: &mut Grab,
    step: Step,
    idle: bool,
    label: &'static str,
    f: impl FnOnce(&mut Project) -> R,
) -> Option<R> {
    if (g.done == Some(step) && g.label == label) || (g.done.is_none() && idle) {
        return None;
    }
    if g.done.is_some() && g.label != label {
        app.ed.cancel();
        g.done = None;
    }
    if g.done.is_none() { app.ed.begin(label) } else { app.ed.restart() }
    (g.done, g.idle, g.label) = (Some(step), idle, label);
    (!idle).then(|| app.ed.live(f))
}

/// Why the edge of a clip doesn't go further.
fn limit(p: &Project, id: ClipId, edge: Edge) -> &'static str {
    let Some(c) = p.seq().clip(id) else { return "" };
    let frame = p.seq().fps.frame_dur();
    if c.dur <= frame {
        return "It can't be shorter";
    }
    let len = match &c.source {
        Source::Media { .. } => p.media_of(c).filter(|m| m.kind != MediaKind::Image).map(|m| m.info.dur),
        Source::Sequence { id } => p.sequence(*id).map(|s| s.end()),
        _ => None,
    };
    let Some(len) = len else { return "No room" };
    let tail = (edge == Edge::End) != c.reversed;
    let end = if tail { c.source_end() + frame.scale(c.speed_at(c.end())) > len } else { c.offset < frame };
    match (end, edge) {
        (true, Edge::Start) => "The file starts here",
        (true, Edge::End) => "The file ends here",
        _ => "No room",
    }
}

/// Changes the volume of a clip by so many decibels, with all its keyframes.
fn louder(c: &mut Clip, by: f64) {
    let (lo, hi) = (Prop::Gain.meta().min, Prop::Gain.meta().max);
    let gain = c.props.param_mut(Prop::Gain);
    gain.value = (gain.value + by).clamp(lo, hi);
    gain.keys.iter_mut().for_each(|k| k.v = (k.v + by).clamp(lo, hi));
    c.props.tidy(Prop::Gain);
}

fn decibels(db: f64) -> String {
    if db <= Prop::Gain.meta().min + 0.5 { "Silent".into() } else { format!("{db:+.1} dB").replace('-', "−") }
}

fn step(app: &mut App, ui: &Ui, m: &Map, g: &mut Grab, mods: Modifiers) {
    let style = app.settings.look.timecode;
    let text = |t: Time, sign: bool| view::amount(style, m.fps, t, sign);
    let shape = |c| ui.ctx().set_cursor_icon(c);
    let raw = m.time(g.at.x) - g.time;
    let alone = mods.alt || !app.settings.timeline.linked;
    let what = g.what.clone();
    let held = g.clip.clone();
    // the part of the held clip where its sound is drawn
    let body = |app: &App| {
        let (r, c) = held.as_ref()?;
        Some(look::parts(m.clip(m.row(*r)?, c), app.settings.timeline.clip_names).body)
    };
    let mut mark = None;
    let lines = |lines: Vec<String>| Some(Note { lines, ..Default::default() });
    match what {
        What::Move { ids, track, edges, low, tracks } => {
            let Some((_, c)) = &held else { return };
            shape(if mods.alt { CursorIcon::Copy } else { CursorIcon::Grabbing });
            let copy = mods.alt;
            let mut dt = raw;
            if app.settings.timeline.snap && !mods.shift {
                let reach = m.span(app.settings.timeline.snap_reach);
                let points = if copy { &g.points.0 } else { &g.points.1 };
                let near = edges.iter().filter_map(|&e| Some((edit::snap(e + raw, points, reach)?, e)));
                if let Some((s, e)) = near.min_by_key(|(s, e)| (*s - *e - raw).abs()) {
                    (dt, mark) = (s - e, Some(s));
                }
            }
            let first = edges.first().copied().unwrap_or(c.start);
            let dt = (m.fps.round(c.start + dt) - c.start).max(-first);
            let to = match (m.zone(g.at.y), track.kind) {
                (Zone::Row(r), k) if r.kind == k => r.index,
                (Zone::Above, TrackKind::Video) => tracks.0,
                (Zone::Below, TrackKind::Audio) => tracks.1,
                _ => 0,
            };
            let d = to as i32 - track.index as i32;
            let video = track.kind == TrackKind::Video;
            // the sound of a video stays on its track, or lifting a picture would cut into the voice below
            let by = if video { (d, 0) } else { (0, d) };
            let by = (by.0.max(-(low.0 as i32)), by.1.max(-(low.1 as i32)));
            let insert = mods.command != (app.settings.editing.drop == DropMode::Insert);
            let mode = if insert { Place::Insert } else { Place::Overwrite };
            let idle = dt == Time::ZERO && by == (0, 0);
            let now = (dt.0, by.0 as i64 * 4096 + by.1 as i64, insert as u8 + 2 * copy as u8);
            let label = if copy { "Copy clips" } else { "Move clips" };
            let changed = g.done != Some(now);
            let new = redo(app, g, now, idle, label, |p| {
                if copy {
                    edit::duplicate(p, &ids, dt, by, mode)
                } else {
                    edit::move_clips(p, &ids, dt, by, mode);
                    ids.clone()
                }
            });
            if changed {
                app.sel.set_clips(new.unwrap_or(ids));
            }
            let mut note = vec![text(dt, true)];
            let mut warn = false;
            if d != 0 {
                let there = TrackRef { index: to, ..track };
                let count = if video { tracks.0 } else { tracks.1 };
                let locked = app.ed.project().seq().track(there).is_some_and(|t| t.lock);
                warn = locked;
                note.push(match to >= count {
                    _ if locked => format!("{} is locked", there.code()),
                    true => format!("New track {}", there.code()),
                    false => format!("To {}", there.code()),
                });
            }
            let icon = match (copy, insert) {
                (true, _) => Some(Icon::Duplicate),
                (_, true) => Some(Icon::Insert),
                _ => None,
            };
            g.note = Some(Note { lines: note, icon, warn, at: g.at });
            if idle {
                mark = None;
            }
        }
        What::Trim { edge, roll } => {
            let Some((_, c)) = &held else { return };
            shape(if roll { CursorIcon::ResizeColumn } else { CursorIcon::ResizeHorizontal });
            let from = if edge == Edge::Start { c.start } else { c.end() };
            let (to, snapped) = aim(app, m, from + raw, &g.points.1, mods.shift);
            mark = snapped;
            let kind = match (roll, mods.command) {
                (true, _) => Trim::Roll,
                (_, true) => Trim::Ripple,
                _ => Trim::Normal,
            };
            let label = match kind {
                Trim::Roll => "Move cut",
                Trim::Ripple => "Ripple trim",
                Trim::Normal => "Trim clip",
            };
            let now = (to.0, 0, alone as u8);
            let icon = match kind {
                Trim::Roll => Some(Icon::Roll),
                Trim::Ripple => Some(Icon::Ripple),
                Trim::Normal => None,
            };
            let id = c.id;
            if let Some(got) = redo(app, g, now, to == from, label, |p| edit::trim(p, id, edge, to, kind, alone)) {
                let p = app.ed.project();
                let got = got.unwrap_or(from);
                let dur = p.seq().clip(id).map_or(c.dur, |c| c.dur);
                let mut note = vec![text(got - from, true)];
                if !roll {
                    note.push(format!("Length {}", text(dur, false)));
                }
                let warn = (got - to).abs() > m.fps.frame_dur().scale(0.5);
                if warn {
                    note.truncate(1);
                    note.push(limit(p, id, edge).into());
                }
                g.note = Some(Note { lines: note, icon, warn, at: g.at });
            } else if to == from {
                g.note = Some(Note { lines: vec![text(Time::ZERO, true)], icon, ..Default::default() });
            }
            if g.note.as_ref().is_some_and(|n| n.warn) {
                mark = None;
            }
        }
        What::Slip | What::Slide => {
            let Some((_, c)) = &held else { return };
            let slip = matches!(what, What::Slip);
            shape(CursorIcon::ResizeHorizontal);
            let (dt, label) = if slip {
                g.was.clear();
                (m.fps.round(-raw), "Slip clip")
            } else {
                let (to, snapped) = aim(app, m, c.start + raw, &g.points.1, mods.shift);
                mark = snapped;
                (to - c.start, "Slide clip")
            };
            let id = c.id;
            let done = redo(app, g, (dt.0, 0, alone as u8), dt == Time::ZERO, label, |p| {
                if slip { edit::slip(p, id, dt, alone) } else { edit::slide(p, id, dt, alone) }
            });
            if done.is_some() || g.idle {
                let p = app.ed.project();
                let Some(now) = p.seq().clip(id) else { return };
                let source = now.source_time(now.start);
                let got = if slip {
                    let by = c.timeline_len(c.source_time(c.start), source);
                    if c.reversed { -by } else { by }
                } else {
                    now.start - c.start
                };
                let warn = (got - dt).abs() > m.fps.frame_dur().scale(0.5);
                let mut note = vec![text(got, true)];
                if warn {
                    note.push(if slip { "The file has no more".into() } else { "No room".into() });
                } else if slip {
                    note.push(format!("From {}", view::time_text(style, m.fps, source)));
                }
                let icon = Some(if slip { Icon::Slip } else { Icon::Slide });
                g.note = Some(Note { lines: note, icon, warn, at: g.at });
            }
        }
        What::Fade { start } => {
            let Some((_, c)) = &held else { return };
            let from = if start { c.start + c.fade_in } else { c.end() - c.fade_out };
            let (to, snapped) = aim(app, m, from + raw, &g.points.1, mods.shift);
            let (d, other) = if start { (to - c.start, c.fade_out) } else { (c.end() - to, c.fade_in) };
            let d = d.clamp(Time::ZERO, (c.dur - other).max(Time::ZERO));
            mark = snapped.filter(|_| d > Time::ZERO);
            shape(CursorIcon::ResizeHorizontal);
            let id = c.id;
            redo(app, g, (d.0, 0, 0), to == from, "Change fade", |p| {
                if let Some(c) = p.seq_mut().clip_mut(id) {
                    *(if start { &mut c.fade_in } else { &mut c.fade_out }) = d;
                }
            });
            g.was.clear();
            g.note = lines(vec![text(d, false), if start { "Fade in".into() } else { "Fade out".into() }]);
        }
        What::Length { edge } => {
            let Some((_, c)) = &held else { return };
            let Some(t) = (if edge.start { c.trans_in } else { c.trans_out }) else { return };
            let from = if edge.start { c.start + t.dur } else { c.end() - t.dur };
            let (to, snapped) = aim(app, m, from + raw, &g.points.1, mods.shift);
            let d = (if edge.start { to - c.start } else { c.end() - to }).max(m.fps.frame_dur());
            mark = snapped;
            shape(CursorIcon::ResizeHorizontal);
            redo(app, g, (d.0, 0, 0), to == from, "Change transition", |p| {
                commands::change_transition(p, edge, |t| t.dur = d);
            });
            g.was.clear();
            let now = commands::transition_of(app.ed.project(), edge).map_or(d, |t| t.dur);
            g.note = lines(vec![text(now, false), t.kind.name().into()]);
        }
        What::Volume { ids, was } => {
            let Some(body) = body(app) else { return };
            shape(CursorIcon::ResizeVertical);
            let up = (g.from.y - g.at.y) * if mods.shift { 0.2 } else { 1.0 };
            let seen = was.max(look::audible(-1000.0)).max(-47.0);
            let db = look::audible((seen + look::volume_step(body, up)).clamp(-60.0, 30.0));
            let db = (db * 10.0).round() / 10.0;
            let by = if up == 0.0 { 0.0 } else { db - was };
            redo(app, g, ((by * 100.0) as i64, 0, 0), by == 0.0, "Change volume", |p| {
                for id in ids {
                    if let Some(c) = p.seq_mut().clip_mut(id) {
                        louder(c, by);
                    }
                }
            });
            g.was.clear();
            g.note = lines(vec![decibels(was + by)]);
        }
        What::Key { key, between } => {
            let (Some(body), Some((_, c))) = (body(app), &held) else { return };
            shape(CursorIcon::Grabbing);
            let up = (g.from.y - g.at.y) * if mods.shift { 0.2 } else { 1.0 };
            let v = (look::audible(key.v.max(-47.0) + look::volume_step(body, up)) * 10.0).round() / 10.0;
            let was = c.timeline_time(key.t);
            let (at, snapped) = aim(app, m, was + raw, &g.points.1, mods.shift);
            mark = snapped;
            let t = c.source_time(at.clamp(c.start, c.end())).clamp(between.0, between.1);
            let id = c.id;
            redo(app, g, (t.0, (v * 100.0) as i64, 0), raw == Time::ZERO && up == 0.0, "Move keyframe", |p| {
                let Some(c) = p.seq_mut().clip_mut(id) else { return };
                let gain = c.props.param_mut(Prop::Gain);
                if let Some(i) = gain.key_at(key.t) {
                    (gain.keys[i].t, gain.keys[i].v) = (t, v);
                }
            });
            g.was.clear();
            g.note = lines(vec![decibels(v), view::time_text(style, m.fps, at)]);
        }
        What::Speed { ids, points, was } => {
            let Some((r, c)) = &held else { return };
            let Some(row) = m.row(*r) else { return };
            let clip = m.clip(row, c);
            let body = look::parts(clip, app.settings.timeline.clip_names).body;
            let body = if body.height() < 12.0 { clip } else { body };
            let one = points.len() == 1;
            shape(if one { CursorIcon::Grabbing } else { CursorIcon::ResizeVertical });
            let d = g.at - g.from;
            // straight up or to the side is easy to hit
            let up = if d.y.abs() < 3.0 { 0.0 } else { -d.y * if mods.shift { 0.2 } else { 1.0 } };
            let side = one && d.x.abs() >= 4.0;
            let new = if up == 0.0 { was } else { speed_at(level(was) + up / (body.height() - 8.0).max(8.0)) };
            let place = c.ramp.get(points[0]).map_or(c.start, |k| c.timeline_time(k.at));
            let (at, snapped) = if side { aim(app, m, place + raw, &g.points.1, mods.shift) } else { (place, None) };
            mark = snapped;
            let at = at.clamp(c.start, c.end());
            let mut ramp = c.ramp.clone();
            for &i in &points {
                let to = if side { c.source_time(at) } else { ramp[i].at };
                ramp = moved(&ramp, i, to, ramp[i].speed * new / was);
            }
            let step = (at.0, (new * 1000.0) as i64, 1);
            redo(app, g, step, up == 0.0 && !side, "Change speed curve", |p| {
                edit::set_ramp(p, &ids, true, |_| ramp.clone());
            });
            g.was.clear();
            let now = app.ed.project().seq().clip(c.id).map_or(c.dur, |c| c.dur);
            g.note = lines(vec![percent(new), format!("Length {}", text(now, false))]);
        }
        What::Band { keep } => band(app, m, g, keep, mods.alt),
        What::Zoom => shape(CursorIcon::ZoomIn),
        What::Pan => {
            shape(CursorIcon::Grabbing);
            let d: Vec2 = g.at - g.from;
            let mut v = View { left: (g.view.left - d.x as f64 / g.view.zoom).max(0.0), ..g.view };
            if g.from.y < m.video.bottom() {
                v.up = g.view.up + d.y;
            } else {
                v.down = g.view.down - d.y;
            }
            let p = app.ed.project().clone();
            app.ui.timeline.set_view(&p, v);
        }
        What::Playhead => {
            let (t, snapped) = aim(app, m, m.time(g.at.x), &g.points.1, mods.shift);
            mark = snapped;
            if t != app.playhead {
                app.seek(t);
            }
        }
        What::Mark { start, from } => {
            shape(CursorIcon::ResizeHorizontal);
            let (t, snapped) = aim(app, m, from + raw, &g.points.1, mods.shift);
            mark = snapped;
            let frame = m.fps.frame_dur();
            let label = if start { "Move in mark" } else { "Move out mark" };
            redo(app, g, (t.0, 0, 0), t == from, label, |p| {
                let s = p.seq_mut();
                if start {
                    s.mark_in = Some(s.mark_out.map_or(t, |o| t.min(o - frame)));
                } else {
                    s.mark_out = Some(t.max(s.mark_in.unwrap_or(Time::ZERO) + frame));
                }
            });
            let s = app.ed.project().seq();
            let (now, (a, b)) = (if start { s.mark_in } else { s.mark_out }, s.range());
            let now = view::time_text(style, m.fps, now.unwrap_or(t));
            g.note = lines(vec![now, format!("Length {}", text(b - a, false))]);
        }
        What::Marker { id, from } => {
            shape(CursorIcon::Grabbing);
            let (t, snapped) = aim(app, m, from + raw, &g.points.1, mods.shift);
            mark = snapped;
            redo(app, g, (t.0, 0, 0), t == from, "Move marker", |p| edit::change_marker(p, id, |k| k.t = t));
            g.note = lines(vec![view::time_text(style, m.fps, t)]);
        }
    }
    app.ui.timeline.snapped = mark;
}

/// Selects what the frame touches.
fn band(app: &mut App, m: &Map, g: &Grab, keep: Picked<ClipId>, alone: bool) {
    let p = app.ed.project().clone();
    let seq = p.seq();
    let now = m.time(g.at.x);
    let (from, to) = (g.time.min(now), g.time.max(now));
    let y = Rangef::new(g.from.y.min(g.at.y), g.from.y.max(g.at.y));
    let mut ids: Vec<ClipId> = vec![];
    for row in &m.rows {
        let half = m.half(row.track.kind).y_range();
        let seen = row.y().intersection(half);
        let Some(t) = seq.track(row.track).filter(|t| !t.lock && seen.span() > 0.0) else { continue };
        if seen.intersection(y).span() < 0.0 {
            continue;
        }
        let first = t.clips.partition_point(|c| c.end() <= from);
        ids.extend(t.clips[first..].iter().take_while(|c| c.start < to).map(|c| c.id));
    }
    if app.settings.timeline.linked && !alone {
        ids = edit::linked(seq, &ids);
    }
    app.sel.set_clips(keep.iter().filter(|k| !ids.contains(k)).chain(ids.iter().copied()).collect::<Vec<_>>());
}

/// The wheel and touchpad gestures: scrolling and zooming; with Alt the height of the track under the mouse.
pub(super) fn scroll(app: &mut App, ui: &Ui, m: &Map) {
    let all = m.area.corner.union(m.area.bar);
    if !ui.rect_contains_pointer(all) {
        return;
    }
    let (mut by, mut k, mods, pos) =
        ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta() as f64, i.modifiers, i.pointer.latest_pos()));
    let Some(pos) = pos else { return };
    if by == Vec2::ZERO && k == 1.0 {
        return;
    }
    let s = &app.settings.timeline;
    let turn = if s.wheel_reverse { -1.0 } else { 1.0 };
    by *= turn * s.wheel_speed.clamp(0.1, 5.0);
    if mods.command && s.wheel_reverse {
        k = 1.0 / k;
    }
    if s.wheel == Wheel::Zoom && pos.x >= m.lanes.left() {
        // the other way round: the plain wheel zooms, with Ctrl it scrolls
        if mods.command {
            by = vec2(k.ln() as f32 * 200.0, 0.0);
            k = 1.0;
        } else if !mods.shift && !mods.alt {
            k = (by.y as f64 / 200.0).exp();
            by.y = 0.0;
        }
    }
    let p = app.ed.project().clone();
    let mut v = m.view;
    if k != 1.0 {
        let head = m.shows(app.playhead) && s.zoom_at == ZoomAt::Playhead;
        let x = if head { m.x(app.playhead) } else { pos.x };
        let at = (x - m.lanes.left()).clamp(0.0, m.lanes.width());
        v = v.zoomed(k, at, view::zoom_limits(m.end, m.fps, m.lanes.width()));
    }
    if mods.alt && by.y != 0.0 {
        if let Zone::Row(r) = m.zone(pos.y)
            && let Some(row) = m.row(r)
        {
            let h = (row.height + by.y * 0.3).clamp(view::MIN_TRACK, view::MAX_TRACK);
            commands::set_height(app, r, h);
        }
        return;
    }
    let kind = if pos.y < m.video.bottom() { TrackKind::Video } else { TrackKind::Audio };
    let content: f32 = m.rows.iter().filter(|r| r.track.kind == kind).map(|r| r.height).sum();
    let tall = content + SPARE > m.half(kind).height() + 1.0;
    let over = pos.y > m.ruler.bottom() && pos.y < m.lanes.bottom();
    let mut sideways = by.x;
    if (tall || pos.x < m.lanes.left()) && over {
        if kind == TrackKind::Video { v.up += by.y } else { v.down -= by.y }
    } else {
        sideways += by.y * 1.6;
    }
    v.left = (v.left - sideways as f64 / v.zoom).max(0.0);
    app.ui.timeline.set_view(&p, v);
}

/// The place of a clip on the screen, if it can be seen; for others who want to point at it.
#[cfg(test)]
pub(super) fn rect_of(m: &Map, p: &Project, id: ClipId) -> Option<egui::Rect> {
    let (r, i) = p.seq().find(id)?;
    Some(m.clip(m.row(r)?, &p.seq().track(r)?.clips[i]))
}
