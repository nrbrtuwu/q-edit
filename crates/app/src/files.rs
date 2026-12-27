//! Projects on the disk: new, open, save, the recent ones; and Windows' own dialogs for choosing files.
use crate::App;
use crate::commands::{Cmd, Sub};
use crate::dialogs::{NewProject, ProjectSettings};
use crate::drag::{self, Drag};
use crate::icons::Icon;
use crate::overlay::Ask;
use crate::settings::Recent;
use crate::widgets::{self as w, MenuItem};
use crate::{pictures, safety, start};
use egui::Ui;
use qedit_core::{Editor, MediaInfo, MediaKind, Project, Time, autosave, file, paths, templates};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// What the names of project files end with.
pub const PROJECT: &str = "qedit";

/// What a media file is; None if it can't be read. Old projects and templates need it.
pub(crate) fn probe(path: &Path) -> Option<(MediaKind, MediaInfo)> {
    qedit_media::probe(path).map_err(|e| log::warn!("{e:#}")).ok()
}

type Opened = (qedit_core::Project, Vec<String>);

/// Makes the sound effects a project uses, if it comes from another PC.
pub(crate) fn with_sounds((mut p, notes): Opened) -> Opened {
    qedit_audio::sounds::restore(&mut p, &qedit_audio::sounds::folder());
    (p, notes)
}

fn is_old(json: &[u8]) -> bool {
    let json = json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json);
    serde_json::from_slice::<serde_json::Value>(json)
        .is_ok_and(|v| v.get("sequences").is_none() && v.get("clips").is_some())
}

/// Seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// "just now", "5 minutes ago", "yesterday", "3 weeks ago"; "" for unknown (0).
pub fn ago(then: i64) -> String {
    let s = now() - then;
    if then == 0 {
        return String::new();
    }
    let some = |n: i64, one: &str, many: &str| if n == 1 { one.into() } else { format!("{n} {many} ago") };
    match s {
        ..60 => "just now".into(),
        60..3600 => some(s / 60, "a minute ago", "minutes"),
        3600..86400 => some(s / 3600, "an hour ago", "hours"),
        86400..604800 => some(s / 86400, "yesterday", "days"),
        604800..2592000 => some(s / 604800, "a week ago", "weeks"),
        2592000..31536000 => some(s / 2592000, "a month ago", "months"),
        _ => some(s / 31536000, "a year ago", "years"),
    }
}

/// The poster of a project, as shown on the start screen. Whoever has a picture of the timeline writes a JPEG of about
/// 480 pixels width here when the project is saved.
pub fn poster(project: &Path) -> PathBuf {
    let name = project.to_string_lossy().to_lowercase();
    let hash =
        name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    paths::cache_dir().join("projects").join(format!("{hash:016x}.jpg"))
}

