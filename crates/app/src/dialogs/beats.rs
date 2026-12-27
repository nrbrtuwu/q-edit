//! Working to music: finding its beats, hits and speed on them, and whole edits cut to a song.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::overlay::{Dialog, buttons};
use crate::theme::{Theme, theme};
use crate::widgets::{self as w, Btn, Combo};
use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use qedit_core::edit::{self, BeatCut, HITS, Hit, Lively, Place, Shot, Velocity};
use qedit_core::*;
use qedit_media::{Cancel, Peak, find_beats, lively};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const NO_BEAT: &str = "No beat was found in this sound. It works on music with drums or another clear pulse.";

fn open(app: &App) -> bool {
    app.start.is_none()
}
fn usable(p: &Project, c: &Clip) -> bool {
    p.media_of(c).is_some_and(|m| !m.offline && !m.info.audio.is_empty())
}
/// The sound that is selected, by itself or with its picture.
fn selected(app: &App) -> Option<Clip> {
    let p = app.ed.project();
    let links: Vec<LinkId> = app.sel.clips.iter().filter_map(|id| p.seq().clip(id)?.link).collect();
    let mine = |c: &&Clip| app.sel.clips.contains(c.id) || c.link.is_some_and(|l| links.contains(&l));
    p.seq().audio.iter().flat_map(|t| &t.clips).filter(mine).find(|c| usable(p, c)).cloned()
}
/// The selected sound, or what seems to be the music.
fn sound(app: &App) -> Option<Clip> {
    let p = app.ed.project();
    selected(app).or_else(|| edit::song(p, Time::ZERO, Time::MAX).cloned())
}
fn has_sound(app: &App) -> bool {
    open(app) && sound(app).is_some()
}
fn known(app: &App) -> bool {
    open(app) && sound(app).is_some_and(|c| edit::known_beats(app.ed.project(), &c).is_some())
}
/// The selected pictures that can be changed.
fn pictures(app: &App) -> Vec<ClipId> {
    let tracks = app.ed.project().seq().video.iter().filter(|t| !t.lock);
    let clips = tracks.flat_map(|t| &t.clips).filter(|c| edit::is_picture(c) && app.sel.clips.contains(c.id));
    clips.map(|c| c.id).collect()
}
fn has_pictures(app: &App) -> bool {
    open(app) && app.ed.project().seq().video.iter().flat_map(|t| &t.clips).any(edit::is_picture)
}
/// What is heard right now while playing, otherwise the playhead.
fn heard(app: &App) -> Time {
    let playing = app.engine().filter(|_| app.transport.playing());
    app.fps().round(playing.map_or(app.playhead, |e| e.position()))
}

/// Looks for the beats of a clip's sound unless they are known, and goes on with `then`; false = there are none.
fn with_beats(app: &mut App, c: &Clip, then: impl FnOnce(&mut App, bool) + Send + 'static) {
    let (p, Source::Media { id, stream }) = (app.ed.project(), &c.source) else { return };
    let (id, stream) = (*id, *stream);
    if edit::known_beats(p, c).is_some() {
        return then(app, true);
    }
    let Some(media) = p.media(id).cloned() else { return then(app, false) };
    let work = move |job: &crate::jobs::Job| {
        let cancel = Cancel::new();
        let found = find_beats(&media, stream, &cancel, |part| {
            job.progress(part as f32);
            if job.cancelled() {
                cancel.cancel();
            }
        });
        if job.cancelled() { Ok(None) } else { found.map(Some) }
    };
    app.jobs.start("Finding beats", work, move |app, found| {
        let good = match found {
            Ok(Some(b)) if !b.beats.is_empty() => {
                app.ed.edit("Find beats", |p| edit::set_beats(p, id, Some(b)));
                true
            }
            Ok(Some(_)) => {
                app.toasts.warn(NO_BEAT);
                false
            }
            Ok(None) => false,
            Err(e) => {
                app.toasts.error(format!("The beats couldn't be found. {e}"));
                false
            }
        };
        then(app, good);
    });
}

fn find(app: &mut App) {
    let Some(c) = sound(app) else { return };
    with_beats(app, &c.clone(), move |app, good| {
        if let Some(b) = edit::known_beats(app.ed.project(), &c).filter(|_| good) {
            let drops = match b.drops.len() {
                0 => String::new(),
                1 => ", one drop".into(),
                n => format!(", {n} drops"),
            };
            let text = format!("{} beats a minute{drops}. Clips snap to the beats now.", b.bpm.round());
            app.toasts.good(text);
        }
    });
}

/// Another tempo for a song whose beats were counted wrongly.
fn recount(app: &mut App, name: &str, f: fn(&mut Beats)) {
    let Some(c) = sound(app) else { return };
    let (Some(mut b), Some(id)) = (edit::known_beats(app.ed.project(), &c).cloned(), c.media()) else {
        return;
    };
    f(&mut b);
    if b.beats.len() > 1 && b.bpm < 1000.0 {
        app.toasts.info(format!("{} beats a minute", b.bpm.round()));
        app.ed.edit(name, |p| edit::set_beats(p, id, Some(b)));
    }
}

fn markers(app: &mut App, which: Rhythm) {
    let Some(c) = sound(app) else { return };
    with_beats(app, &c.clone(), move |app, good| {
        if !good {
            return;
        }
        let p = app.ed.project();
        let there: HashSet<Time> = p.seq().markers.iter().map(|m| m.t).collect();
        let mut times = edit::beat_times(p, which, Some(&c), c.start, c.end());
        times.retain(|b| !there.contains(&b.t));
        if times.is_empty() {
            return app.toasts.info("No new markers: there are no such beats, or all of them have one.");
        }
        app.ed.edit("Add beat markers", |p| {
            for b in &times {
                edit::add_marker(p, b.t, "Beat");
            }
        });
        app.toasts.good(match times.len() {
            1 => "One beat marker added".into(),
            n => format!("{n} beat markers added"),
        });
    });
}

