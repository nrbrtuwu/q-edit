//! Export queue: what is exported, what waits and what is done. Every entry works on the project as it was when it
//! was added, so editing goes on undisturbed.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::overlay::Tone;
use crate::panels::{Action, Panel};
use crate::settings::AfterExport;
use crate::status::bytes;
use crate::taskbar::{self, Shown};
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn, Picked};
use crate::window;
use egui::{Align, Color32, Rect, StrokeKind, TextureHandle, Ui, pos2, vec2};
use qedit_core::{Time, clock};
use qedit_engine::export::{self, Control, Done, Picture, Task};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const ROW: f32 = 62.0;

/// How far an entry is.
#[derive(Clone, Debug)]
pub enum Phase {
    Waiting,
    Running,
    Done(Box<Done>),
    /// Why, in words for people.
    Failed(String),
    Cancelled,
}

/// One export.
pub struct Entry {
    pub id: u64,
    pub name: String,
    /// "1920 x 1080, 30 fps, MP4".
    pub about: String,
    pub task: Task,
    pub phase: Phase,
    pub control: Control,
    /// "Export now": before what was only put into the queue.
    first: bool,
    /// The thread is through, also with cleaning up.
    over: Arc<AtomicBool>,
    picture: Option<(Arc<Picture>, TextureHandle)>,
}

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(skip)]
    pub list: Vec<Entry>,
    #[serde(skip)]
    pub picked: Picked<u64>,
    /// Nothing new is started.
    #[serde(skip)]
    held: bool,
    #[serde(skip)]
    last_id: u64,
    #[serde(skip)]
    button: Shown,
    /// The button shows red until somebody looks.
    #[serde(skip)]
    failed: bool,
    #[serde(skip)]
    notified: bool,
}

impl State {
    fn entry(&mut self, id: u64) -> Option<&mut Entry> {
        self.list.iter_mut().find(|e| e.id == id)
    }
    /// The one being written.
    pub fn running(&self) -> Option<&Entry> {
        self.list.iter().find(|e| matches!(e.phase, Phase::Running))
    }
    /// Something was put into the queue and isn't done yet.
    pub fn waits(&self) -> bool {
        self.list.iter().any(|e| matches!(e.phase, Phase::Waiting))
    }
    /// Whether an entry that isn't finished will write this file.
    pub fn takes(&self, path: &Path) -> bool {
        let open = |e: &&Entry| matches!(e.phase, Phase::Waiting | Phase::Running);
        self.list.iter().filter(open).any(|e| e.task.path == path)
    }
}

/// Adds an export. `start`: it comes before the others that wait, and the queue gets going; else the queue goes on
/// if it is running, and otherwise waits for "Start".
pub fn add(app: &mut App, name: String, about: String, task: Task, start: bool) {
    let q = &mut app.ui.queue;
    q.held = !start && (q.held || q.running().is_none());
    q.last_id += 1;
    let waits = |e: &Entry| matches!(e.phase, Phase::Waiting) && !e.first;
    let at = if start { q.list.iter().position(waits).unwrap_or(q.list.len()) } else { q.list.len() };
    let entry = Entry {
        id: q.last_id,
        name,
        about,
        task,
        phase: Phase::Waiting,
        control: Control::new(),
        first: start,
        over: Arc::new(AtomicBool::new(true)),
        picture: None,
    };
    q.list.insert(at, entry);
    next(app);
}