impl App {
    /// Shows this project instead of the one that is open, which is gone: see [`App::leave`].
    pub fn set_project(&mut self, p: Project, file: Option<PathBuf>) {
        self.pause();
        self.keeping.recovered = None;
        self.opened += 1;
        self.ed = Editor::new(p);
        self.file = file;
        self.start = None;
        self.sel = Default::default();
        self.playhead = Time::ZERO;
        self.playback.other = true;
        self.ui.timeline.forget();
        self.ui.history = Default::default();
    }
    /// Whether there is a project; else the start screen is shown.
    pub fn has_project(&self) -> bool {
        self.start.is_none()
    }
    /// Whether [`App::leave`] would ask something.
    pub fn asks_before_leaving(&self) -> bool {
        self.start.is_none() && self.ed.dirty() && self.settings.general.ask_before_closing
    }
    /// Runs `then` if the open project may go: it asks first when there is something to save.
    pub fn leave(&mut self, then: impl FnOnce(&mut App) + Send + 'static) {
        if !self.asks_before_leaving() {
            return then(self);
        }
        let text = "Without saving, everything since the last time you saved is lost.";
        let then = Arc::new(parking_lot::Mutex::new(Some(then)));
        let other = then.clone();
        let title = format!("Save the changes to {}?", self.name());
        self.open(
            Ask::new(title, text)
                .button("Save", move |app| {
                    app.save(false, move |app| {
                        if let Some(f) = then.lock().take() {
                            f(app);
                        }
                    });
                })
                .button("Don't save", move |app| {
                    if let Some(f) = other.lock().take() {
                        f(app);
                    }
                }),
        );
    }
    /// Saves the project, asking where if it has no file yet or `elsewhere` is set. `then` runs once it is saved.
    pub fn save(&mut self, elsewhere: bool, then: impl FnOnce(&mut App) + Send + 'static) {
        if let Some(f) = self.file.clone().filter(|_| !elsewhere) {
            if self.save_to(&f) {
                then(self);
            }
            return;
        }
        let name = match self.file {
            Some(_) => format!("{}.{PROJECT}", self.name()),
            None => format!("{}.{PROJECT}", crate::keeping::new_name(&self.settings.files.project_name)),
        };
        self.ask_save("project", "Save project", &[("q-edit project", &[PROJECT])], &name, |app, f| {
            if app.save_to(&f) {
                then(app);
            }
        });
    }
    fn save_to(&mut self, f: &Path) -> bool {
        self.ed.end();
        match file::save(self.ed.project(), f) {
            Ok(()) => {
                self.ed.mark_saved();
                self.file = Some(f.to_owned());
                if let Some(l) = self.keeping.recovered.take() {
                    autosave::discard(&l);
                }
                self.remember_project(f);
                self.keep_backup(f);
                pictures::forget(&self.ctx, &poster(f));
                safety::saved(self, f);
                true
            }
            Err(e) => {
                log::error!("saving {}: {e:#}", f.display());
                let text = "The project couldn't be saved here. Is the disk full or the folder protected? Try another \
                            folder.";
                self.toasts.with(crate::Tone::Error, text, "Save as", |app| app.save(true, |_| {}));
                false
            }
        }
    }
    /// Opens a project file; the one that is open may be saved first.
    pub fn open_project(&mut self, f: &Path) {
        let f = f.to_owned();
        self.leave(move |app| app.load_project(f));
    }
    /// Reads the file and shows it, without asking about the one that is open. Projects of older versions are
    /// converted, and saved under a new name so that the old file stays as it was.
    pub(crate) fn load_project(&mut self, f: PathBuf) {
        let path = f.clone();
        self.jobs.quietly(
            move |_| {
                let old = std::fs::read(&path).ok().is_some_and(|b| is_old(&b));
                // a template is copied, so that saving doesn't write into it
                let template = path.starts_with(templates::folder());
                let found = if template {
                    templates::list()
                        .into_iter()
                        .find(|t| path.starts_with(&t.dir))
                        .map_or_else(|| file::open(&path, &probe), |t| templates::load(&t, &probe))
                } else {
                    file::open(&path, &probe)
                };
                // recovered work and templates have no file yet
                let unsaved = old || template || path.starts_with(paths::recovery_dir());
                found.map(|r| (with_sounds(r), old, unsaved))
            },
            move |app, r| match r {
                Ok(((p, notes), old, unsaved)) => {
                    // work that was recovered belongs to its project again as soon as it is saved
                    let left = autosave::leftovers().into_iter().find(|l| l.file == f);
                    let file =
                        if unsaved { left.as_ref().and_then(|l| l.project.clone()) } else { Some(f.clone()) };
                    app.set_project(p, file.clone());
                    safety::opened(app, file.as_deref());
                    if left.is_some() {
                        app.ed.mark_unsaved();
                        app.toasts.info("This is what was open when q-edit stopped. Save it to keep it.");
                    }
                    app.keeping.recovered = left;
                    if !unsaved || old {
                        app.remember_project(&f);
                    }
                    if old {
                        app.toasts.info(
                            "Made with an older q-edit. Saving keeps the old file and makes a new one.",
                        );
                    }
                    for n in notes {
                        app.toasts.warn(n);
                    }
                    if app.ed.project().media.iter().any(|m| m.offline) {
                        app.open(crate::dialogs::Missing);
                    }
                }
                Err(e) => {
                    log::error!("opening: {e:#}");
                    let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let gone = !f.exists();
                    if let Some(b) = autosave::backups(&f).first().cloned().filter(|_| !gone) {
                        let text =
                            format!("The file can't be read. q-edit kept a copy of it {}.", ago(written(&b)));
                        let ask = Ask::new(format!("{name} is damaged"), text);
                        return app.open(ask.button("Open the copy", move |app| app.open_earlier(f, b)));
                    }
                    app.memory.recent.retain(|r| !(gone && r.path == f));
                    app.toasts.error(if gone {
                        format!("{name} isn't there any more. It may have been moved or renamed.")
                    } else {
                        format!("{name} couldn't be opened. It may be damaged or from a newer q-edit.")
                    });
                }
            },
        );
    }
    /// Shows a kept older version of a project; saving puts it in the place of the newer one.
    fn open_earlier(&mut self, project: PathBuf, version: PathBuf) {
        self.jobs.quietly(
            move |_| Ok((with_sounds(file::open(&version, &probe)?).0, project)),
            |app, r| match r {
                Ok((p, project)) => {
                    app.set_project(p, Some(project.clone()));
                    safety::opened(app, Some(&project));
                    app.ed.mark_unsaved();
                    app.toasts.info("This is an earlier version. Save to go on from here.");
                }
                Err(e) => {
                    log::error!("earlier version: {e:#}");
                    app.toasts.error("This version can't be read.");
                }
            },
        );
    }
    /// Opens whatever these are: a project, or media, which the media panel then imports.
    pub fn open_files(&mut self, files: Vec<PathBuf>) {
        let is_project = |f: &PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(PROJECT));
        if let Some(p) = files.iter().find(|f| is_project(f)) {
            return self.open_project(&p.clone());
        }
        if !files.is_empty() {
            if self.start.is_some() {
                return self.begin_with(files);
            }
            self.incoming.extend(files);
        }
    }
    /// A new project made of these files: the first video says how large the picture is, and they are on the timeline.
    pub fn begin_with(&mut self, files: Vec<PathBuf>) {
        let form = crate::dialogs::FrameForm::new(&self.memory, self.settings.editing.first_sets_fps);
        self.set_project(form.project(), None);
        self.ui.media.begin = true;
        self.incoming = files;
    }
    fn remember_project(&mut self, f: &Path) {
        let recent = &mut self.memory.recent;
        recent.retain(|r| r.path != f);
        recent.insert(0, Recent { path: f.to_owned(), opened: now() });
        recent.truncate(self.settings.general.recent_count.clamp(1, 100) as usize);
    }
    /// Back to the start screen.
    pub fn close_project(&mut self) {
        self.leave(|app| {
            let s = start::State::new(&app.memory, app.settings.editing.first_sets_fps);
            app.set_project(s.form.project(), None);
            app.start = Some(s);
        });
    }

    fn file_dialog(&self, purpose: &str, title: &str, kinds: &[(&str, &[&str])]) -> rfd::FileDialog {
        let mut d = rfd::FileDialog::new().set_title(title);
        for (name, ends) in kinds {
            d = d.add_filter(*name, ends);
        }
        let usual = match purpose {
            "import" => self.settings.files.import_folder.clone(),
            "project" => self.settings.files.project_folder.clone(),
            "export" => self.settings.files.export_folder.clone(),
            _ => None,
        };
        let beside = || self.file.as_ref().and_then(|f| f.parent()).map(Path::to_owned);
        if let Some(dir) = usual.or_else(|| self.memory.folders.get(purpose).cloned()).or_else(beside) {
            d = d.set_directory(dir);
        }
        if let Some(h) = &self.hwnd {
            d = d.set_parent(h);
        }
        d
    }
    fn choose<T: Send + 'static>(
        &mut self,
        purpose: &str,
        ask: impl FnOnce() -> Option<(PathBuf, T)> + Send + 'static,
        then: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        let purpose = purpose.to_owned();
        self.jobs.quietly(
            move |_| Ok(ask()),
            move |app, r| {
                if let Ok(Some((path, chosen))) = r {
                    let dir = if path.is_dir() { Some(path) } else { path.parent().map(Path::to_owned) };
                    app.memory.folders.extend(dir.map(|d| (purpose, d)));
                    then(app, chosen);
                }
            },
        );
    }
    /// Lets people choose files to open, in Windows' own dialog; `then` gets them, unless they press Cancel. `purpose`
    /// is a word of yours under which the folder is remembered; `kinds` are names with file endings.
    pub fn ask_open(
        &mut self,
        purpose: &str,
        title: &str,
        kinds: &[(&str, &[&str])],
        then: impl FnOnce(&mut App, Vec<PathBuf>) + Send + 'static,
    ) {
        let d = self.file_dialog(purpose, title, kinds);
        let ask = || d.pick_files().and_then(|f| Some((f.first()?.clone(), f)));
        self.choose(purpose, ask, then);
    }
    /// The same for one file to write; `name` is suggested.
    pub fn ask_save(
        &mut self,
        purpose: &str,
        title: &str,
        kinds: &[(&str, &[&str])],
        name: &str,
        then: impl FnOnce(&mut App, PathBuf) + Send + 'static,
    ) {
        let d = self.file_dialog(purpose, title, kinds).set_file_name(name);
        self.choose(purpose, || d.save_file().map(|f| (f.clone(), f)), then);
    }
    /// The same for a folder.
    pub fn ask_folder(
        &mut self,
        purpose: &str,
        title: &str,
        then: impl FnOnce(&mut App, PathBuf) + Send + 'static,
    ) {
        let d = self.file_dialog(purpose, title, &[]);
        self.choose(purpose, || d.pick_folder().map(|f| (f.clone(), f)), then);
    }
}

