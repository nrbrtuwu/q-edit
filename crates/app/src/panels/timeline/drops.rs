//! What comes over from other panels or from the Explorer: where it would land, and putting it there.
use super::clip as look;
use super::mouse;
use super::view::{self, Map, Zone};
use super::{Shown, take_new};
use crate::App;
use crate::drag::{self, Drag, FilePart, Part};
use crate::panels::captions;
use crate::selection::Edge as Cut;
use crate::settings::{DropMode, FitMode};
use egui::{Rect, Ui};
use qedit_core::edit::{self, Attributes, MediaPart, Place};
use qedit_core::{
    Clip, ClipId, Label, Media, MediaId, MediaInfo, MediaKind, Project, Prop, Source, Time, TrackKind, TrackRef,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where something would go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    at: Time,
    track: Option<TrackRef>,
    insert: bool,
    /// The clip under the mouse, and the cut nearest to it.
    clip: Option<ClipId>,
    cut: Option<Cut>,
}

/// What the settings say about new clips.
#[derive(Clone, Copy)]
struct Rules {
    still: Time,
    transition: Time,
    fit: FitMode,
}

impl Rules {
    fn of(app: &App) -> Rules {
        let s = &app.settings.editing;
        let secs = |s: f64| Time::from_secs(s);
        Rules { still: secs(s.still), transition: secs(s.transition), fit: s.fit }
    }
}

/// What a drop would do, done to a copy of the project.
pub(super) struct Preview {
    pub project: Shown,
    pub new: Vec<ClipId>,
    of: (u64, Target),
}

impl Preview {
    /// The clip or cut that something would be put on.
    pub fn place(&self, m: &Map, p: &Project) -> Option<Rect> {
        if !self.new.is_empty() {
            return None;
        }
        let to = &self.of.1;
        let id = to.cut.map(|c| c.clip).or(to.clip)?;
        let (r, i) = p.seq().find(id)?;
        let (row, c) = (m.row(r)?, &p.seq().track(r)?.clips[i]);
        match to.cut {
            Some(cut) => look::transition_rect(m, row, c, cut.start, true),
            None => Some(m.clip(row, c)),
        }
    }
}

/// Files that were dropped and are being imported: they go on the timeline as soon as the project has them.
pub(super) struct Waiting {
    files: Vec<PathBuf>,
    to: Target,
    since: Instant,
    /// How many are there, and since when.
    there: (usize, Instant),
}

/// Files from the Explorer while they are dragged over.
#[derive(Default)]
pub(super) struct Files {
    /// What was dragged last, and the files that means: folders stand for what is in them.
    list: (Vec<PathBuf>, Vec<PathBuf>),
    pub found: HashMap<PathBuf, Found>,
}

/// What is known about a file.
#[derive(Clone)]
pub(super) enum Found {
    Reading,
    /// Not a video, picture or sound.
    Nothing,
    Media(MediaKind, Box<MediaInfo>),
}

/// The files that are meant; what isn't known yet is read in the background.
fn read(app: &mut App, dragged: &[PathBuf]) -> Vec<PathBuf> {
    let st = &mut app.ui.timeline.files;
    if st.list.0 != dragged {
        st.list = (dragged.to_vec(), expand(dragged));
    }
    let all = st.list.1.clone();
    let new: Vec<PathBuf> = all.iter().filter(|f| !st.found.contains_key(*f)).cloned().collect();
    for f in &new {
        st.found.insert(f.clone(), Found::Reading);
    }
    // a few at a time, whatever their number is
    for part in new.chunks(new.len().div_ceil(4).max(1)) {
        let part = part.to_vec();
        let remote = app.remote();
        app.jobs.quietly(
            move |_| {
                for f in part {
                    let found = qedit_media::probe(&f).map_or(Found::Nothing, |(k, i)| Found::Media(k, Box::new(i)));
                    remote.run(move |app| {
                        app.ui.timeline.files.found.insert(f, found);
                    });
                }
                Ok(())
            },
            |_, _| {},
        );
    }
    all
}

/// These files as media of the project; what it doesn't have yet is added. None while one of them is being read.
fn bring(p: &mut Project, files: &[PathBuf], found: &HashMap<PathBuf, Found>) -> Option<Vec<MediaId>> {
    let mut ids = vec![];
    for f in files {
        if let Some(m) = p.media.iter().find(|m| &m.path == f) {
            ids.push(m.id);
            continue;
        }
        let (kind, info) = match found.get(f)? {
            Found::Reading => return None,
            Found::Nothing => continue,
            Found::Media(kind, info) => (*kind, (**info).clone()),
        };
        let id = MediaId(p.new_id());
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        p.media.push(Media {
            id,
            path: f.clone(),
            rel: None,
            name,
            kind,
            info,
            bin: None,
            label: Label::None,
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        });
        ids.push(id);
    }
    Some(ids)
}