/// Starts the first one that waits, unless one is running.
fn next(app: &mut App) {
    let q = &mut app.ui.queue;
    if q.held || q.running().is_some() {
        return;
    }
    let Some(e) = q.list.iter_mut().find(|e| matches!(e.phase, Phase::Waiting)) else { return };
    e.phase = Phase::Running;
    e.control = Control::new();
    e.over = Arc::new(AtomicBool::new(false));
    let (id, task, control, over) = (e.id, e.task.clone(), e.control.clone(), e.over.clone());
    let work = move |job: &crate::jobs::Job| {
        std::thread::scope(|s| {
            let mine = control.clone();
            let run = s.spawn(move || export::export(&task, &mine));
            while !run.is_finished() {
                job.progress(control.progress() as f32);
                job.note(if control.paused() { "Paused".into() } else { control.note() });
                if job.cancelled() {
                    control.cancel();
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            over.store(true, Relaxed);
            run.join().unwrap_or_else(|_| Err(anyhow::anyhow!("Something went wrong inside q-edit.")))
        })
    };
    app.jobs.start(format!("Exporting {}", e.name), work, move |app, result| ended(app, id, result));
}

fn ended(app: &mut App, id: u64, result: anyhow::Result<Done>) {
    let away = app.ctx.input(|i| i.viewport().focused == Some(false));
    if let Some(e) = app.ui.queue.entry(id) {
        let (name, cancelled) = (e.name.clone(), e.control.cancelled());
        let mut news = None;
        match result {
            Ok(done) => {
                let (path, notes) = (done.path.clone(), done.notes.join(" "));
                e.phase = Phase::Done(Box::new(done));
                let tone = if notes.is_empty() { Tone::Good } else { Tone::Warn };
                let text = if notes.is_empty() { format!("Exported {name}") } else { format!("Exported {name}. {notes}") };
                let p = path.clone();
                app.toasts.with(tone, text, "Show in folder", move |_| window::show_in_folder(&p));
                match app.settings.export.after {
                    AfterExport::Nothing => {}
                    AfterExport::Folder => window::show_in_folder(&path),
                    AfterExport::Play => play(&path),
                }
                news = Some("The export is done");
            }
            Err(_) if cancelled => e.phase = Phase::Cancelled,
            Err(err) => {
                log::error!("export of {name}: {err:#}");
                let why = err.to_string();
                app.toasts.error(format!("{name} couldn't be exported. {why}"));
                e.phase = Phase::Failed(why);
                app.ui.queue.failed = true;
                news = Some("The export stopped");
            }
        }
        if let (Some(news), Some(h)) = (news, app.hwnd) {
            if app.settings.export.chime {
                crate::keeping::beep();
            }
            if away {
                taskbar::notify(h, news, &name);
                app.ui.queue.notified = true;
            }
        }
    }
    next(app);
}

fn play(path: &Path) {
    if path.is_dir() { window::open_folder(path) } else { window::open_file(path) }
}

/// Every frame: the button in the task bar.
pub(crate) fn follow(app: &mut App) {
    let Some(h) = app.hwnd else { return };
    if app.ctx.input(|i| i.viewport().focused == Some(true)) {
        app.ui.queue.failed = false;
        if std::mem::take(&mut app.ui.queue.notified) {
            taskbar::forget(h);
        }
    }
    let q = &mut app.ui.queue;
    let now = match q.running() {
        Some(e) => {
            let part = (e.control.progress() * 100.0) as u32;
            if e.control.paused() { Shown::Paused(part) } else { Shown::Working(part) }
        }
        None if q.failed => Shown::Failed,
        None => Shown::Nothing,
    };
    if now != q.button {
        q.button = now;
        taskbar::show(h, now);
    }
}

/// q-edit ends: running exports are stopped, and get a moment to delete what they have written.
pub(crate) fn close(app: &mut App) {
    app.ui.queue.list.iter().for_each(|e| e.control.cancel());
    let end = Instant::now() + Duration::from_secs(4);
    while app.ui.queue.list.iter().any(|e| !e.over.load(Relaxed)) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(h) = app.hwnd {
        taskbar::forget(h);
    }
}

/// What a click on a small button does.
#[derive(Clone, Copy, PartialEq)]
enum Click {
    Pause,
    Cancel,
    Retry,
    Play,
    Show,
    Remove,
    Up,
    Down,
}

fn click(app: &mut App, id: u64, what: Click) {
    let q = &mut app.ui.queue;
    let Some(at) = q.list.iter().position(|e| e.id == id) else { return };
    let e = &mut q.list[at];
    match what {
        Click::Pause => e.control.pause(!e.control.paused()),
        Click::Cancel if matches!(e.phase, Phase::Running) => e.control.cancel(),
        Click::Cancel => e.phase = Phase::Cancelled,
        Click::Retry => {
            // to the end of the queue: the others were asked for earlier
            let mut e = q.list.remove(at);
            e.phase = Phase::Waiting;
            q.list.push(e);
        }
        Click::Play | Click::Show => {
            if let Phase::Done(d) = &e.phase {
                if !d.path.exists() {
                    app.toasts.warn("The file isn't there any more. It was moved or deleted.");
                } else if what == Click::Play {
                    play(&d.path);
                } else {
                    window::show_in_folder(&d.path);
                }
            }
        }
        Click::Remove => {
            e.control.cancel();
            if !matches!(e.phase, Phase::Running) {
                q.list.remove(at);
            }
        }
        Click::Up | Click::Down => {
            let to = if what == Click::Up { at.checked_sub(1) } else { Some(at + 1) };
            if let Some(to) = to.filter(|t| *t < q.list.len()) {
                q.list.swap(at, to);
            }
        }
    }
    next(app);
}

fn time(d: Duration) -> String {
    clock(Time::from_secs(d.as_secs_f64().ceil()))
}

/// The two lines beside the picture, and the colour of the second.
fn lines(e: &Entry, t: &theme::Theme) -> (String, Color32) {
    match &e.phase {
        Phase::Waiting => (format!("Waits. {}", e.about), t.dim),
        Phase::Cancelled => ("Cancelled".into(), t.dim),
        Phase::Failed(why) => (why.clone(), t.error),
        Phase::Done(d) => {
            let speed = d.dur.secs() / d.took.as_secs_f64().max(0.01);
            (format!("{}, {} long, took {} ({speed:.1}x)", bytes(d.bytes), clock(d.dur), time(d.took)), t.dim)
        }
        Phase::Running => {
            let c = &e.control;
            let percent = (c.progress() * 100.0).floor();
            let note = c.note();
            let text = if c.paused() {
                format!("{percent} %, paused")
            } else if !note.is_empty() {
                note
            } else if let Some(left) = c.left() {
                format!("{percent} %, {} left, {:.0} pictures a second", time(left), c.speed())
            } else {
                "Starting".into()
            };
            (text, t.dim)
        }
    }
}

fn buttons(e: &Entry) -> &'static [(Click, Icon, &'static str)] {
    use Click::*;
    match e.phase {
        Phase::Running if e.control.paused() => &[(Cancel, Icon::Close, "Cancel"), (Pause, Icon::Play, "Go on")],
        Phase::Running => &[(Cancel, Icon::Close, "Cancel"), (Pause, Icon::Pause, "Pause")],
        Phase::Waiting => {
            &[(Cancel, Icon::Close, "Cancel"), (Down, Icon::ArrowDown, "Later"), (Up, Icon::ArrowUp, "Earlier")]
        }
        Phase::Done(_) => {
            &[(Remove, Icon::Close, "Remove from the list"), (Show, Icon::Folder, "Show in folder"), (Play, Icon::Play, "Play")]
        }
        _ => &[(Remove, Icon::Close, "Remove from the list"), (Retry, Icon::Refresh, "Try again")],
    }
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    if app.ui.queue.list.is_empty() {
        let text = "Exports run here in the background while you go on editing.";
        let id = if app.dock.is_visible(Panel::Export) { "" } else { "export" };
        commands::empty(ui, app, Icon::Queue, "Nothing to export", text, id);
        return;
    }
    let t = theme(ui);
    let ctx = ui.ctx().clone();
    let ids: Vec<u64> = app.ui.queue.list.iter().map(|e| e.id).collect();
    let mut picked = std::mem::take(&mut app.ui.queue.picked);
    let mut hit = None;
    if app.ui.queue.held {
        let paused = app.ui.queue.running().is_some();
        w::toolbar(ui, |ui| {
            ui.colored_label(t.dim, if paused { "The queue is paused." } else { "The queue isn't started." });
            w::right(ui, |ui| {
                let name = if paused { "Go on" } else { "Start exports" };
                if w::Btn::new(name).icon(Icon::Play).primary().show(ui).clicked() {
                    app.run("queue-pause");
                }
            });
        });
    }
    let list = &mut app.ui.queue.list;
    let out = w::list(ui, "queue", &ids, ROW, &mut picked, |ui, i, item| {
        let e = &mut list[i];
        let row = item.rect.shrink2(vec2(8.0, 6.0));
        let (left, rest) = w::cut_left(row, 88.0);
        thumb(ui, &ctx, e, Rect::from_min_size(left.min, vec2(80.0, row.height())), &t);
        let acts = buttons(e);
        let (right, middle) = w::cut_right(rest, acts.len() as f32 * 24.0 + 6.0);
        let (top, below) = w::cut_top(middle, 19.0);
        let (second, bar) = w::cut_top(below, 17.0);
        w::text_in(ui.painter(), top, e.name.as_str(), theme::body(), t.text, Align::Min);
        let (text, color) = lines(e, &t);
        w::text_in(ui.painter(), second, text.as_str(), theme::small(), color, Align::Min);
        if matches!(e.phase, Phase::Running) {
            let line = Rect::from_min_size(pos2(bar.left(), bar.center().y - 2.0), vec2(bar.width(), 4.0));
            let part = Some(e.control.progress() as f32).filter(|p| *p > 0.0);
            w::at(ui, line, |ui| w::progress(ui, part, line.width()));
        }
        for (n, (what, icon, name)) in acts.iter().enumerate() {
            let at = Rect::from_center_size(
                pos2(right.right() - 12.0 - n as f32 * 24.0, row.center().y),
                vec2(22.0, 22.0),
            );
            if w::at(ui, at, |ui| IconBtn::new(*icon, name).small().show(ui)).clicked() {
                hit = Some((e.id, *what));
            }
        }
    });
    if let Some(e) = out.open.and_then(|i| app.ui.queue.list.get(i)) {
        hit = hit.or(matches!(e.phase, Phase::Done(_)).then_some((e.id, Click::Play)));
    }
    app.ui.queue.picked = picked;
    if let Some((id, what)) = hit {
        click(app, id, what);
    }
}