/// The last taps: when, the state after them, and where they were. The next one goes on with them, so that a row of
/// taps is one step to undo.
pub struct Taps {
    at: Instant,
    revision: u64,
    times: Vec<Time>,
}

fn tap(app: &mut App) {
    let t = heard(app);
    let last = app.ui.timeline.taps.take();
    let mut times =
        match last.filter(|x| x.revision == app.ed.revision() && x.at.elapsed() < Duration::from_secs(4)) {
            Some(x) => {
                app.ed.undo();
                x.times
            }
            None => vec![],
        };
    times.push(t);
    times.dedup();
    let color = app.settings.editing.marker_color;
    app.ed.edit("Tap the beat", |p| {
        for &t in &times {
            let id = edit::add_marker(p, t, "");
            edit::change_marker(p, id, |m| m.label = color);
        }
    });
    app.ui.timeline.taps = Some(Taps { at: Instant::now(), revision: app.ed.revision(), times });
}

fn hit(app: &mut App, kind: Hit) {
    let (p, t) = (app.ed.project(), heard(app));
    let s = &app.settings.editing;
    let (strength, length) = (s.hit_strength / 100.0, Time::from_secs(s.hit_length));
    let mut ids: Vec<ClipId> = pictures(app);
    ids.retain(|&id| p.seq().clip(id).is_some_and(|c| c.covers(t)));
    if ids.is_empty() {
        ids.extend(edit::seen_at(p, t));
    }
    if ids.is_empty() {
        return app.toasts.warn("There is no picture at the playhead that could get a hit.");
    }
    app.ed.edit(kind.meta().name, |p| edit::add_hit(p, &ids, t, kind, strength, length));
}

// ---------------------------------------------------------------- what the dialogs share

/// The music a dialog goes by, and which of its beats.
struct Music {
    songs: Vec<(String, Clip)>,
    at: usize,
    which: Rhythm,
    /// The songs whose beats were looked for, and whether that is over.
    asked: HashMap<(MediaId, u32), Arc<AtomicBool>>,
}

impl Music {
    fn new(songs: Vec<(String, Clip)>, which: Rhythm) -> Music {
        Music { songs, at: 0, which, asked: HashMap::new() }
    }
    /// The music under these times on the timeline.
    fn under(app: &App, from: Time, to: Time, which: Rhythm) -> Music {
        let p = app.ed.project();
        let song = edit::song(p, from, to).map(|c| (p.clip_name(c), c.clone()));
        let which = if song.is_none() { Rhythm::Marker } else { which };
        Music::new(song.into_iter().collect(), which)
    }
    fn song(&self) -> Option<&Clip> {
        self.songs.get(self.at).map(|s| &s.1)
    }
    /// The beats of the chosen song as soon as they are known; looks for them if nobody has.
    fn beats<'a>(&mut self, app: &'a mut App) -> Option<&'a Beats> {
        let c = self.song()?.clone();
        let Source::Media { id, stream } = c.source else { return None };
        if edit::known_beats(app.ed.project(), &c).is_none() && !self.asked.contains_key(&(id, stream)) {
            let over = Arc::new(AtomicBool::new(false));
            self.asked.insert((id, stream), over.clone());
            with_beats(app, &c, move |_, _| over.store(true, Relaxed));
        }
        edit::known_beats(app.ed.project(), &c)
    }
    /// Says what is the matter while there are no beats. False: there is nothing to say.
    fn trouble(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        if self.which == Rhythm::Marker || self.beats(app).is_some() {
            return false;
        }
        let over = self.song().and_then(|c| match c.source {
            Source::Media { id, stream } => self.asked.get(&(id, stream)),
            _ => None,
        });
        match over {
            Some(over) if !over.load(Relaxed) => {
                ui.horizontal(|ui| {
                    w::spinner(ui, 14.0);
                    w::note(ui, "Listening to the song…");
                });
            }
            Some(_) => _ = w::note(ui, NO_BEAT),
            None => {
                _ = w::note(
                    ui,
                    "There is no music here. Markers can be used instead: add them, or tap the beat.",
                )
            }
        }
        true
    }
    /// The row that asks which beats are meant.
    fn rhythm(&mut self, app: &App, ui: &mut Ui, label: &str) {
        let p = app.ed.project();
        let known = self.song().and_then(|c| edit::known_beats(p, c));
        let there = |r: &(Rhythm, &str)| match r.0 {
            Rhythm::Marker => !p.seq().markers.is_empty() || known.is_none() && self.song().is_none(),
            Rhythm::Drop => known.is_some_and(|b| !b.drops.is_empty()),
            Rhythm::Bass => known.is_some_and(|b| !b.kicks.is_empty()),
            _ => self.song().is_some(),
        };
        let items: Vec<(Rhythm, &str)> = Rhythm::ALL.into_iter().filter(there).collect();
        let help = "Mixed: few cuts in calm parts, many after a drop. Strong: the first beat of a bar and other loud ones.";
        w::Row::new(label).help(help).show(ui, |ui| w::combo(ui, &mut self.which, &items));
    }
}

/// How something about a clip on the timeline would look: the song's waveform with its beats, and what is drawn over it.
struct Strip<'a> {
    song: Option<&'a Clip>,
    from: Time,
    to: Time,
    beats: &'a [Beat],
}