/// These files with the numbers the project knows them by; what it doesn't have yet is added.
pub fn have(p: &mut Project, bin: Option<&str>, parts: &[FilePart]) -> Vec<MediaPart> {
    let mut out = vec![];
    for f in parts {
        let known = p.media.iter().find(|m| m.path == f.media.path).map(|m| m.id);
        let id = known.unwrap_or_else(|| {
            let bin = bin.map(|name| crate::panels::media::import::bin(p, None, name));
            let id = MediaId(p.new_id());
            p.media.push(Media { id, bin, ..f.media.clone() });
            id
        });
        out.push((id, f.part));
    }
    out
}

/// Whole files.
fn whole(ids: &[MediaId]) -> Vec<MediaPart> {
    ids.iter().map(|&id| (id, None)).collect()
}

/// Clips for one side of these files, one after another from 0.
fn half(p: &Project, parts: &[MediaPart], kind: TrackKind, still: Time) -> Vec<(TrackRef, Clip)> {
    let s = p.seq();
    let mut q = Project::new(s.width, s.height, s.fps, 1, 1);
    q.seq_mut().fps_open = false;
    q.media = p.media.iter().filter(|m| parts.iter().any(|x| x.0 == m.id)).cloned().collect();
    edit::add_parts(&mut q, parts, Time::ZERO, None, Place::Overwrite, still);
    let clips = q.seq().all_tracks().filter(|(r, _)| r.kind == kind).flat_map(|(r, t)| {
        t.clips.iter().map(move |c| (r, Clip { link: None, ..c.clone() }))
    });
    clips.collect()
}

fn media(
    p: &mut Project,
    parts: &[MediaPart],
    part: Part,
    (at, track, mode): (Time, Option<TrackRef>, Place),
    rules: &Rules,
) -> Vec<ClipId> {
    let new = match part {
        Part::Both => edit::add_parts(p, parts, at, track, mode, rules.still),
        Part::Picture | Part::Sound => {
            let kind = if part == Part::Picture { TrackKind::Video } else { TrackKind::Audio };
            let n = track.map_or(0, |t| t.index);
            let mut clips = half(p, parts, kind, rules.still);
            for (r, c) in &mut clips {
                r.index += n;
                c.start += at;
            }
            edit::place(p, clips, mode)
        }
    };
    if rules.fit != FitMode::Fit {
        for id in &new {
            fit(p, *id, rules.fit);
        }
    }
    new
}

/// Makes a picture fill the frame, or shows it in its own size, instead of fitting it in.
fn fit(p: &mut Project, id: ClipId, mode: FitMode) {
    let (fw, fh) = (p.seq().width as f64, p.seq().height as f64);
    let size = p.seq().clip(id).and_then(|c| p.media_of(c)).map(|m| (m.info.width as f64, m.info.height as f64));
    let Some((w, h)) = size.filter(|s| s.0 > 0.0 && s.1 > 0.0) else { return };
    let (x, y) = (fw / w, fh / h);
    let zoom = match mode {
        FitMode::Fit => return,
        FitMode::Fill => x.max(y) / x.min(y),
        FitMode::Original => 1.0 / x.min(y),
    };
    if let Some(c) = p.seq_mut().clip_mut(id)
        && (zoom - 1.0).abs() > 1e-3
    {
        c.props.set(Prop::Zoom, Time::ZERO, (zoom * 100.0).clamp(1.0, 5000.0));
    }
}

/// A clip that isn't from a file, at the place meant; where a picture is already, it goes over it.
fn element(p: &mut Project, clip: Clip, to: &Target) -> Vec<ClipId> {
    let end = to.at + clip.dur;
    let row = to.track.filter(|r| r.kind == TrackKind::Video);
    let free = |r: &TrackRef| {
        let t = p.seq().track(*r);
        t.is_none_or(|t| !t.lock && t.clips.iter().all(|c| c.end() <= to.at || c.start >= end))
    };
    match row {
        Some(r) if to.insert => edit::place(p, vec![(r, clip)], Place::Insert),
        Some(r) if free(&r) => edit::place(p, vec![(r, clip)], Place::Overwrite),
        _ => edit::put_over(p, clip, to.at).into_iter().collect(),
    }
}