fn thumb(ui: &Ui, ctx: &egui::Context, e: &mut Entry, rect: Rect, t: &theme::Theme) {
    let p = ui.painter();
    p.rect_filled(rect, theme::RADIUS, t.input);
    if let Some(now) = matches!(e.phase, Phase::Running).then(|| e.control.picture()).flatten()
        && e.picture.as_ref().is_none_or(|(old, _)| !Arc::ptr_eq(old, &now))
    {
        let size = [now.width as usize, now.height as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &now.rgba);
        let texture = ctx.load_texture("export", image, egui::TextureOptions::LINEAR);
        e.picture = Some((now, texture));
    }
    if let Some((_, tex)) = &e.picture {
        let size = tex.resolution_vec2();
        let k = (rect.width() / size.x).min(rect.height() / size.y);
        let at = Rect::from_center_size(rect.center(), size * k);
        p.image(tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    } else {
        let icon = if e.task.settings.format.sound_only() { Icon::Music } else { Icon::Film };
        w::icon_at(p, icon, Rect::from_center_size(rect.center(), vec2(20.0, 20.0)), t.faint);
    }
    let mark = match e.phase {
        Phase::Done(_) => Some((Icon::Check, t.good)),
        Phase::Failed(_) => Some((Icon::Warning, t.error)),
        _ => None,
    };
    if let Some((icon, color)) = mark {
        let at = Rect::from_min_size(rect.right_bottom() - vec2(19.0, 19.0), vec2(17.0, 17.0));
        p.rect(at, theme::RADIUS, t.popup, (1.0, t.line), StrokeKind::Inside);
        w::icon_at(p, icon, at.shrink(1.0), color);
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "queue-clear");
    commands::cmd_button_small(ui, app, "queue-pause");
}

fn finished(e: &Entry) -> bool {
    !matches!(e.phase, Phase::Waiting | Phase::Running)
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "queue-pause",
        name: "Pause exports",
        help: "Stops working on the queue for now, to have the whole computer for something else.",
        menu: "File/Other exports",
        at: 330,
        icon: Some(Icon::Pause),
        on: |app| app.ui.queue.held || app.ui.queue.list.iter().any(|e| !finished(e)),
        checked: Some(|app| app.ui.queue.held),
        run: |app| {
            let q = &mut app.ui.queue;
            q.held = !q.held;
            if let Some(e) = q.running() {
                e.control.pause(q.held);
            }
            next(app);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "queue-clear",
        name: "Remove finished exports",
        help: "Takes everything that is done, failed or cancelled off the queue. The files stay.",
        menu: "File/Other exports",
        at: 331,
        icon: Some(Icon::Trash),
        on: |app| app.ui.queue.list.iter().any(finished),
        run: |app| app.ui.queue.list.retain(|e| !finished(e)),
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(app: &App, what: Action) -> bool {
    let q = &app.ui.queue;
    match what {
        Action::Delete | Action::Deselect => !q.picked.is_empty(),
        Action::SelectAll => !q.list.is_empty(),
        _ => false,
    }
}

/// Carries it out; only called if [`can`] says so.
pub fn act(app: &mut App, what: Action) {
    let q = &mut app.ui.queue;
    match what {
        Action::Delete => {
            let ids: Vec<u64> = q.picked.iter().collect();
            q.picked.clear();
            ids.into_iter().for_each(|id| click(app, id, Click::Remove));
        }
        Action::Deselect => q.picked.clear(),
        Action::SelectAll => q.picked.set(q.list.iter().map(|e| e.id).collect::<Vec<_>>()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use qedit_core::Source;

    /// A task that needs no files: a red picture of half a second.
    fn task(app: &App, dir: &Path, name: &str) -> Task {
        let mut p = qedit_core::Project::new(320, 240, qedit_core::Fps::new(30, 1), 1, 1);
        let id = qedit_core::ClipId(p.new_id());
        let red = Source::Solid { color: qedit_core::Color::rgb(200, 0, 0) };
        p.seq_mut().video[0].clips.push(qedit_core::Clip::new(id, red, Time::ZERO, Time::from_secs(0.5)));
        let (sequence, to) = (p.active, p.seq().end());
        let settings = export::Settings::for_format(export::Format::Mkv);
        let settings = export::Settings { encoder: "libx264".into(), ..settings };
        Task {
            project: Arc::new(p),
            sequence,
            from: Time::ZERO,
            to,
            settings,
            path: dir.join(name),
            prefer: String::new(),
            background: app.settings.export.low_priority,
            sounds: None,
        }
    }

    fn wait(app: &mut App, done: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(app) {
            for call in app.jobs.take_calls() {
                call(app);
            }
            assert!(Instant::now() < end, "it takes too long");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn one_after_the_other() {
        let mut app = testing::app(testing::sample());
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.mkv", "b.mkv", "c.mkv"] {
            let t = task(&app, dir.path(), name);
            add(&mut app, name.into(), String::new(), t, true);
        }
        let phases = |app: &App| app.ui.queue.list.iter().map(|e| (e.name.clone(), e.phase.clone())).collect::<Vec<_>>();
        assert!(matches!(phases(&app)[..], [(_, Phase::Running), (_, Phase::Waiting), (_, Phase::Waiting)]));
        assert!(app.ui.queue.takes(&dir.path().join("b.mkv")));
        let id = app.ui.queue.list[2].id;
        click(&mut app, id, Click::Up);
        assert_eq!(app.ui.queue.list[1].name, "c.mkv");
        click(&mut app, id, Click::Cancel);
        wait(&mut app, |app| app.ui.queue.list.iter().all(finished));
        assert!(matches!(phases(&app)[..], [(_, Phase::Done(_)), (_, Phase::Cancelled), (_, Phase::Done(_))]));
        assert!(dir.path().join("a.mkv").exists() && dir.path().join("b.mkv").exists());
        assert!(!dir.path().join("c.mkv").exists());

        click(&mut app, id, Click::Retry);
        wait(&mut app, |app| app.ui.queue.list.iter().all(finished));
        assert!(dir.path().join("c.mkv").exists());
        assert!(app.run("queue-clear") && app.ui.queue.list.is_empty());
    }

    #[test]
    fn closing_while_exporting_leaves_nothing_behind() {
        let mut app = testing::app(testing::sample());
        let dir = tempfile::tempdir().unwrap();
        let mut t = task(&app, dir.path(), "long.mkv");
        let p = Arc::make_mut(&mut t.project);
        p.seq_mut().video[0].clips[0].dur = Time::from_secs(3600.0);
        t.to = Time::from_secs(3600.0);
        add(&mut app, "long.mkv".into(), String::new(), t, true);
        // it is really writing
        wait(&mut app, |app| app.ui.queue.running().is_some_and(|e| e.control.progress() > 0.0));
        let begun = Instant::now();
        close(&mut app);
        assert!(begun.elapsed() < Duration::from_secs(4), "{:?}", begun.elapsed());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn what_fails_says_why_and_the_next_one_starts() {
        let mut app = testing::app(testing::sample());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("file"), "x").unwrap();
        let bad = task(&app, &dir.path().join("file"), "a.mkv"); // a file isn't a folder
        let good = task(&app, dir.path(), "b.mkv");
        add(&mut app, "a.mkv".into(), String::new(), bad, false);
        add(&mut app, "b.mkv".into(), String::new(), good, false);
        assert!(app.ui.queue.running().is_none());
        assert!(app.run("queue-pause"));
        wait(&mut app, |app| app.ui.queue.list.iter().all(finished));
        let l = &app.ui.queue.list;
        assert!(matches!(&l[0].phase, Phase::Failed(why) if why.contains("can't be made")), "{:?}", l[0].phase);
        assert!(matches!(l[1].phase, Phase::Done(_)));
    }
}
