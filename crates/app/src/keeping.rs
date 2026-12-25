//! What happens without being asked: autosave and recovery, backups, the cache, the sounds after long tasks, and the
//! selection that follows the playhead. All of it does as the settings say.
use crate::App;
use crate::dialogs::help;
use crate::jobs::Job;
use crate::overlay::Ask;
use egui::{Context, UserAttentionType, ViewportCommand};
use qedit_core::autosave::{self, Recovery};
use qedit_core::{Time, paths};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant, SystemTime};

/// Tasks shorter than this end without a sound.
const LONG: f32 = 8.0;

/// What has to be remembered between two frames for all of it.
#[derive(Default)]
pub(crate) struct Keeping {
    started: bool,
    recovery: Option<Arc<Recovery>>,
    /// The open project was left behind by a crash; the copy goes when it is saved.
    pub recovered: Option<autosave::Leftover>,
    /// A copy is being written right now.
    writing: Arc<AtomicBool>,
    /// The revision of the project that was written last.
    written: u64,
    next: f64,
    jobs: Vec<Job>,
    playhead: Time,
}

/// What is done once and then from time to time; not in tests, as it touches the disk.
pub(crate) fn tick(app: &mut App, ctx: &Context) {
    let now = ctx.input(|i| i.time);
    if !std::mem::replace(&mut app.keeping.started, true) {
        start(app);
        app.keeping.next = now + app.settings.general.autosave.max(1) as f64;
    }
    if !app.ed.dirty() || app.start.is_some() {
        if app.keeping.writing.load(SeqCst) {
            // else the copy would be there after it was deleted
            ctx.request_repaint_after_secs(0.1);
        } else if app.keeping.written != 0 {
            app.keeping.written = 0;
            if let Some(r) = &app.keeping.recovery {
                r.clear();
            }
        }
        return;
    }
    let every = app.settings.general.autosave;
    if every == 0 || app.keeping.written == app.ed.revision() || app.ed.editing() {
        return;
    }
    if now < app.keeping.next {
        ctx.request_repaint_after_secs((app.keeping.next - now) as f32 + 0.1);
        return;
    }
    app.keeping.next = now + every as f64;
    app.keeping.written = app.ed.revision();
    if app.settings.general.save_automatically && app.file.is_some() {
        app.save(false, |_| {});
    } else if let Some(r) = app.keeping.recovery.clone() {
        let (p, file, writing) = (app.ed.project().clone(), app.file.clone(), app.keeping.writing.clone());
        writing.store(true, SeqCst);
        app.jobs.quietly(
            move |_| {
                let done = r.write(&p, file.as_deref());
                drop(r);
                writing.store(false, SeqCst);
                Ok(done?)
            },
            |_, r| {
                if let Err(e) = r {
                    log::error!("autosave: {e:#}");
                }
            },
        );
    }
}

fn start(app: &mut App) {
    match Recovery::new() {
        Ok(r) => app.keeping.recovery = Some(Arc::new(r)),
        Err(e) => log::error!("autosave is off: {e}"),
    }
    let days = app.settings.files.cache_days as u64;
    let most = (app.settings.files.cache_gb.max(0.1) as f64 * 1e9) as u64;
    app.jobs.quietly(
        move |_| {
            if days > 0 {
                prune(&paths::cache_dir(), Duration::from_secs(days * 86400));
            }
            limit(&paths::cache_dir(), most);
            Ok(())
        },
        |_, _| {},
    );
    if app.settings.general.forget_missing {
        let all: Vec<_> = app.memory.recent.iter().map(|r| r.path.clone()).collect();
        app.jobs.quietly(
            move |_| Ok(all.into_iter().filter(|f| !f.exists()).collect::<Vec<_>>()),
            |app, gone| {
                let gone = gone.unwrap_or_default();
                app.memory.recent.retain(|r| !gone.contains(&r.path));
            },
        );
    }
    help::greet(app);
}

/// Deletes the files below `dir` that weren't written for longer than `age`; returns the bytes freed.
pub(crate) fn prune(dir: &Path, age: Duration) -> u64 {
    let mut freed = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            freed += prune(&e.path(), age);
        } else if m.modified().is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|d| d >= age))
            && std::fs::remove_file(e.path()).is_ok()
        {
            freed += m.len();
        }
    }
    freed
}

/// Deletes the oldest files below `dir` until the rest takes no more than `most` bytes.
pub(crate) fn limit(dir: &Path, most: u64) {
    fn collect(dir: &Path, out: &mut Vec<(SystemTime, u64, std::path::PathBuf)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.metadata() {
                Ok(m) if m.is_dir() => collect(&e.path(), out),
                Ok(m) => out.push((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path())),
                Err(_) => {}
            }
        }
    }
    let mut files = vec![];
    collect(dir, &mut files);
    files.sort();
    let mut all: u64 = files.iter().map(|f| f.1).sum();
    for (_, size, path) in files {
        if all <= most {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            all -= size;
        }
    }
}

