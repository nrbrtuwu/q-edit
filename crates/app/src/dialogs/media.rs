//! Dialogs about the project's files: properties, missing files, collecting, cleaning up and templates.
use crate::files::{self, probe};
use crate::icons::Icon;
use crate::overlay::{Ask, Dialog, buttons};
use crate::panels::media::{remove, uses};
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn};
use crate::{App, safety};
use anyhow::Context as _;
use egui::Ui;
use qedit_core::templates::{self, Template};
use qedit_core::{ClipId, MediaId, Project, Time, file};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// What is known about one file.
pub struct Properties(pub MediaId);

impl Dialog for Properties {
    fn title(&self) -> Cow<'static, str> {
        "Properties".into()
    }
    fn width(&self) -> f32 {
        480.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let p = app.ed.project().clone();
        let Some(m) = p.media(self.0) else { return false };
        let i = &m.info;
        let joined =
            |parts: &[String]| parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(", ");
        let channels = |n: u32| match n {
            1 => "mono".to_owned(),
            2 => "stereo".to_owned(),
            n => format!("{n} channels"),
        };
        let sound = i.audio.iter().map(|a| {
            joined(&[a.codec.clone(), channels(a.channels), format!("{} kHz", a.rate as f64 / 1000.0)])
        });
        let sound: Vec<String> = sound.collect();
        let size = format!("{:.1} MB", i.bytes as f64 / 1e6);
        let picture = (i.width > 0)
            .then(|| joined(&[format!("{} × {}", i.width, i.height), i.codec.clone(), i.pix_fmt.clone()]));
        let fps = i.fps.map(|f| format!("{} fps{}", f.label(), if i.vfr { ", varies" } else { "" }));
        for (label, value) in [
            ("Name", Some(m.name.clone())),
            ("File", Some(m.path.to_string_lossy().into_owned())),
            ("Length", (i.dur.0 > 0).then(|| format!("{:.2} s", i.dur.secs()))),
            ("Picture", picture),
            ("Frame rate", fps),
            ("Sound", (!sound.is_empty()).then(|| sound.join(", "))),
            ("Size on disk", (i.bytes > 0).then_some(size)),
            ("Used", Some(format!("{} times", uses(&p, m.id)))),
            ("Proxy", m.proxy.as_ref().map(|f| f.to_string_lossy().into_owned())),
        ] {
            if let Some(v) = value {
                w::row(ui, label, |ui| ui.add(egui::Label::new(v).wrap()));
            }
        }
        buttons(ui, "Close", true, &[]).is_none()
    }
}

/// The files that can't be found, and ways to find them.
pub struct Missing;

/// Looks in `folder` for everything that is missing.
fn search(app: &mut App, folder: PathBuf) {
    let mut copy = Project::clone(app.ed.project());
    let project = app.opened;
    app.jobs.start(
        "Looking for missing files",
        move |_| {
            file::find_missing(&mut copy, &folder);
            Ok(copy)
        },
        move |app, r: anyhow::Result<Project>| {
            let Ok(found) = r else { return };
            let found: Vec<(MediaId, PathBuf)> = found
                .media
                .iter()
                .filter(|m| !m.offline && app.ed.project().media(m.id).is_some_and(|o| o.offline))
                .map(|m| (m.id, m.path.clone()))
                .collect();
            if app.opened != project {
                return;
            }
            if found.is_empty() {
                app.toasts.info("None of the missing files are in that folder.");
                return;
            }
            app.toasts.good(format!("Found {} of the missing files.", found.len()));
            app.ed.edit("Find missing files", |p| {
                for (id, path) in found {
                    file::relink(p, id, &path);
                }
            });
        },
    );
}

impl Dialog for Missing {
    fn title(&self) -> Cow<'static, str> {
        "Missing files".into()
    }
    fn width(&self) -> f32 {
        560.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let p = app.ed.project().clone();
        let missing: Vec<_> = p.media.iter().filter(|m| m.offline).collect();
        if missing.is_empty() {
            w::note(ui, "Every file is where it should be.");
            return buttons(ui, "Close", true, &[]).is_none();
        }
        w::note(ui, "Find one, and the others in the same folder are found with it.");
        let row = theme(ui).row * 2.0;
        egui::ScrollArea::vertical().max_height(row * 6.0).show_rows(ui, row, missing.len(), |ui, range| {
            for m in &missing[range] {
                ui.horizontal(|ui| {
                    if Btn::new("Find…").small().show(ui).clicked() {
                        let id = m.id;
                        app.ask_open("relink", "Find the file", &[("Every file", &["*"])], move |app, f| {
                            let Some(f) = f.first() else { return };
                            app.ed.edit("Find missing file", |p| file::relink(p, id, f));
                            if let Some(dir) = f.parent() {
                                search(app, dir.to_owned());
                            }
                        });
                    }
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(&m.name).truncate());
                        let path = egui::RichText::new(m.path.to_string_lossy()).font(theme::small());
                        ui.add(egui::Label::new(path.color(theme(ui).dim)).truncate());
                    });
                });
            }
        });
        match buttons(ui, "Search a folder…", true, &["Skip"]) {
            Some(0) => {
                app.ask_folder("relink", "Search for the missing files", search);
                true
            }
            r => r.is_none(),
        }
    }
}