impl Strip<'_> {
    fn show(
        &self,
        app: &App,
        ui: &mut Ui,
        height: f32,
        over: impl FnOnce(&egui::Painter, &Theme, Rect, &dyn Fn(Time) -> f32),
    ) {
        let t = theme(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4.0, t.input);
        let len = (self.to - self.from).secs().max(1e-3);
        let x = |at: Time| rect.left() + ((at - self.from).secs() / len) as f32 * rect.width();
        let wave = w::cut_top(rect.shrink2(vec2(0.0, 3.0)), 46.0).0;
        if let Some(c) = self.song
            && let (Some(m), Source::Media { stream, .. }) = (app.ed.project().media_of(c), &c.source)
            && let Some(sound) = app.art.peaks(m, *stream)
        {
            let columns = rect.width() as usize;
            let mut peaks = [Peak::default()];
            for i in 0..columns {
                let at = |i: usize| self.from + Time::from_secs(len * i as f64 / columns as f64);
                if !c.covers(at(i)) {
                    continue;
                }
                let (a, b) = (c.source_time(at(i)).secs(), c.source_time(at(i + 1)).secs());
                sound.columns(0, a, b - a, &mut peaks);
                let h = (peaks[0].max.max(-peaks[0].min).min(1.0).powf(0.8) * wave.height() / 2.0).max(0.5);
                let (px, y) = (rect.left() + i as f32 + 0.5, wave.center().y);
                p.vline(px, y - h..=y + h, Stroke::new(1.0, t.faint.gamma_multiply(0.75)));
            }
        }
        let few = x(self.from + Time::from_secs(len / self.beats.len().max(1) as f64)) - rect.left() > 4.0;
        for b in self.beats.iter().filter(|_| few) {
            let h = 3.0 + 7.0 * b.strength;
            p.vline(x(b.t), rect.top()..=rect.top() + h, Stroke::new(1.0, t.dim.gamma_multiply(0.7)));
        }
        over(&p, &t, rect, &x);
    }
}

fn percent(ui: &mut Ui, name: &str, v: &mut f64, min: f64, max: f64) {
    let meta = Meta { unit: Unit::Percent, decimals: 0, ..w::number(*v, min, max) };
    w::row(ui, name, |ui| w::slider(ui, v, &meta));
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// Buttons for the kinds of hits, any number of which can be on.
fn kinds(ui: &mut Ui, on: &mut Vec<Hit>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        for h in HITS {
            let is = on.contains(&h.hit);
            if Btn::new(h.name).small().on(is).help(h.hint).show(ui).clicked() {
                if is { on.retain(|x| *x != h.hit) } else { on.push(h.hit) }
            }
        }
    });
}

/// The stretch of the timeline that is meant: what is selected, or all of it.
fn stretch(app: &App, ids: &[ClipId]) -> (Time, Time) {
    let seq = app.ed.project().seq();
    let clips: Vec<&Clip> = ids.iter().filter_map(|&id| seq.clip(id)).collect();
    let from = clips.iter().map(|c| c.start).min().unwrap_or_default();
    (from, clips.iter().map(|c| c.end()).max().unwrap_or(seq.end()))
}

// ---------------------------------------------------------------- hits on the beat

struct HitsDialog {
    ids: Vec<ClipId>,
    range: (Time, Time),
    music: Music,
    kinds: Vec<Hit>,
    follow: bool,
}

impl HitsDialog {
    fn open(app: &mut App) {
        let ids = pictures(app);
        let range = stretch(app, &ids);
        let music = Music::under(app, range.0, range.1, Rhythm::Strong);
        app.open(HitsDialog { ids, range, music, kinds: vec![Hit::Zoom], follow: true });
    }
}

impl Dialog for HitsDialog {
    fn title(&self) -> Cow<'static, str> {
        "Hits on the beat".into()
    }
    fn width(&self) -> f32 {
        520.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let (from, to) = self.range;
        let waits = self.music.trouble(app, ui);
        let p = app.ed.project();
        let song = self.music.song();
        let all = edit::beat_times(p, Rhythm::Every, song, from, to);
        let seen = |b: &Beat| match self.ids.is_empty() {
            true => edit::seen_at(p, b.t).is_some(),
            false => self.ids.iter().any(|&id| p.seq().clip(id).is_some_and(|c| c.covers(b.t))),
        };
        let mut beats = edit::beat_times(p, self.music.which, song, from, to);
        beats.retain(seen);
        let length = Time::from_secs(app.settings.editing.hit_length);
        if !waits {
            Strip { song, from, to, beats: &all }.show(app, ui, 64.0, |p, t, rect, x| {
                for b in &beats {
                    let part = if self.follow { 0.4 + 0.6 * b.strength } else { 1.0 };
                    let (a, e) = (x(b.t), x(b.t + length).max(x(b.t) + 2.0));
                    let top = rect.bottom() - part * (rect.height() - 12.0);
                    let shape = vec![pos2(a, rect.bottom()), pos2(a, top), pos2(e, rect.bottom())];
                    p.add(egui::Shape::convex_polygon(shape, t.accent.gamma_multiply(0.75), Stroke::NONE));
                }
            });
        }
        ui.add_space(8.0);
        kinds(ui, &mut self.kinds);
        ui.add_space(6.0);
        self.music.rhythm(app, ui, "On");
        let s = &mut app.settings.editing;
        percent(ui, "Strength", &mut s.hit_strength, 10.0, 200.0);
        let secs =
            Meta { unit: Unit::Seconds, decimals: 2, step: 0.05, soft_max: 1.5, ..w::number(0.4, 0.05, 3.0) };
        w::row(ui, "Length", |ui| w::slider(ui, &mut s.hit_length, &secs));
        w::check(ui, &mut self.follow, "Strong beats hit harder");
        ui.add_space(4.0);
        let what = if self.ids.is_empty() { "whatever is seen" } else { "the selected clips" };
        w::note(ui, &format!("{} on {what}", count(beats.len(), "beat", "beats")));
        match buttons(ui, "Add hits", !beats.is_empty() && !self.kinds.is_empty(), &["Cancel"]) {
            Some(0) => {
                let how = (app.settings.editing.hit_strength / 100.0, length, self.follow);
                let ids = (!self.ids.is_empty()).then_some(self.ids.as_slice());
                app.ed.edit("Hits on the beat", |p| edit::add_hits(p, ids, &beats, &self.kinds, how));
                false
            }
            r => r.is_none(),
        }
    }
}

// ---------------------------------------------------------------- speed on the beat

struct SpeedOnBeat {
    ids: Vec<ClipId>,
    range: (Time, Time),
    music: Music,
    /// In %.
    on_beat: f64,
    between: f64,
    sound: bool,
}