/// At the end of every frame.
pub(crate) fn follow(app: &mut App) {
    // tasks that were there in the last frame and are done now
    let list = app.jobs.list().to_vec();
    let ended = |j: &Job| !list.iter().any(|l| l.same(j));
    if app.keeping.jobs.iter().any(|j| ended(j) && j.seconds() >= LONG && !j.cancelled()) {
        if app.settings.general.job_sound {
            beep();
        }
        if app.settings.general.job_flash && app.ctx.input(|i| i.viewport().focused == Some(false)) {
            app.ctx
                .send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Informational));
        }
    }
    app.keeping.jobs = list;
    let moved = std::mem::replace(&mut app.keeping.playhead, app.playhead) != app.playhead;
    if moved && app.settings.timeline.select_follows && !app.transport.playing() && !app.ed.editing() {
        let (t, seq) = (app.playhead, app.ed.project().seq());
        // the topmost picture, and what belongs to it
        let top = seq.video.iter().rev().find_map(|track| track.at(t)).map(|c| c.id);
        let ids = top.map(|id| qedit_core::edit::linked(seq, &[id])).unwrap_or_default();
        app.sel.clear();
        app.sel.clips.set(ids);
        app.ctx.request_repaint();
    }
}

pub(crate) fn beep() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBeep(kind: u32) -> i32;
    }
    // SAFETY: takes a number and touches no memory of ours
    unsafe {
        MessageBeep(0x40);
    }
}

/// Quits, after asking if something is still being worked on.
pub(crate) fn quit(app: &mut App) {
    let go = |app: &mut App| {
        app.quitting = true;
        app.ctx.send_viewport_cmd(ViewportCommand::Close);
    };
    if app.jobs.list().is_empty() && !app.ui.queue.waits() || !app.settings.general.confirm_quit_jobs {
        return go(app);
    }
    let text =
        "What is still being worked on is stopped, and has to be started again. The export queue is emptied.";
    app.open(Ask::new("Quit while q-edit is still working?", text).button("Quit", move |app| {
        app.jobs.cancel_all();
        go(app);
    }));
}

/// The very last thing before the program ends.
pub(crate) fn close(app: &mut App) {
    crate::panels::queue::close(app);
    let end = Instant::now() + Duration::from_secs(3);
    while app.keeping.writing.load(SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Some(r) = app.keeping.recovery.take().and_then(Arc::into_inner) {
        r.close();
    }
    if app.settings.files.cache_clear_on_exit {
        prune(&paths::cache_dir(), Duration::ZERO);
    }
}

impl App {
    /// Keeps a numbered copy of the project that was just saved.
    pub(crate) fn keep_backup(&mut self, f: &Path) {
        let keep = self.settings.general.backups as usize;
        if keep == 0 || f.starts_with(paths::recovery_dir()) {
            return;
        }
        let f = f.to_owned();
        self.jobs.quietly(
            move |_| Ok(autosave::backup(&f, keep)?),
            |_, r| {
                if let Err(e) = r {
                    log::error!("backup: {e:#}");
                }
            },
        );
    }
}

/// The name suggested for a new project: the pattern of the settings with today's date.
pub(crate) fn new_name(pattern: &str) -> String {
    let clean: String = pattern.chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).collect();
    let name = clean.replace("{date}", &date(crate::files::now()));
    if name.trim().is_empty() { "Untitled".into() } else { name.trim().to_owned() }
}

/// "2026-03-09" for seconds since 1970, in universal time.
pub(crate) fn date(secs: i64) -> String {
    // days to year, month and day, counted in eras of 400 years that begin in March
    let z = secs.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn dates_and_names() {
        assert_eq!((date(0), date(1_709_164_800)), ("1970-01-01".into(), "2024-02-29".into()));
        assert_eq!(new_name("  "), "Untitled");
        assert!(new_name("Clip {date}?").starts_with("Clip 2"));
    }

    #[test]
    fn old_cache_files_go() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        std::fs::write(dir.path().join("a/f"), [0; 7]).unwrap();
        assert_eq!(prune(dir.path(), Duration::from_secs(3600)), 0);
        limit(dir.path(), 7);
        assert!(dir.path().join("a/f").exists());
        limit(dir.path(), 6);
        assert!(!dir.path().join("a/f").exists());
        std::fs::write(dir.path().join("a/f"), [0; 7]).unwrap();
        assert_eq!(prune(dir.path(), Duration::ZERO), 7);
    }

    #[test]
    fn unsaved_work_is_copied_until_it_is_saved() {
        let mut app = testing::app(testing::sample());
        app.settings.files.cache_days = 0;
        let ctx = app.ctx.clone();
        let at = |app: &mut App, t: f64| {
            let input = egui::RawInput { time: Some(t), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| tick(app, ui.ctx()));
            out.textures_delta.clear();
            while app.keeping.writing.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let name = format!("Copy {}", std::process::id());
        let copies = || {
            let all = std::fs::read_dir(paths::recovery_dir()).into_iter().flatten().flatten();
            all.filter(|f| f.path().extension().is_some_and(|e| e == "qedit"))
                .filter(|f| std::fs::read_to_string(f.path()).is_ok_and(|t| t.contains(&name)))
                .count()
        };
        at(&mut app, 0.0);
        app.ed.edit("Rename", |p| p.seq_mut().name = name.clone());
        at(&mut app, 5.0);
        assert_eq!(copies(), 0);
        at(&mut app, 25.0);
        assert_eq!(copies(), 1);
        app.ed.mark_saved();
        at(&mut app, 26.0);
        assert_eq!(copies(), 0);
        app.ed.edit("Rename", |p| p.seq_mut().name = format!("{name} again"));
        at(&mut app, 50.0);
        assert_eq!(copies(), 1);
        close(&mut app);
        assert_eq!(copies(), 0, "q-edit was closed in order");
    }

    #[test]
    fn the_selection_can_follow_the_playhead() {
        let mut app = testing::app(testing::sample());
        app.start = None;
        app.settings.timeline.select_follows = true;
        app.seek(Time::from_secs(1.0));
        follow(&mut app);
        assert!(app.sel.clips.lead().is_some());
    }
}