/// The clips that get something dropped on `id`: all that are selected, if it is one of them.
fn targets(p: &Project, id: ClipId, picked: &HashSet<ClipId>) -> Vec<ClipId> {
    let kind = |id| p.seq().find(id).map(|x| x.0.kind);
    if !picked.contains(&id) {
        return vec![id];
    }
    picked.iter().copied().filter(|x| kind(*x) == kind(id)).collect()
}

fn put(p: &mut Project, what: &Drag, to: &Target, rules: &Rules, picked: &HashSet<ClipId>) -> Vec<ClipId> {
    let mode = if to.insert { Place::Insert } else { Place::Overwrite };
    match what {
        Drag::Media { ids, part } => media(p, &whole(ids), *part, (to.at, to.track, mode), rules),
        Drag::Parts { bin, parts, .. } => {
            let parts = have(p, bin.as_deref(), parts);
            media(p, &parts, Part::Both, (to.at, to.track, mode), rules)
        }
        // read or imported first, see show()
        Drag::Files(_) => vec![],
        Drag::New(n) => {
            let base = Clip::new(ClipId(0), n.source.clone(), to.at, n.dur);
            element(p, Clip { props: n.props.clone(), effects: n.effects.clone(), ..base }, to)
        }
        Drag::Look(l) => {
            for id in to.clip.map_or(vec![], |id| targets(p, id, picked)) {
                if let Some(c) = p.seq_mut().clip_mut(id) {
                    for (prop, param) in &l.props.0 {
                        c.props.0.insert(*prop, param.clone());
                        c.props.tidy(*prop);
                    }
                    c.effects.extend(l.effects.iter().cloned());
                }
            }
            vec![]
        }
        Drag::Transition(kind) => {
            if let (Some(cut), Some(track)) = (to.cut, to.track)
                && let Some(c) = p.seq().clip(cut.clip)
            {
                let at = if cut.start { c.start } else { c.end() };
                edit::add_transition_at(p, at, Some(track), *kind, rules.transition);
            }
            vec![]
        }
        Drag::TextStyle { text, .. } => {
            let clip = Clip::new(ClipId(0), Source::Text(text.clone()), to.at, rules.still);
            match to.clip {
                Some(id) => {
                    let which = Attributes { text_style: true, ..Default::default() };
                    let ids = targets(p, id, picked);
                    edit::paste_attributes(p, &clip, &ids, &which);
                    vec![]
                }
                None => element(p, clip, to),
            }
        }
    }
}

/// The media of these files that the project has.
fn known(p: &Project, files: &[PathBuf]) -> Vec<MediaId> {
    files.iter().filter_map(|f| p.media.iter().find(|m| &m.path == f)).map(|m| m.id).collect()
}

/// How long what is dragged will be.
fn length(p: &Project, what: &Drag, rules: &Rules) -> Time {
    let of = |ids: &[MediaId]| {
        let both = [TrackKind::Video, TrackKind::Audio];
        let clips = both.into_iter().flat_map(|k| half(p, &whole(ids), k, rules.still));
        clips.map(|c| c.1.end()).max().unwrap_or(Time::ZERO)
    };
    match what {
        Drag::Media { ids, .. } => of(ids),
        Drag::Parts { parts, .. } => {
            let one = |f: &FilePart| f.part.map_or(f.media.info.dur, |(a, b)| b - a);
            parts.iter().map(one).fold(Time::ZERO, |a, b| a + b)
        }
        Drag::New(n) => n.dur,
        Drag::TextStyle { .. } => rules.still,
        Drag::Files(_) | Drag::Look(_) | Drag::Transition(_) => Time::ZERO,
    }
}

