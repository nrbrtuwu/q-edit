//! Sounds: the sound effects of q-edit. A click plays one, a double-click puts it at the playhead, dragging puts it
//! anywhere. Their files are made when they are used first.
use crate::App;
use crate::commands::{self, Cmd};
use crate::drag::{self, Drag, FilePart};
use crate::icons::Icon;
use crate::panels::{Action, Panel, timeline};
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Rect, Sense, Stroke, Ui, pos2, vec2};
use parking_lot::Mutex;
use qedit_audio::sounds::{self, EFFECTS, GROUPS};
use qedit_audio::{Mixer, Output};
use qedit_core::edit::Place;
use qedit_core::{Clip, ClipId, Label, Media, MediaId, MediaKind, Project, Source, Time, TrackRef};
use qedit_media::Sound;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The bin they are put into.
const BIN: &str = "Sound effects";
/// Columns of a small waveform.
const COLUMNS: usize = 96;

/// How an effect looks and how long it is.
struct Shape {
    secs: f64,
    columns: Vec<f32>,
}

/// What the panel remembers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(skip)]
    search: String,
    #[serde(skip)]
    picked: Option<usize>,
    /// Calculated in the background when the panel is shown first.
    #[serde(skip)]
    shapes: Option<Arc<Mutex<Vec<Shape>>>>,
    #[serde(skip)]
    playing: Option<Playing>,
}

struct Playing {
    i: usize,
    since: Instant,
    secs: f64,
    output: Output,
}

/// One that is played from memory.
struct Ready(Vec<[f32; 2]>);

impl Sound for Ready {
    fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool {
        for (i, o) in out.iter_mut().enumerate() {
            let n = usize::try_from(at + i as i64).ok();
            *o = n.and_then(|n| self.0.get(n)).copied().unwrap_or_default();
        }
        true
    }
    fn wait(&self, _: i64) {}
    fn len(&self) -> Option<i64> {
        Some(self.0.len() as i64)
    }
}

/// Effect number `i` as a file of a project; the file is made if it isn't there yet.
fn media(i: usize) -> anyhow::Result<Media> {
    let e = &EFFECTS[i];
    let path = e.file(&sounds::folder())?;
    let (kind, info) = qedit_media::probe(&path)?;
    Ok(Media {
        id: MediaId(0),
        path,
        rel: None,
        name: e.name.into(),
        kind,
        info,
        bin: None,
        label: Label::None,
        mark_in: None,
        mark_out: None,
        proxy: None,
        offline: false, beats: None,
    })
}

fn files(app: &mut App, i: usize) -> Vec<FilePart> {
    match media(i) {
        Ok(media) => vec![FilePart { media, part: None }],
        Err(e) => {
            log::error!("sound effect: {e:#}");
            app.toasts.error("The sound couldn't be saved. Is the disk full?");
            vec![]
        }
    }
}

/// A project with nothing but this sound in it.
fn alone(sound: &Ready) -> Project {
    let mut p = Project::new(16, 16, Default::default(), 0, 1);
    let dur = Time::from_samples(sound.0.len() as i64, qedit_audio::RATE);
    let info = qedit_core::MediaInfo { dur, audio: vec![Default::default()], ..Default::default() };
    let (id, clip) = (MediaId(p.new_id()), ClipId(p.new_id()));
    p.media.push(Media {
        id,
        path: "sound".into(),
        rel: None,
        name: String::new(),
        kind: MediaKind::Audio,
        info,
        bin: None,
        label: Label::None,
        mark_in: None,
        mark_out: None,
        proxy: None,
        offline: false, beats: None,
    });
    if let Some(t) = p.seq_mut().track_mut(TrackRef::audio(0)) {
        t.clips.push(Clip::new(clip, Source::Media { id, stream: 0 }, Time::ZERO, dur));
    }
    p
}

/// Lets one be heard; whatever plays stops.
fn play(app: &mut App, i: usize) {
    app.pause();
    super::source::pause(app);
    let output = match app.ui.sounds.playing.take() {
        Some(p) => Ok(p.output),
        None => app.sound_output(),
    };
    let output = match output {
        Ok(o) => o,
        Err(e) => {
            log::error!("sound effect: {e:#}");
            return app.toasts.error("There is no sound output. Choose one in the preferences.");
        }
    };
    let sound = Ready(EFFECTS[i].samples());
    let (secs, project) = (sound.0.len() as f64 / f64::from(qedit_audio::RATE), alone(&sound));
    let sound: Arc<dyn Sound> = Arc::new(sound);
    let mut mixer = Mixer::new(Arc::new(move |_| sound.clone()));
    let active = project.active;
    mixer.set(Arc::new(project), active);
    let (volume, mute) = super::mixer::monitor(app);
    output.stop();
    output.set_mixer(mixer);
    output.set_volume(volume);
    output.set_mute(mute);
    output.play(Time::ZERO, 1.0);
    app.ui.sounds.playing = Some(Playing { i, since: Instant::now(), secs, output });
}