/// Files from Explorer that no panel wanted: projects are opened, media is imported.
pub(crate) fn take_dropped(app: &mut App, ui: &Ui) {
    let all = ui.max_rect();
    if let Some(d) = drag::over(ui, all)
        && matches!(*d, Drag::Files(_))
        && let Some(Drag::Files(files)) = drag::dropped(ui, all)
    {
        app.open_files(files);
    }
}

pub(crate) const RECENT_MENU: Sub = Sub {
    menu: "File/Open recent",
    at: 111,
    show: |app, ui| {
        let list = app.memory.recent.clone();
        if list.is_empty() {
            MenuItem::new("No recent projects").enabled(false).show(ui);
            return;
        }
        for r in &list {
            let name = r.path.file_stem().unwrap_or_default().to_string_lossy();
            let item = MenuItem::new(&name).show(ui);
            if item.hovered() {
                w::hint(ui.ctx(), r.path.to_string_lossy());
            }
            if item.clicked() {
                app.open_project(&r.path);
            }
        }
        w::menu_line(ui);
        if MenuItem::new("Clear list").show(ui).clicked() {
            app.memory.recent.clear();
        }
    },
};

/// "today at 14:05"-like names would need the time zone; how long ago says it as well.
fn written(f: &Path) -> i64 {
    let t = std::fs::metadata(f).and_then(|m| m.modified()).ok();
    t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

pub(crate) const EARLIER_MENU: Sub = Sub {
    menu: "File/Earlier versions",
    at: 215,
    show: |app, ui| {
        // the newest one is the file itself
        let file = app.file.clone().filter(|_| app.has_project());
        let list = file.as_ref().map(|f| autosave::backups(f)).unwrap_or_default();
        if list.len() < 2 {
            MenuItem::new("None yet: every save keeps one").enabled(false).show(ui);
            return;
        }
        for b in &list[1..] {
            if MenuItem::new(&ago(written(b))).show(ui).clicked()
                && let Some(f) = file.clone()
            {
                let b = b.clone();
                app.leave(move |app| app.open_earlier(f, b));
            }
        }
    },
};

fn is_open(app: &App) -> bool {
    app.start.is_none()
}

pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "new",
        name: "New project…",
        menu: "File",
        at: 100,
        icon: Some(Icon::NewFile),
        keys: &["Ctrl+N"],
        typing: true,
        run: |app| {
            let d = NewProject::new(&app.memory, app.settings.editing.first_sets_fps);
            app.open(d);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "new-from-files",
        name: "New project from files…",
        help: "The first video sets the size of the picture, and everything is put on the timeline.",
        menu: "File",
        at: 101,
        icon: Some(Icon::Film),
        run: |app| {
            crate::panels::media::import::ask_files(app, "Start with these files", |app, files| {
                app.leave(move |app| app.begin_with(files));
            });
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "open",
        name: "Open…",
        menu: "File",
        at: 110,
        icon: Some(Icon::Open),
        keys: &["Ctrl+O"],
        typing: true,
        run: |app| {
            app.ask_open("project", "Open project", &[("q-edit project", &[PROJECT])], |app, f| {
                app.open_files(f)
            });
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "close",
        name: "Close project",
        menu: "File",
        at: 120,
        icon: Some(Icon::Home),
        keys: &["Ctrl+W"],
        help: "Goes back to the start screen.",
        on: is_open,
        run: |app| app.close_project(),
        ..Cmd::NEW
    },
    Cmd {
        id: "save",
        name: "Save",
        menu: "File",
        at: 200,
        icon: Some(Icon::Save),
        keys: &["Ctrl+S"],
        typing: true,
        on: is_open,
        run: |app| app.save(false, |app| app.toasts.good("Saved")),
        ..Cmd::NEW
    },
    Cmd {
        id: "save-as",
        name: "Save as…",
        menu: "File",
        at: 201,
        icon: Some(Icon::SaveAs),
        keys: &["Ctrl+Shift+S"],
        typing: true,
        on: is_open,
        run: |app| app.save(true, |app| app.toasts.good("Saved")),
        ..Cmd::NEW
    },
    Cmd {
        id: "project-settings",
        name: "Project settings…",
        help: "Size of the picture, frame rate and background.",
        menu: "File",
        at: 400,
        icon: Some(Icon::Sliders),
        on: is_open,
        run: |app| {
            let d = ProjectSettings::new(app.ed.project());
            app.open(d);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "find-missing",
        name: "Find missing files…",
        menu: "File/Media files",
        at: 340,
        icon: Some(Icon::Search),
        on: |app| app.start.is_none() && app.ed.project().media.iter().any(|m| m.offline),
        run: |app| app.open(crate::dialogs::Missing),
        ..Cmd::NEW
    },
    Cmd {
        id: "collect-files",
        name: "Collect files…",
        help: "Copies the project and every file it uses into one folder.",
        menu: "File/Media files",
        at: 341,
        on: |app| app.start.is_none() && !app.ed.project().media.is_empty(),
        run: crate::dialogs::collect_files,
        ..Cmd::NEW
    },
    Cmd {
        id: "clean-up",
        name: "Remove unused media…",
        menu: "File/Media files",
        at: 342,
        icon: Some(Icon::Trash),
        on: |app| app.start.is_none() && !app.ed.project().media.is_empty(),
        run: crate::dialogs::clean_up,
        ..Cmd::NEW
    },
    Cmd {
        id: "template-save",
        name: "Save as template…",
        help: "Keeps logos, titles and music to start other projects with.",
        menu: "File",
        at: 420,
        on: is_open,
        run: |app| {
            let d = crate::dialogs::SaveTemplate::new(app);
            app.open(d);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "templates",
        name: "Templates…",
        help: "Starts a project from a template.",
        menu: "File",
        at: 421,
        run: |app| app.open(crate::dialogs::Templates::new()),
        ..Cmd::NEW
    },
    Cmd {
        id: "quit",
        name: "Quit",
        menu: "File",
        at: 900,
        icon: Some(Icon::Close),
        keys: &["Ctrl+Q"],
        typing: true,
        run: |app| {
            app.leave(crate::keeping::quit);
        },
        ..Cmd::NEW
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn projects_are_saved_and_opened() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("Árvíztűrő film.qedit");
        let mut app = testing::app(testing::sample());
        app.ed.edit("Rename", |p| p.seq_mut().name = "Main".into());
        assert!(app.ed.dirty());
        assert!(app.save_to(&f) && !app.ed.dirty());
        assert_eq!((app.name(), app.memory.recent.len()), ("Árvíztűrő film".to_string(), 1));
        let (p, _) = file::open(&f, &probe).unwrap();
        assert_eq!(p.seq().name, "Main");
        std::fs::write(&f, "{}").unwrap();
        assert!(file::open(&f, &probe).is_err());
    }

    #[test]
    fn recovered_work_is_offered_until_it_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("film.qedit");
        let left = autosave::Recovery::new().unwrap();
        let mut p = testing::sample();
        p.seq_mut().name = "Recovered".into();
        left.write(&p, Some(&project)).unwrap();
        drop(left); // as after a crash
        let find = || autosave::leftovers().into_iter().find(|l| l.project.as_ref() == Some(&project));
        let file = find().unwrap().file;
        let mut s = testing::Stage::new(move |app| app.open_project(&file));
        for _ in 0..400 {
            if s.app().start.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            s.run();
        }
        let app = s.app();
        assert_eq!((app.ed.project().seq().name.as_str(), app.ed.dirty()), ("Recovered", true));
        assert_eq!(app.file.as_ref(), Some(&project));
        assert!(find().is_some(), "it isn't saved yet");
        assert!(app.run("save") && !app.ed.dirty() && project.exists());
        assert!(find().is_none(), "it is offered again");
    }

    #[test]
    fn a_damaged_project_has_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("film.qedit");
        let wait = |s: &mut testing::Stage, f: &dyn Fn(&App) -> bool| {
            for _ in 0..400 {
                if f(s.app()) {
                    return s.run();
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                s.run();
            }
            panic!("waited too long");
        };
        let mut s = testing::Stage::new(|app| app.set_project(testing::sample(), None));
        for name in ["One", "Two"] {
            s.app().ed.edit("Rename", |p| p.seq_mut().name = name.into());
            assert!(s.app().save_to(&f));
        }
        assert_eq!(autosave::backups(&f).len(), 2, "the copy is there as soon as it is saved");
        // half of the file is lost
        let data = std::fs::read(&f).unwrap();
        std::fs::write(&f, &data[..data.len() / 2]).unwrap();
        s.app().close_project();
        s.app().open_project(&f);
        for _ in 0..200 {
            if s.has("Open the copy") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            s.run();
        }
        s.click("Open the copy");
        wait(&mut s, &|app| app.has_project());
        assert_eq!(s.app().ed.project().seq().name, "Two");
        assert!(s.app().ed.dirty() && s.app().file.as_ref() == Some(&f));
        for b in autosave::backups(&f) {
            std::fs::remove_file(b).unwrap();
        }
    }

    #[test]
    fn what_cannot_be_saved_is_still_there() {
        let mut app = testing::app(testing::sample());
        app.ed.edit("Rename", |p| p.seq_mut().name = "Main".into());
        let dir = tempfile::tempdir().unwrap();
        // a file is in the way of the folder
        std::fs::write(dir.path().join("x"), "").unwrap();
        assert!(!app.save_to(&dir.path().join("x/film.qedit")));
        assert!(app.ed.dirty() && app.file.is_none());
        // the longest name Windows allows
        let long = dir.path().join(format!("{}.qedit", "ő".repeat(249)));
        assert!(app.save_to(&long) && !app.ed.dirty());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        let mut s = testing::Stage::new(move |app| app.set_project(testing::sample(), Some(long)));
        s.run();
    }

    #[test]
    fn missing_files_stay_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("film.qedit");
        let mut p = testing::sample();
        for m in &mut p.media {
            m.path = dir.path().join("gone").join(m.path.file_name().unwrap());
        }
        file::save(&p, &f).unwrap();
        let (mut back, notes) = file::open(&f, &probe).unwrap();
        assert!(back.media.iter().all(|m| m.offline) && !notes.is_empty());
        assert_eq!(back.seq().clips().count(), p.seq().clips().count());
        // the files turn up in another folder
        let found = dir.path().join("found/deeper");
        std::fs::create_dir_all(&found).unwrap();
        for m in &p.media[..2] {
            std::fs::write(found.join(m.path.file_name().unwrap()), "x").unwrap();
        }
        assert_eq!(file::find_missing(&mut back, &dir.path().join("found")), 2);
        assert_eq!(back.media.iter().filter(|m| m.offline).count(), p.media.len() - 2);
    }

    #[test]
    fn times_are_told_in_words() {
        let t = now();
        assert_eq!(ago(t - 5), "just now");
        assert_eq!(ago(t - 300), "5 minutes ago");
        assert_eq!(ago(t - 90000), "yesterday");
        assert_eq!(ago(t - 86400 * 15), "2 weeks ago");
        assert_eq!(ago(0), "");
    }
}

#[cfg(test)]
mod old_projects {
    use super::*;

    /// A project written by version 2, if `QEDIT_OLD_PROJECT` names one.
    #[test]
    fn a_real_old_project_opens() {
        let Some(f) = std::env::var_os("QEDIT_OLD_PROJECT") else { return };
        let f = PathBuf::from(f);
        assert!(is_old(&std::fs::read(&f).unwrap()));
        let (p, notes) = file::open(&f, &probe).unwrap();
        assert!(p.seq().clips().count() > 3 && p.media.iter().all(|m| !m.offline), "{notes:?}");
    }
}