impl SpeedOnBeat {
    fn open(app: &mut App) {
        let p = app.ed.project();
        let mut ids = pictures(app);
        ids.retain(|&id| {
            p.seq().clip(id).is_some_and(|c| p.media_of(c).is_none_or(|m| m.kind == MediaKind::Video))
        });
        if ids.is_empty() {
            return app.toasts.warn("Select the videos that should change their speed first.");
        }
        let range = stretch(app, &ids);
        let music = Music::under(app, range.0, range.1, Rhythm::Every);
        app.open(SpeedOnBeat { ids, range, music, on_beat: 40.0, between: 200.0, sound: false });
    }
}

impl Dialog for SpeedOnBeat {
    fn title(&self) -> Cow<'static, str> {
        "Speed on the beat".into()
    }
    fn width(&self) -> f32 {
        520.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let (from, to) = self.range;
        let waits = self.music.trouble(app, ui);
        let p = app.ed.project();
        let song = self.music.song();
        let all = edit::beat_times(p, Rhythm::Every, song, from, to);
        let beats = edit::beat_times(p, self.music.which, song, from, to + Time(1));
        if !waits {
            Strip { song, from, to, beats: &all }.show(app, ui, 64.0, |p, t, rect, x| {
                // the speed over time, slow at the bottom
                let most = self.on_beat.max(self.between).max(100.0);
                let y = |v: f64| rect.bottom() - 6.0 - (v / most) as f32 * (rect.height() - 14.0);
                p.hline(rect.x_range(), y(100.0), Stroke::new(1.0, t.line));
                let mut line = vec![pos2(rect.left(), y(self.between))];
                for (i, b) in beats.iter().enumerate() {
                    line.push(pos2(x(b.t), y(self.on_beat)));
                    let next = beats.get(i + 1).map_or(rect.right(), |n| (x(b.t) + x(n.t)) / 2.0);
                    line.push(pos2(next, y(self.between)));
                }
                p.add(egui::Shape::line(line, Stroke::new(1.5, t.accent)));
            });
        }
        ui.add_space(8.0);
        self.music.rhythm(app, ui, "Beats");
        percent(ui, "On the beat", &mut self.on_beat, 10.0, 400.0);
        percent(ui, "Between", &mut self.between, 10.0, 400.0);
        w::row(ui, "", |ui| {
            let mut slow = self.on_beat <= self.between;
            if w::segmented(ui, &mut slow, &[(true, "Slow on the beat"), (false, "Fast on the beat")])
                .changed()
            {
                std::mem::swap(&mut self.on_beat, &mut self.between);
            }
        });
        w::check(ui, &mut self.sound, "The sound of the clips changes its speed as well");
        ui.add_space(4.0);
        w::note(ui, "Clips keep their place and length. Drag the speed points on them to change more.");
        match buttons(ui, "Apply", !beats.is_empty(), &["Cancel"]) {
            Some(0) => {
                let v = Velocity {
                    on_beat: self.on_beat / 100.0,
                    between: self.between / 100.0,
                    sound: self.sound,
                };
                let (smooth, mut n) = (app.settings.editing.smooth_slow, 0);
                app.ed.edit("Speed on the beat", |p| {
                    edit::smooth_when_slowed(p, &self.ids, smooth, |p| {
                        n = edit::speed_on_beats(p, &self.ids, &beats, &v)
                    });
                });
                if n == 0 {
                    app.toasts.warn("There are no beats in the selected clips.");
                }
                false
            }
            r => r.is_none(),
        }
    }
}

// ---------------------------------------------------------------- cut to the beat

#[derive(Clone, Copy, PartialEq, Eq)]
enum Made {
    Clips,
    Files,
    All,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Begin {
    Start,
    Drop,
    Playhead,
}
/// How long the edit gets, in seconds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Length {
    Secs(u32),
    Song,
    /// As many shots as there are clips.
    Once,
}

/// Everything about an edit, before anything is changed.
struct Plan {
    song: Clip,
    /// The song isn't on the timeline yet.
    add: bool,
    shots: Vec<Shot>,
    /// Clips that become the edit.
    gone: Vec<ClipId>,
    track: usize,
    cut: BeatCut,
}

impl Plan {
    fn make(&self, p: &mut Project, live: &HashMap<MediaId, Lively>) -> Vec<ClipId> {
        if !self.gone.is_empty() {
            let all = edit::linked(p.seq(), &self.gone);
            edit::delete(p, &all, false);
        }
        let (from, to) = (self.cut.cuts[0], self.cut.cuts[self.cut.cuts.len() - 1]);
        if self.add {
            let free = |t: &Track| !t.lock && !t.clips.iter().any(|c| c.start < to && c.end() > from);
            let tracks = &p.seq().audio;
            let track = tracks.iter().position(free).unwrap_or(tracks.len());
            let mut song = self.song.clone();
            song.dur = song.dur.min(to - from);
            song.fade_out = Time::from_secs(0.4).min(song.dur.scale(0.25));
            edit::place(p, vec![(TrackRef::audio(track), song)], Place::Overwrite);
        }
        let mut shots = self.shots.clone();
        for s in &mut shots {
            s.lively = s.look.media().and_then(|m| live.get(&m)).cloned();
        }
        edit::cut_to_beat(p, &shots, &self.cut, self.track)
    }
}

pub struct CutDialog {
    music: Music,
    /// How many of the songs are on the timeline already; the others are files.
    placed: usize,
    from: Made,
    begin: Begin,
    length: Length,
    ramps: bool,
    hits: Vec<Hit>,
    mix: Option<u64>,
    fill: bool,
    sound: bool,
}

/// Files that can be shots.
fn shows(m: &Media) -> bool {
    m.kind != MediaKind::Audio && !m.offline
}