/// Onto a free track at the playhead.
fn add(app: &mut App, i: usize) {
    let parts = files(app, i);
    if !parts.is_empty() {
        let at = app.playhead;
        timeline::drops::add_parts(app, "Add sound effect", Some(BIN), &parts, at, Place::Overwrite);
    }
}

/// The shapes of all effects, as far as they are known.
fn shapes(app: &mut App) -> Arc<Mutex<Vec<Shape>>> {
    if let Some(s) = &app.ui.sounds.shapes {
        return s.clone();
    }
    let all = Arc::new(Mutex::new(vec![]));
    app.ui.sounds.shapes = Some(all.clone());
    let (into, remote) = (all.clone(), app.remote());
    app.jobs.quietly(
        move |job| {
            for e in EFFECTS {
                if job.cancelled() {
                    break;
                }
                let x = e.samples();
                let peak = |part: &[[f32; 2]]| part.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
                let columns = x.chunks(x.len().div_ceil(COLUMNS).max(1)).map(peak).collect();
                into.lock().push(Shape { secs: x.len() as f64 / f64::from(qedit_audio::RATE), columns });
            }
            remote.repaint();
            Ok(())
        },
        |_, _| {},
    );
    all
}

/// The effects that match the search, group by group.
fn found(search: &str) -> Vec<(&'static str, Vec<usize>)> {
    let needle = search.trim().to_lowercase();
    let fits = |i: &usize| {
        let e = &EFFECTS[*i];
        needle.is_empty() || format!("{} {} {}", e.name, e.group, e.words).to_lowercase().contains(&needle)
    };
    let of = |g: &'static str| (g, (0..EFFECTS.len()).filter(|i| EFFECTS[*i].group == g).filter(fits).collect());
    GROUPS.iter().map(|g| of(g)).filter(|(_, l): &(_, Vec<usize>)| !l.is_empty()).collect()
}