/// Reads the place under the mouse.
fn aim(app: &mut App, ui: &Ui, m: &Map, p: &Project, what: &Drag, rules: &Rules) -> Option<Target> {
    let (pos, mods) = ui.input(|i| (i.pointer.latest_pos(), i.modifiers));
    let pos = pos?;
    let seq = p.seq();
    let track = match m.zone(pos.y) {
        Zone::Row(r) => Some(r),
        Zone::Above => Some(TrackRef::video(seq.video.len())),
        Zone::Below => Some(TrackRef::audio(seq.audio.len())),
        Zone::Bar => None,
    };
    let insert = mods.command != (app.settings.editing.drop == DropMode::Insert);
    let mut to = Target { at: Time::ZERO, track, insert, clip: None, cut: None };
    let t = m.time(pos.x);
    let open = track.and_then(|r| seq.track(r)).filter(|t| !t.lock);
    match what {
        Drag::Look(_) => to.clip = open.and_then(|x| x.at(t)).map(|c| c.id),
        Drag::Transition(_) => {
            // the nearest cut of the clip under the mouse, or one close by
            let near = |c: &&Clip| c.covers(t) || (m.x(c.start) - pos.x).abs().min((m.x(c.end()) - pos.x).abs()) < 30.0;
            let ends = |c: &Clip| [(c.start, true, c.id), (c.end(), false, c.id)];
            let all = open.map_or(&[][..], |x| x.clips.as_slice()).iter().filter(near).flat_map(ends);
            // a clip that starts at the cut owns the transition
            let best = all.min_by_key(|(at, start, _)| ((*at - t).abs(), !start));
            let cut = best.map(|(at, start, clip)| {
                let next = open.and_then(|x| x.clips.iter().find(|c| c.start == at));
                next.map_or(Cut { clip, start }, |c| Cut { clip: c.id, start: true })
            });
            to.cut = cut;
        }
        _ => {
            if let Drag::TextStyle { .. } = what {
                to.clip = open.and_then(|x| x.at(t)).filter(|c| c.text().is_some()).map(|c| c.id);
            }
            if seq.clips().next().is_some() && to.clip.is_none() {
                let points = mouse::points(app, p, &HashSet::new(), true);
                let len = length(p, what, rules);
                let (start, a) = mouse::aim(app, m, t, &points, mods.shift);
                let (end, b) = mouse::aim(app, m, t + len, &points, mods.shift);
                // its end snaps as well, if its start doesn't
                (to.at, app.ui.timeline.snapped) = match (a, b) {
                    (None, Some(_)) if end >= len => (m.fps.round(end - len), b),
                    _ => (start, a),
                };
            }
        }
    }
    Some(to)
}

/// Shows what is dragged over the tracks where it would land, and puts it there when it is let go.
pub(super) fn show(app: &mut App, ui: &Ui, m: &Map) {
    wait(app, ui);
    let dropped = drag::dropped(ui, m.lanes);
    let let_go = dropped.is_some();
    let Some(mut what) = dropped.map(Arc::new).or_else(|| drag::over(ui, m.lanes)) else {
        app.ui.timeline.preview = None;
        return;
    };
    // subtitles have their own times
    if let Drag::Files(f) = &*what
        && f.iter().any(|f| captions::is_subtitles(f))
    {
        let rest = match let_go {
            true => captions::take_subtitles(app, f.clone()),
            false => f.iter().filter(|f| !captions::is_subtitles(f)).cloned().collect(),
        };
        if rest.is_empty() {
            app.ui.timeline.preview = None;
            return drag::say(ui, "Add as captions");
        }
        what = Arc::new(Drag::Files(rest));
    }
    let mut p = app.ed.project().clone();
    let rules = Rules::of(app);
    // files are media as soon as they are read
    let mut files = vec![];
    let mut reading = false;
    if let Drag::Files(f) = &*what {
        files = read(app, f);
        let mut q = (*p).clone();
        match bring(&mut q, &files, &app.ui.timeline.files.found) {
            Some(ids) if ids.is_empty() => {
                app.ui.timeline.preview = None;
                drag::say(ui, "Not a video, picture or sound");
                return;
            }
            Some(ids) => (p, what) = (Arc::new(q), Arc::new(Drag::Media { ids, part: Part::Both })),
            None => reading = true,
        }
    }
    let Some(to) = aim(app, ui, m, &p, &what, &rules) else { return };
    drag::say(ui, say(app, m, &what, &to, reading));
    let picked: HashSet<ClipId> = app.sel.clips.iter().collect();
    if let_go {
        app.ui.timeline.preview = None;
        if reading {
            let now = Instant::now();
            app.incoming.extend(files.iter().cloned());
            app.ui.timeline.waiting = Some(Waiting { files, to, since: now, there: (0, now) });
            return;
        }
        let label = match &*what {
            Drag::Look(l) => format!("Apply {}", l.name),
            Drag::Transition(_) => "Add transition".into(),
            Drag::TextStyle { name, .. } if to.clip.is_some() => format!("Apply {name}"),
            Drag::New(n) => format!("Add {}", n.name),
            _ => "Add clips".into(),
        };
        let found = app.ui.timeline.files.found.clone();
        let new = app.ed.edit(&label, |p| {
            bring(p, &files, &found);
            put(p, &what, &to, &rules, &picked)
        });
        take_new(app, &new);
        if let Some(cut) = to.cut {
            app.sel.clear();
            app.sel.transition = Some(cut);
        }
        return;
    }
    let of = (app.ed.revision(), to);
    if app.ui.timeline.preview.as_ref().is_none_or(|x| x.of != of) {
        let mut project = (*p).clone();
        let new = put(&mut project, &what, &to, &rules, &picked);
        app.ui.timeline.preview = Some(Preview { project: Arc::new(project), new, of });
    }
}

