//! Tracks and markers.
use super::*;

/// A new empty track on top of its kind.
pub fn add_track(p: &mut Project, kind: TrackKind) -> TrackRef {
    let index = p.seq().tracks(kind).len();
    insert_track(p, TrackRef { kind, index })
}

/// A new empty track at this place; the ones from there on move up.
pub fn insert_track(p: &mut Project, at: TrackRef) -> TrackRef {
    let id = TrackId(p.new_id());
    let tracks = p.seq_mut().tracks_mut(at.kind);
    let index = at.index.min(tracks.len());
    tracks.insert(index, Track { id, ..Track::default() });
    TrackRef { index, ..at }
}

/// Removes a track with its clips. Not the last of its kind, and not a locked one.
pub fn remove_track(p: &mut Project, r: TrackRef) -> bool {
    let tracks = p.seq_mut().tracks_mut(r.kind);
    if tracks.len() < 2 || tracks.get(r.index).is_none_or(|t| t.lock) {
        return false;
    }
    tracks.remove(r.index);
    true
}

/// Moves a track to another number of its kind.
pub fn move_track(p: &mut Project, r: TrackRef, to: usize) {
    let tracks = p.seq_mut().tracks_mut(r.kind);
    if r.index < tracks.len() {
        let t = tracks.remove(r.index);
        tracks.insert(to.min(tracks.len()), t);
    }
}

/// Names a track; None or blank goes back to V1, A1 ...
pub fn rename_track(p: &mut Project, r: TrackRef, name: Option<&str>) {
    if let Some(t) = p.seq_mut().track_mut(r) {
        t.name = name.map(str::trim).filter(|n| !n.is_empty()).map(String::from);
    }
}

/// Sets a marker at `t`, or returns the one that is there.
pub fn add_marker(p: &mut Project, t: Time, name: &str) -> MarkerId {
    let t = p.seq().fps.round(t.max(Time::ZERO));
    if let Some(m) = p.seq().markers.iter().find(|m| m.t == t) {
        return m.id;
    }
    let id = MarkerId(p.new_id());
    let marker =
        Marker { id, t, dur: Time::ZERO, name: name.into(), note: String::new(), label: Label::None };
    let markers = &mut p.seq_mut().markers;
    markers.insert(markers.partition_point(|m| m.t < t), marker);
    id
}

/// Changes a marker's time, length, name, note or colour.
pub fn change_marker(p: &mut Project, id: MarkerId, f: impl FnOnce(&mut Marker)) {
    let fps = p.seq().fps;
    let markers = &mut p.seq_mut().markers;
    if let Some(m) = markers.iter_mut().find(|m| m.id == id) {
        f(m);
        m.t = fps.round(m.t.max(Time::ZERO));
        m.dur = fps.round(m.dur.max(Time::ZERO));
        markers.sort_by_key(|m| m.t);
    }
}

pub fn remove_marker(p: &mut Project, id: MarkerId) {
    p.seq_mut().markers.retain(|m| m.id != id);
}

pub fn remove_all_markers(p: &mut Project) {
    p.seq_mut().markers.clear();
}

/// The first marker after `t`.
pub fn next_marker(seq: &Sequence, t: Time) -> Option<&Marker> {
    seq.markers.iter().find(|m| m.t > t)
}

/// The last marker before `t`.
pub fn prev_marker(seq: &Sequence, t: Time) -> Option<&Marker> {
    seq.markers.iter().rev().find(|m| m.t < t)
}

/// The markers as chapters for a YouTube description, counted from the start of the exported part.
/// Empty without markers. (YouTube wants the first at 0:00, so one is added if needed.)
pub fn chapters(seq: &Sequence) -> String {
    let (from, to) = seq.range();
    let mut marks: Vec<(Time, &str)> =
        seq.markers.iter().filter(|m| m.t >= from && m.t < to).map(|m| (m.t - from, m.name.trim())).collect();
    if marks.first().is_some_and(|m| m.0.secs() >= 0.5) {
        marks.insert(0, (Time::ZERO, "Start"));
    }
    let lines = marks.iter().enumerate().map(|(n, (t, name))| {
        let s = t.0 / TICKS;
        let stamp = match s / 3600 {
            0 => format!("{}:{:02}", s / 60, s % 60),
            h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
        };
        match *name {
            "" => format!("{stamp} Part {}", n + 1),
            name => format!("{stamp} {name}"),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}