impl CutDialog {
    fn open(app: &mut App) {
        let p = app.ed.project();
        let seq = p.seq();
        let best = selected(app)
            .filter(|c| c.link.is_none())
            .or_else(|| edit::song(p, Time::ZERO, Time::MAX).cloned());
        let shown: HashSet<LinkId> = seq.video.iter().flat_map(|t| &t.clips).filter_map(|c| c.link).collect();
        let mut songs: Vec<Clip> =
            seq.audio.iter().flat_map(|t| &t.clips).filter(|c| usable(p, c)).cloned().collect();
        songs.retain(|c| c.dur > Time::from_secs(3.0) && c.link.is_none_or(|l| !shown.contains(&l)));
        songs.sort_by_key(|c| (best.as_ref().is_none_or(|b| b.id != c.id), std::cmp::Reverse(c.dur)));
        let used: HashSet<MediaId> = songs.iter().filter_map(Clip::media).collect();
        let mut songs: Vec<(String, Clip)> = songs.into_iter().map(|c| (p.clip_name(&c), c)).collect();
        let placed = songs.len();
        let files =
            p.media.iter().filter(|m| m.kind == MediaKind::Audio && !m.offline && !used.contains(&m.id));
        songs.extend(files.map(|m| {
            let source = Source::Media { id: m.id, stream: 0 };
            (m.name.clone(), Clip::new(ClipId(0), source, Time::ZERO, m.info.dur))
        }));
        let mut music = Music::new(songs, Rhythm::Mixed);
        let chosen = |s: &(String, Clip)| s.1.media().is_some_and(|m| app.sel.media.contains(m));
        if let Some(i) = music.songs.iter().position(chosen).filter(|&i| i >= placed) {
            music.at = i;
        }
        let files = p.media.iter().filter(|m| shows(m) && app.sel.media.contains(m.id)).count();
        let from = match pictures(app).len() {
            0 | 1 if files > 0 => Made::Files,
            0 | 1 => Made::All,
            _ => Made::Clips,
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        app.open(CutDialog {
            music,
            placed,
            from,
            begin: Begin::Start,
            length: Length::Secs(15),
            ramps: true,
            hits: vec![Hit::Zoom],
            mix: Some(seed),
            fill: true,
            sound: false,
        });
    }

    fn shots(&self, app: &App) -> Vec<Shot> {
        let p = app.ed.project();
        let files = |all: bool| {
            let these = p.media.iter().filter(|m| shows(m) && (all || app.sel.media.contains(m.id)));
            these.filter_map(Shot::of).collect()
        };
        match self.from {
            Made::Files => files(false),
            Made::All => files(true),
            Made::Clips => {
                let ids = pictures(app);
                let mut clips: Vec<&Clip> = ids.iter().filter_map(|&id| p.seq().clip(id)).collect();
                clips.sort_by_key(|c| c.start);
                clips.into_iter().map(Shot::from_clip).collect()
            }
        }
    }

    /// What would be made with these settings; None as long as there is no beat, no clip or no room for a cut.
    fn plan(&mut self, app: &mut App) -> Option<Plan> {
        const LEAD: f64 = 8.0;
        let shots = self.shots(app);
        if self.music.which != Rhythm::Marker {
            self.music.beats(app)?;
        }
        let p = app.ed.project();
        let (seq, fps) = (p.seq(), p.seq().fps);
        let mut song = self.music.song()?.clone();
        let add = self.music.at >= self.placed;
        let gone = if self.from == Made::Clips { pictures(app) } else { vec![] };
        let info = edit::known_beats(p, &song);
        let bar = Time::from_secs(info.map_or(0.5, |b| 60.0 / b.bpm.max(1.0)));
        let first = |c: &Clip| edit::clip_beats(p, c, Rhythm::Drop).first().map(|b| b.t - bar.scale(LEAD));
        if add {
            song.start = if gone.is_empty() { seq.end() } else { stretch(app, &gone).0 };
            if self.begin == Begin::Drop
                && let Some(t) = first(&song)
            {
                song.offset = (t - song.start).max(Time::ZERO);
                song.dur -= song.offset;
            }
        }
        let from = match self.begin {
            Begin::Drop if !add => first(&song).unwrap_or(song.start),
            Begin::Playhead if !add && song.covers(app.playhead) => app.playhead,
            _ => song.start,
        };
        let from = fps.round(from.max(song.start));
        let end = fps.floor(song.end());
        let all = edit::beat_times(p, Rhythm::Every, Some(&song), from, end);
        let mut to = end;
        if let Length::Secs(n) = self.length {
            // rather a bit more or less than a cut that isn't on a beat
            let want = from + Time::from_secs(n.into());
            if want < end {
                to = all
                    .iter()
                    .map(|b| b.t)
                    .min_by_key(|t| (*t - want).abs())
                    .filter(|t| *t > from)
                    .unwrap_or(fps.round(want));
            }
        }
        let which = |r: Rhythm| edit::beat_times(p, r, Some(&song), from, to);
        let mut cuts = edit::cuts_at(&which(self.music.which), from, to, Time::from_secs(0.2));
        if self.length == Length::Once {
            cuts.truncate(shots.len() + 1);
        }
        let to = *cuts.last()?;
        let mut beats = all;
        beats.retain(|b| b.t < to);
        let mut accents = if self.hits.is_empty() { vec![] } else { which(Rhythm::Strong) };
        accents.retain(|b| b.t < to);
        let track = gone.first().and_then(|&id| p.seq().find(id)).map_or(0, |x| x.0.index);
        let cut = BeatCut {
            beats,
            accents,
            velocity: self.ramps.then_some(Velocity { sound: false, ..Velocity::default() }),
            hits: self.hits.clone(),
            strength: 0.7 * app.settings.editing.hit_strength / 100.0,
            shuffle: self.mix,
            fill: self.fill,
            sound: self.sound,
            cuts,
        };
        (!shots.is_empty() && cut.cuts.len() > 1 && from < to).then_some(Plan {
            song,
            add,
            shots,
            gone,
            track,
            cut,
        })
    }
}

/// Looks at the videos for the parts where something happens, then makes the edit.
fn cut(app: &mut App, plan: Plan) {
    let p = app.ed.project();
    let used: HashSet<MediaId> = plan.shots.iter().filter_map(|s| s.look.media()).collect();
    let files: Vec<Media> =
        used.iter().filter_map(|&id| p.media(id)).filter(|m| m.kind == MediaKind::Video).cloned().collect();
    let work = move |job: &crate::jobs::Job| {
        let cancel = Cancel::new();
        let mut live = HashMap::new();
        for (i, m) in files.iter().enumerate() {
            job.progress(i as f32 / files.len() as f32);
            job.note(&m.name);
            let stop = || job.cancelled();
            let found = std::thread::scope(|s| {
                let one = s.spawn(|| lively(m, &cancel));
                while !one.is_finished() {
                    if stop() {
                        cancel.cancel();
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                one.join()
            });
            if stop() {
                return Ok(None);
            }
            match found {
                Ok(Ok(l)) => live.extend(l.map(|l| (m.id, l))),
                // then its middle has to do
                Ok(Err(e)) => log::warn!("{}: {e:#}", m.path.display()),
                Err(_) => {}
            }
        }
        Ok(Some(live))
    };
    app.jobs.start("Looking for the best parts", work, move |app, live| {
        let Ok(Some(live)) = live else { return };
        let from = plan.cut.cuts[0];
        let ids = app.ed.edit("Cut to the beat", |p| plan.make(p, &live));
        app.sel.clear();
        app.sel.clips.set(ids.iter().copied());
        app.seek(from);
        app.toasts.good(format!(
            "{} cut to the beat. Undo takes it back in one step.",
            count(ids.len(), "shot", "shots")
        ));
    });
}

impl Dialog for CutDialog {
    fn title(&self) -> Cow<'static, str> {
        "Cut to the beat".into()
    }
    fn width(&self) -> f32 {
        560.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let p = app.ed.project();
        if self.music.songs.is_empty() || !p.media.iter().any(shows) {
            w::note(
                ui,
                "This makes a whole edit: your clips one after the other, each cut on a beat of a song.",
            );
            w::note(ui, "Bring a song and a few videos or pictures into the project first.");
            return match buttons(ui, "Import…", true, &["Cancel"]) {
                Some(0) => {
                    app.run("import");
                    false
                }
                r => r.is_none(),
            };
        }
        let waits = self.music.trouble(app, ui);
        let plan = self.plan(app);
        match &plan {
            Some(plan) if !waits => {
                let c = &plan.cut;
                let (from, to) = (c.cuts[0], c.cuts[c.cuts.len() - 1]);
                Strip { song: Some(&plan.song), from, to, beats: &c.beats }.show(
                    app,
                    ui,
                    76.0,
                    |p, t, rect, x| {
                        let bar = w::cut_bottom(rect.shrink(3.0), 18.0).0;
                        for (i, s) in c.cuts.windows(2).enumerate() {
                            let r = Rect::from_x_y_ranges(x(s[0]) + 0.5..=x(s[1]) - 0.5, bar.y_range());
                            let color: Color32 =
                                if i % 2 == 0 { t.accent_fill } else { t.accent_fill.gamma_multiply(0.65) };
                            p.rect_filled(r, 2.0, color);
                        }
                        for b in &c.accents {
                            p.circle_filled(pos2(x(b.t) + 4.0, bar.top() - 5.0), 2.0, t.accent);
                        }
                    },
                );
                let bpm = edit::known_beats(app.ed.project(), &plan.song).map_or(0.0, |b| b.bpm);
                let secs = (to - from).secs();
                w::note(
                    ui,
                    &format!(
                        "{} in {secs:.1} seconds, {bpm:.0} beats a minute",
                        count(c.cuts.len() - 1, "shot", "shots")
                    ),
                );
            }
            None if !waits => _ = w::note(ui, "There is nothing to cut with these settings."),
            _ => {}
        }
        ui.add_space(6.0);
        w::row(ui, "Song", |ui| {
            let songs = &self.music.songs;
            let name = |i: usize| match i < self.placed {
                true => format!("{} (on the timeline)", songs[i].0),
                false => songs[i].0.clone(),
            };
            let at = self.music.at;
            if let Some(i) =
                Combo::new(&name(at)).name("Song").width(300.0).show(ui, Some(at), songs.len(), name)
            {
                self.music.at = i;
            }
        });
        let p = app.ed.project();
        let chosen = p.media.iter().filter(|m| shows(m) && app.sel.media.contains(m.id)).count();
        let all = p.media.iter().filter(|m| shows(m)).count();
        let names = [
            (Made::Clips, pictures(app).len(), "selected clip", "selected clips"),
            (Made::Files, chosen, "selected file", "selected files"),
            (Made::All, all, "file of the project", "files of the project"),
        ];
        let names: Vec<(Made, String)> =
            names.iter().filter(|n| n.1 > 0).map(|n| (n.0, count(n.1, n.2, n.3))).collect();
        w::row(ui, "Made of", |ui| {
            let items: Vec<(Made, &str)> = names.iter().map(|(f, n)| (*f, n.as_str())).collect();
            w::combo(ui, &mut self.from, &items)
        });
        self.music.rhythm(app, ui, "Cut on");
        w::row(ui, "Length", |ui| {
            let items = [
                (Length::Secs(15), "15 s"),
                (Length::Secs(30), "30 s"),
                (Length::Secs(60), "60 s"),
                (Length::Song, "Song"),
                (Length::Once, "Each clip once"),
            ];
            w::segmented(ui, &mut self.length, &items)
        });
        let song = self.music.song().cloned();
        let drops = song
            .as_ref()
            .and_then(|c| edit::known_beats(app.ed.project(), c))
            .is_some_and(|b| !b.drops.is_empty());
        let here = self.music.at < self.placed
            && song.is_some_and(|c| c.covers(app.playhead) && app.playhead > c.start);
        let mut begins = vec![(Begin::Start, "Start of the song")];
        begins.extend(drops.then_some((Begin::Drop, "Before the drop")));
        begins.extend(here.then_some((Begin::Playhead, "Playhead")));
        if !begins.iter().any(|b| b.0 == self.begin) {
            self.begin = Begin::Start;
        }
        if begins.len() > 1 {
            w::row(ui, "Begin", |ui| w::segmented(ui, &mut self.begin, &begins));
        }
        w::row(ui, "Hits", |ui| kinds(ui, &mut self.hits));
        ui.add_space(2.0);
        w::check(ui, &mut self.ramps, "Slow on the beat, fast between");
        let mut mix = self.mix.is_some();
        if w::check(ui, &mut mix, "Mix the order of the clips").changed() {
            self.mix =
                mix.then(|| app.ed.revision().wrapping_mul(0x9e37_79b9) + ui.input(|i| i.time.to_bits()));
        }
        w::check(ui, &mut self.fill, "Fill the frame, without black borders");
        w::check(ui, &mut self.sound, "Keep the sound of the clips under the music");
        if self.from == Made::Clips {
            ui.add_space(2.0);
            w::note(ui, "The selected clips are replaced by the edit.");
        }
        match buttons(ui, "Cut", plan.is_some() && !waits, &["Cancel"]) {
            Some(0) => {
                if let Some(plan) = plan {
                    cut(app, plan);
                }
                false
            }
            r => r.is_none(),
        }
    }
}

// ---------------------------------------------------------------- commands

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

const fn a_hit(id: &'static str, kind: Hit, keys: &'static [&'static str], run: fn(&mut App)) -> Cmd {
    let m = &HITS[kind as usize];
    cmd(id, m.name, ("Clip/Hits", 600 + kind as u16), Icon::Hit, keys, m.hint, has_pictures, run)
}

const MARK: &str = "Mark/Beat markers";

#[rustfmt::skip]
pub const CMDS: &[Cmd] = &[
    cmd("cut-to-beat", "Cut to the beat…", ("Add", 850), Icon::BeatCut, &["Ctrl+Shift+K"],
        "Makes a whole edit: your clips one after the other, each cut on a beat of a song.", open, CutDialog::open),
    cmd("beats-find", "Find beats", ("Mark", 700), Icon::Beat, &["Ctrl+Shift+M"],
        "Finds the beats of the selected sound or of the music. They are shown on the clip, and clips snap to them.",
        has_sound, find),
    cmd("beat-tap", "Tap the beat", ("Mark", 701), Icon::Marker, &["P"],
        "Adds a marker at what you hear. Press it to the beat while the timeline plays.", open, tap),
    cmd("beat-markers", "Every beat", (MARK, 710), Icon::Beat, &[],
        "Puts a marker on every beat of the music.", has_sound, |app| markers(app, Rhythm::Every)),
    cmd("beat-markers-2", "Every 2nd beat", (MARK, 711), Icon::Beat, &[],
        "Puts a marker on every second beat.", has_sound, |app| markers(app, Rhythm::Second)),
    cmd("beat-markers-4", "Every 4th beat", (MARK, 712), Icon::Beat, &[],
        "Puts a marker on the first beat of every bar.", has_sound, |app| markers(app, Rhythm::Fourth)),
    cmd("beat-markers-strong", "Strong beats", (MARK, 713), Icon::Beat, &[],
        "Puts a marker on the beats that stand out.", has_sound, |app| markers(app, Rhythm::Strong)),
    cmd("beat-markers-bass", "Bass hits", (MARK, 714), Icon::Beat, &[],
        "Puts a marker on every hit of the bass drum.", has_sound, |app| markers(app, Rhythm::Bass)),
    cmd("beat-markers-drops", "Drops", (MARK, 715), Icon::Beat, &[],
        "Puts a marker where the music gets loud after a calm part.", has_sound, |app| markers(app, Rhythm::Drop)),
    cmd("beats-twice", "Count twice as fast", (MARK, 800), Icon::Plus, &[],
        "For a song whose beats were found at half of its tempo.", known, |app| recount(app, "Count twice as fast", Beats::twice)),
    cmd("beats-half", "Count half as fast", (MARK, 801), Icon::Minus, &[],
        "For a song whose beats were found at twice its tempo.", known, |app| recount(app, "Count half as fast", Beats::half)),
    a_hit("hit-zoom", Hit::Zoom, &["Ctrl+Shift+1"], |app| hit(app, Hit::Zoom)),
    a_hit("hit-flash", Hit::Flash, &["Ctrl+Shift+2"], |app| hit(app, Hit::Flash)),
    a_hit("hit-shake", Hit::Shake, &["Ctrl+Shift+3"], |app| hit(app, Hit::Shake)),
    a_hit("hit-colours", Hit::Colours, &["Ctrl+Shift+4"], |app| hit(app, Hit::Colours)),
    a_hit("hit-blur", Hit::Blur, &["Ctrl+Shift+5"], |app| hit(app, Hit::Blur)),
    a_hit("hit-glow", Hit::Glow, &["Ctrl+Shift+6"], |app| hit(app, Hit::Glow)),
    a_hit("hit-glitch", Hit::Glitch, &[], |app| hit(app, Hit::Glitch)),
    a_hit("hit-negative", Hit::Negative, &[], |app| hit(app, Hit::Negative)),
    cmd("hits-on-beat", "Hits on the beat…", ("Clip/Hits", 700), Icon::Beat, &["Ctrl+Shift+H"],
        "Zoom punches, flashes and more on the beats of the music.", has_pictures, HitsDialog::open),
    cmd("speed-on-beat", "Speed on the beat…", ("Clip/Speed", 304), Icon::Beat, &["Ctrl+Shift+T"],
        "The selected clips go slowly on every beat and fast between, or the other way round.",
        |app| open(app) && !pictures(app).is_empty(), SpeedOnBeat::open),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, Stage};
    use egui::{Key, Modifiers};

    fn s(t: f64) -> Time {
        Time::from_secs(t)
    }
    /// The sample with a song of 120 beats a minute whose drop is at 16 s; its files are missing, so nothing is read.
    fn song(app: &mut App) {
        let mut p = testing::sample();
        let id = p.seq().audio[2].clips[0].media().unwrap();
        let beat =
            |i: usize| Beat { t: s(i as f64 * 0.5), strength: if i.is_multiple_of(4) { 1.0 } else { 0.6 } };
        let beats = Beats {
            bpm: 120.0,
            beats: (0..60).map(beat).collect(),
            drops: vec![s(16.0)],
            ..Default::default()
        };
        edit::set_beats(&mut p, id, Some(beats));
        for m in &mut p.media {
            m.offline = m.id != id && m.info.fps.is_none() && m.kind == MediaKind::Audio;
        }
        app.set_project(p, None);
    }
    fn until(st: &mut Stage, name: &str, done: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(st.app()) {
            assert!(Instant::now() < end, "{name} took too long");
            std::thread::sleep(Duration::from_millis(10));
            st.run();
        }
    }

    #[test]
    fn markers_go_on_beats_and_taps_are_one_step() {
        let mut app = testing::app(testing::sample());
        song(&mut app);
        let before = app.ed.project().seq().markers.len();
        assert!(app.run("beat-markers-4"));
        let n = app.ed.project().seq().markers.len();
        // every second one of 60 in fours, apart from the one that has a marker already
        assert!((before + 14..=before + 15).contains(&n), "{n}");
        app.run("beat-markers-4");
        assert_eq!(app.ed.project().seq().markers.len(), n);
        app.ed.undo();
        for t in [1.2, 1.7, 2.2] {
            app.seek(s(t));
            app.run("beat-tap");
        }
        assert_eq!(app.ed.project().seq().markers.len(), before + 3);
        app.ed.undo();
        assert_eq!(app.ed.project().seq().markers.len(), before);
        assert!(app.run("beats-twice"));
        assert_eq!(edit::known_beats(app.ed.project(), &sound(&app).unwrap()).unwrap().bpm, 240.0);
    }

    #[test]
    fn a_hit_lands_on_what_is_seen() {
        let mut st = Stage::new(song);
        let app = st.app();
        app.sel.clear();
        app.seek(s(3.0));
        st.key(Modifiers::CTRL | Modifiers::SHIFT, Key::Num1);
        let zoom = |app: &App, t: f64| app.ed.project().seq().video[0].clips[0].get(Prop::Zoom, s(t));
        assert!(zoom(st.app(), 3.0) > 125.0, "{}", zoom(st.app(), 3.0));
        assert_eq!((zoom(st.app(), 2.9), zoom(st.app(), 3.5)), (100.0, 100.0));
        st.app().ed.undo();
        assert_eq!(zoom(st.app(), 3.0), 100.0);
    }

    #[test]
    fn hits_and_speed_come_from_their_dialogs() {
        let mut st = Stage::new(song);
        let id = st.app().ed.project().seq().video[0].clips[0].id;
        st.app().sel.set_clips([id]);
        st.key(Modifiers::CTRL | Modifiers::SHIFT, Key::H);
        assert!(st.app().dialogs.any());
        st.run();
        st.click("Flash");
        st.click("Add hits");
        let clip = |st: &mut Stage| st.app().ed.project().seq().clip(id).unwrap().clone();
        let c = clip(&mut st);
        // bars begin at 0, 2 and 4 s
        assert!(c.get(Prop::Zoom, s(2.0)) > 125.0 && c.get(Prop::Exposure, s(4.0)) > 2.0);
        assert_eq!(c.get(Prop::Zoom, s(2.5)), 100.0);
        st.key(Modifiers::CTRL | Modifiers::SHIFT, Key::T);
        st.run();
        st.click("Apply");
        let c = clip(&mut st);
        assert_eq!((c.start, c.dur), (Time::ZERO, s(6.0)));
        assert!((c.speed_at(s(2.0)) - 0.4).abs() < 0.02 && (c.speed_at(s(2.25)) - 2.0).abs() < 0.05);
        assert!(c.get(Prop::Zoom, s(2.0)) > 125.0, "hits stay on their beats");
    }

    #[test]
    fn a_whole_edit_with_one_button_and_one_undo() {
        let mut st = Stage::new(song);
        st.app().sel.clear();
        let before = st.app().ed.project().clone();
        st.key(Modifiers::CTRL | Modifiers::SHIFT, Key::K);
        assert!(st.has("Cut to the beat") && st.has("Before the drop"));
        st.click("Before the drop");
        st.click("Cut");
        until(&mut st, "the edit", |app| app.jobs.list().is_empty() && *app.ed.project() != before);
        let p = st.app().ed.project().clone();
        let seq = p.seq();
        // on a new track, from eight beats before the drop on, and nothing that was there is gone
        assert_eq!(seq.video.len(), before.seq().video.len() + 1);
        assert_eq!(seq.video[..3], before.seq().video[..]);
        let made = &seq.video[3].clips;
        assert_eq!((made[0].start, made[made.len() - 1].end()), (s(12.0), s(27.0)));
        // a bar at a time before the drop, every beat after it
        assert_eq!((made[1].start, made[2].start, made[3].start), (s(14.0), s(16.0), s(16.5)));
        assert!(
            made.iter().all(
                |c| c.source_end() <= p.media_of(c).map_or(Time::MAX, |m| m.info.dur.max(c.source_end()))
            )
        );
        assert_eq!(st.app().sel.clips.len(), made.len());
        st.app().ed.undo();
        assert_eq!(*st.app().ed.project(), before);
    }

    #[test]
    fn without_music_it_says_what_is_missing() {
        let mut st = Stage::new(|app| app.set_project(Project::new(1920, 1080, Fps::new(30, 1), 1, 1), None));
        assert!(st.app().run("cut-to-beat"));
        st.run();
        assert!(st.has("Import…"));
    }
}