fn row(app: &mut App, ui: &mut Ui, i: usize, shape: Option<&Shape>) {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click_and_drag());
    let e = &EFFECTS[i];
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, e.name));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let picked = app.ui.sounds.picked == Some(i);
    // how far it is, while it can be heard
    let done = app.ui.sounds.playing.as_ref().filter(|p| p.i == i).map(|p| p.since.elapsed().as_secs_f64() / p.secs);
    let done = done.filter(|d| *d < 1.0);
    if picked {
        ui.painter().rect_filled(rect, theme::RADIUS, t.selected());
    } else if r.hovered() {
        ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
    }
    let strong = picked || r.hovered() || done.is_some();
    let (icon, rest) = w::cut_left(rect.shrink2(vec2(6.0, 0.0)), 22.0);
    let glyph = Rect::from_center_size(pos2(icon.left() + 7.0, icon.center().y), vec2(14.0, 14.0));
    w::icon_at(ui.painter(), if done.is_some() { Icon::Speaker } else { Icon::Play }, glyph, if strong { t.text } else { t.faint });
    let (time, rest) = w::cut_right(rest, 40.0);
    let (name, wave) = w::cut_left(rest, (rest.width() * 0.5).clamp(90.0, 170.0));
    w::text_in(ui.painter(), name, e.name, theme::body(), if strong { t.text } else { t.dim }, Align::Min);
    if let Some(s) = shape {
        w::text_in(ui.painter(), time, format!("{:.1} s", s.secs).as_str(), theme::small(), t.faint, Align::Max);
        let wave = wave.shrink2(vec2(4.0, 5.0));
        let step = wave.width() / COLUMNS as f32;
        for (n, v) in s.columns.iter().enumerate() {
            let x = wave.left() + (n as f32 + 0.5) * step;
            let h = (v * wave.height() / 2.0).max(0.5);
            let passed = done.is_some_and(|d| (n as f64) < d * COLUMNS as f64);
            let color = if passed { t.accent } else if strong { t.dim } else { t.faint };
            ui.painter().vline(x, wave.center().y - h..=wave.center().y + h, Stroke::new(step.min(1.5), color));
        }
    }
    if r.clicked() && !r.double_clicked() {
        app.ui.sounds.picked = Some(i);
        app.focus = Panel::Sounds;
        play(app, i);
    }
    if r.double_clicked() {
        add(app, i);
    }
    if r.drag_started_by(egui::PointerButton::Primary) {
        app.ui.sounds.picked = Some(i);
        let parts = files(app, i);
        if !parts.is_empty() {
            drag::source(ui, &r, || Drag::Parts { name: e.name.into(), bin: Some(BIN.into()), parts });
        }
    }
    r.context_menu(|ui| {
        if w::MenuItem::new("Play").icon(Icon::Play).show(ui).clicked() {
            play(app, i);
            ui.close();
        }
        if w::MenuItem::new("Add at the playhead").icon(Icon::Plus).show(ui).clicked() {
            add(app, i);
            ui.close();
        }
    });
    w::tip(r, e.name, "", "Click to hear it. Double-click or drag it to use it.");
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let now = app.ui.sounds.playing.as_ref().map(|p| p.secs - p.since.elapsed().as_secs_f64());
    match now {
        Some(left) if left > 0.0 => ui.ctx().request_repaint_after(Duration::from_millis(33)),
        // the device isn't kept open for nothing
        Some(left) if left < -1.0 => app.ui.sounds.playing = None,
        Some(left) => ui.ctx().request_repaint_after(Duration::from_secs_f64(left + 1.05)),
        None => {}
    }
    w::toolbar(ui, |ui| {
        w::search_field(ui, &mut app.ui.sounds.search, "Search sounds");
    });
    let groups = found(&app.ui.sounds.search);
    if groups.is_empty() {
        commands::empty(ui, app, Icon::Music, "Nothing here", "Try another word.", "");
        return;
    }
    let shapes = shapes(app);
    w::body(ui, "sounds", |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for (heading, list) in groups {
            super::inspector::caption(ui, heading);
            for i in list {
                row(app, ui, i, shapes.lock().get(i));
            }
            ui.add_space(6.0);
        }
    });
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "sound-effect-add");
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[Cmd {
    id: "sound-effect-add",
    name: "Add sound effect",
    help: "Puts the sound chosen in the Sounds panel at the playhead, on a track with room for it.",
    menu: "Clip/Sound",
    at: 706,
    icon: Some(Icon::Plus),
    on: |app| app.start.is_none(),
    run: |app| match app.ui.sounds.picked {
        Some(i) => add(app, i),
        None => {
            app.dock.show_panel(Panel::Sounds);
            app.toasts.info("Choose a sound in the Sounds panel first.");
        }
    },
    ..Cmd::NEW
}];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Does it.
pub fn act(_app: &mut App, _what: Action) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, Stage};

    #[test]
    fn search_knows_other_words() {
        let names = |s: &str| -> Vec<&str> {
            found(s).into_iter().flat_map(|g| g.1).map(|i| EFFECTS[i].name).collect()
        };
        assert_eq!(names("").len(), EFFECTS.len());
        assert_eq!(names("photo"), ["Camera shutter"]);
        assert!(names("transition").len() >= 5 && names("zzz").is_empty());
    }

    #[test]
    fn heard_and_added() {
        let mut s = Stage::sized(vec2(1600.0, 1000.0), 1.0, |app| {
            app.set_project(testing::sample(), None);
            app.dock.show_panel(Panel::Sounds);
        });
        s.run();
        let clips = |s: &mut Stage| s.app().ed.project().seq().clips().count();
        let before = clips(&mut s);
        s.click("Boom");
        assert!(s.app().ui.sounds.playing.as_ref().is_some_and(|p| p.output.playing()));
        assert_eq!(clips(&mut s), before);
        s.app().run("sound-effect-add");
        s.run();
        let app = s.app();
        let p = app.ed.project().clone();
        let id = app.sel.clips.iter().next().unwrap();
        let (c, m) = (p.seq().clip(id).unwrap(), p.media_of(p.seq().clip(id).unwrap()).unwrap());
        assert_eq!((c.start, m.name.as_str(), m.kind), (app.playhead, "Boom", MediaKind::Audio));
        assert!(m.path.is_file() && (c.dur.secs() - m.info.dur.secs()).abs() < 0.05);
        assert_eq!(p.bins.iter().find(|b| Some(b.id) == m.bin).map(|b| b.name.as_str()), Some(BIN));
        // once more: the same file, on another track as this one is taken now
        app.run("sound-effect-add");
        let p = app.ed.project();
        assert_eq!(p.media.iter().filter(|m| m.name == "Boom").count(), 1);
        assert_eq!(clips(&mut s), before + 2);
        // dragged onto the timeline
        let from = s.find("Punch");
        let to = s.find("Tracks");
        s.drag(from, to);
        assert_eq!(clips(&mut s), before + 3);
        assert!(s.app().ed.project().media.iter().any(|m| m.name == "Punch"));
        s.app().run("undo");
        assert!(!s.app().ed.project().media.iter().any(|m| m.name == "Punch"));
    }
}