/// Copies the project and every file it uses into one folder.
fn collect(p: &Project, folder: &Path, name: &str, job: &crate::jobs::Job) -> anyhow::Result<usize> {
    let media = folder.join("media");
    std::fs::create_dir_all(&media).context("making the folder")?;
    let mut p = p.clone();
    let total = p.media.len().max(1);
    let mut copied = 0;
    for (i, m) in p.media.iter_mut().enumerate() {
        anyhow::ensure!(!job.cancelled(), "cancelled");
        job.progress(i as f32 / total as f32);
        if m.offline || !m.path.is_file() {
            continue;
        }
        let file = m.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let size = m.path.metadata()?.len();
        // two different files of the same name get numbers; a copy made before is kept
        let to = (1..)
            .map(|n| media.join(if n == 1 { file.clone() } else { format!("{n} {file}") }))
            .find(|to| to.metadata().map_or(true, |d| d.len() == size))
            .context("no free name")?;
        if !to.is_file() {
            std::fs::copy(&m.path, &to).with_context(|| format!("copying {file}"))?;
        }
        m.path = to;
        m.proxy = None;
        copied += 1;
    }
    file::save(&p, &folder.join(format!("{name}.{}", files::PROJECT)))?;
    Ok(copied)
}

/// Asks where, then collects in the background.
pub fn collect_files(app: &mut App) {
    app.ask_folder("collect", "Copy the project and its files into a folder", |app, folder| {
        let (p, name) = (app.ed.project().clone(), app.name());
        let folder = folder.join(&name);
        app.jobs.start(
            "Collecting files",
            {
                let folder = folder.clone();
                move |job| collect(&p, &folder, &name, job)
            },
            move |app, r| match r {
                Ok(n) => {
                    app.toasts.with(crate::Tone::Good, format!("Copied {n} files."), "Show", move |_| {
                        crate::window::open_folder(&folder)
                    })
                }
                Err(e) => {
                    log::error!("collecting: {e:#}");
                    app.toasts.error("Not everything could be copied. Is there enough space on the disk?");
                }
            },
        );
    });
}

/// Takes the media no clip uses out of the project.
pub fn clean_up(app: &mut App) {
    let p = app.ed.project();
    let unused: Vec<MediaId> = p.media.iter().map(|m| m.id).filter(|&id| uses(p, id) == 0).collect();
    if unused.is_empty() {
        app.toasts.info("Every file in the project is used.");
        return;
    }
    let text =
        format!("{} files that no timeline uses leave the project. They stay on your disk.", unused.len());
    app.open(Ask::new("Remove unused media?", text).button("Remove", move |app| {
        app.ed.edit("Remove unused media", |p| remove(p, &unused));
    }));
}

/// The clips a new template keeps unless told otherwise: everything above the bottom picture and sound.
fn extras(p: &Project) -> Vec<ClipId> {
    p.seq()
        .all_tracks()
        .filter(|(r, _)| r.index > 0)
        .flat_map(|(_, t)| t.clips.iter().map(|c| c.id))
        .collect()
}

/// Name and clips of a new template.
pub struct SaveTemplate {
    name: String,
    selected: bool,
    stretch: bool,
}

impl SaveTemplate {
    pub fn new(app: &App) -> SaveTemplate {
        SaveTemplate { name: app.name(), selected: !app.sel.clips.is_empty(), stretch: true }
    }
}

/// A small PNG of only these clips, in the middle of the first one that can be seen.
fn preview(p: &Project, clips: &[ClipId]) -> anyhow::Result<Vec<u8>> {
    let mut p = p.clone();
    for (_, t) in p.seq_mut().all_tracks_mut() {
        t.clips.retain(|c| clips.contains(&c.id));
    }
    let seq = p.seq();
    let first = seq.video.iter().flat_map(|t| &t.clips).min_by_key(|c| c.start).context("nothing to see")?;
    let size = qedit_engine::export::Size::Short(270);
    let frame = qedit_engine::export::Settings { size, ..Default::default() }.frame(seq, first.dur);
    let t = seq.fps.floor(first.start + Time(first.dur.0 / 2));
    let shot = qedit_engine::export::still(&p, seq.id, t, &frame, false)?;
    let shot =
        image::RgbaImage::from_raw(shot.width, shot.height, shot.rgba.to_vec()).context("no picture")?;
    let mut png = std::io::Cursor::new(vec![]);
    shot.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(png.into_inner())
}