/// The words beside the mouse.
fn say(app: &App, m: &Map, what: &Drag, to: &Target, reading: bool) -> String {
    let at = view::time_text(app.settings.look.timecode, m.fps, to.at);
    match what {
        Drag::Look(_) if to.clip.is_none() => "Drop it on a clip".into(),
        Drag::Look(_) => String::new(),
        Drag::Transition(_) if to.cut.is_none() => "Drop it on a cut".into(),
        Drag::Transition(_) => String::new(),
        Drag::TextStyle { .. } if to.clip.is_some() => String::new(),
        _ if reading => format!("Import, put at {at}"),
        _ if to.insert => format!("Insert at {at}"),
        _ => at,
    }
}

/// Files in place of the folders they are in.
fn expand(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for f in files {
        match std::fs::read_dir(f) {
            Ok(dir) => {
                let mut inside: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
                inside.sort();
                out.extend(inside);
            }
            Err(_) => out.push(f.clone()),
        }
    }
    out
}

/// Puts dropped files on the timeline once they are imported.
fn wait(app: &mut App, ui: &Ui) {
    let Some(mut x) = app.ui.timeline.waiting.take() else { return };
    let ids = known(app.ed.project(), &x.files);
    if ids.len() != x.there.0 {
        x.there = (ids.len(), Instant::now());
    }
    // what isn't media never comes: after a moment without news the rest goes ahead
    let calm = !ids.is_empty() && x.there.1.elapsed() > Duration::from_millis(1500);
    if ids.len() == x.files.len() || calm {
        let rules = Rules::of(app);
        let mode = if x.to.insert { Place::Insert } else { Place::Overwrite };
        let new = app.ed.edit("Add clips", |p| media(p, &whole(&ids), Part::Both, (x.to.at, x.to.track, mode), &rules));
        take_new(app, &new);
    } else if x.since.elapsed() < Duration::from_secs(120) {
        app.ui.timeline.waiting = Some(x);
        ui.ctx().request_repaint_after(Duration::from_millis(300));
    }
}

/// The first tracks where these files find nothing in their way, or new ones.
pub fn room(app: &App, ids: &[MediaId], at: Time) -> TrackRef {
    room_in(app.ed.project(), &whole(ids), at, &Rules::of(app))
}

fn room_in(p: &Project, parts: &[MediaPart], at: Time, rules: &Rules) -> TrackRef {
    let mut new = half(p, parts, TrackKind::Video, rules.still);
    new.extend(half(p, parts, TrackKind::Audio, rules.still));
    let seq = p.seq();
    let free = |n: usize| {
        new.iter().all(|(r, c)| {
            let clash = |o: &Clip| o.start < c.end() + at && o.end() > c.start + at;
            seq.tracks(r.kind).get(r.index + n).is_none_or(|t| !t.lock && !t.clips.iter().any(clash))
        })
    };
    let most = seq.video.len().max(seq.audio.len());
    TrackRef::video((0..most).find(|n| free(*n)).unwrap_or(most))
}

/// Puts media on the timeline as people want it (length of pictures, size in the frame) and selects it. `track` says
/// where: picture on Vn, sound on An. `at` is ignored for Append.
pub fn add_media(
    app: &mut App,
    ids: &[MediaId],
    part: Part,
    at: Time,
    track: Option<TrackRef>,
    mode: Place,
) -> Vec<ClipId> {
    let rules = Rules::of(app);
    let new = app.ed.edit("Add clips", |p| {
        media(p, &whole(ids), part, (at, track, mode), &rules)
    });
    if new.is_empty() && !ids.is_empty() {
        app.toasts.warn("Nothing was added: the track is locked.");
    }
    take_new(app, &new);
    new
}

/// Puts parts of files on the first track that is free at `at`, or behind everything with Append, and selects them.
/// Files the project doesn't have yet go into `bin`.
pub fn add_parts(app: &mut App, label: &str, bin: Option<&str>, parts: &[FilePart], at: Time, mode: Place) -> Vec<ClipId> {
    let rules = Rules::of(app);
    let new = app.ed.edit(label, |p| {
        let parts = have(p, bin, parts);
        let track = (mode != Place::Append).then(|| room_in(p, &parts, at, &rules));
        media(p, &parts, Part::Both, (at, track, mode), &rules)
    });
    if new.is_empty() && !parts.is_empty() {
        app.toasts.warn("Nothing was added: the track is locked.");
    }
    take_new(app, &new);
    new
}