impl Dialog for SaveTemplate {
    fn title(&self) -> Cow<'static, str> {
        "Save as template".into()
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        w::row(ui, "Name", |ui| w::text_field(ui, &mut self.name, "Name of the template"));
        if !app.sel.clips.is_empty() {
            w::check(ui, &mut self.selected, "Keep the selected clips only");
        }
        if !self.selected {
            w::note(ui, "Keeps what is above the first video and sound track: logos, titles, music.");
        }
        w::check(ui, &mut self.stretch, "Stretch them to the length of the video");
        let clips: Vec<ClipId> =
            if self.selected { app.sel.clips.iter().collect() } else { extras(app.ed.project()) };
        if clips.is_empty() {
            w::note(ui, "Select the clips to keep, or put some on a second track.");
        }
        let valid = !self.name.trim().is_empty() && !clips.is_empty();
        match buttons(ui, "Save", valid, &["Cancel"]) {
            Some(0) => {
                let (p, name, stretch) = (app.ed.project().clone(), self.name.clone(), self.stretch);
                app.jobs.start(
                    "Saving the template",
                    move |_| {
                        let picture = preview(&p, &clips);
                        if let Err(e) = &picture {
                            log::warn!("picture of the template: {e:#}");
                        }
                        templates::save(&p, &clips, &name, stretch, picture.ok().as_deref())
                    },
                    |app, r| match r {
                        Ok(t) => app.toasts.good(format!("Template {} saved", t.name)),
                        Err(e) => app.toasts.error(e.to_string()),
                    },
                );
                false
            }
            r => r.is_none(),
        }
    }
}

/// The saved templates: start a project from one, or delete it.
pub struct Templates(Vec<Template>);

impl Templates {
    pub fn new() -> Templates {
        Templates(templates::list())
    }
}

impl Default for Templates {
    fn default() -> Templates {
        Templates::new()
    }
}

/// A new, unsaved project made of a template.
fn use_template(app: &mut App, t: Template) {
    app.leave(move |app| {
        app.jobs.quietly(
            move |_| templates::load(&t, &probe),
            |app, r| match r {
                Ok((p, notes)) => {
                    app.set_project(p, None);
                    safety::opened(app, None);
                    notes.into_iter().for_each(|n| app.toasts.warn(n));
                }
                Err(e) => app.toasts.error(e.to_string()),
            },
        );
    });
}

impl Dialog for Templates {
    fn title(&self) -> Cow<'static, str> {
        "Templates".into()
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let mut open = true;
        if self.0.is_empty() {
            w::note(
                ui,
                "No templates yet. Build a timeline with your logo, titles and music, then File > Save as \
                         template.",
            );
        }
        let mut gone = None;
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (i, t) in self.0.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(96.0, 54.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, theme::RADIUS, theme(ui).window);
                    match t.preview.as_ref().and_then(|f| crate::pictures::file(ui.ctx(), f)) {
                        Some(tex) => {
                            crate::pictures::fit(ui.painter(), &tex, r, theme::RADIUS);
                        }
                        None => w::icon_at(
                            ui.painter(),
                            Icon::Film,
                            r.shrink2(egui::vec2(38.0, 17.0)),
                            theme(ui).faint,
                        ),
                    }
                    ui.label(&t.name);
                    w::right(ui, |ui| {
                        if w::icon_button(ui, Icon::Trash, &format!("Delete {}", t.name)) {
                            gone = Some(i);
                        }
                        if Btn::new("Use").show(ui).clicked() {
                            use_template(app, t.clone());
                            open = false;
                        }
                    });
                });
            }
        });
        if let Some(i) = gone {
            let t = self.0.remove(i);
            let text = "The folder with its copies of the files is deleted. This can't be undone.";
            app.open(Ask::new(format!("Delete the template {}?", t.name), text).button(
                "Delete",
                move |app| {
                    if let Err(e) = templates::delete(&t) {
                        app.toasts.error(e.to_string());
                    }
                    app.open(Templates::new());
                },
            ));
            open = false;
        }
        buttons(ui, "Close", true, &[]).is_none() && open
    }
}
