//! Keeping work safe around the project file: automatic copies of unsaved work, recovery after a crash, older versions,
//! the picture of a project and noticing that another program changed the file.
use crate::files::{self, probe};
use crate::overlay::Ask;
use crate::{App, Tone, pictures};
use egui::Context;
use qedit_core::autosave::{self, Leftover, Recovery};
use qedit_core::{MediaKind, Project, Source, file};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What [`App`] remembers for it.
#[derive(Default)]
pub struct Safety {
    /// Made with the first automatic copy.
    recovery: Option<Recovery>,
    /// The revision that was last copied, and when (egui's seconds).
    copied: (u64, f64),
    /// The project file as it was last read or written.
    seen: Option<(PathBuf, SystemTime)>,
}

fn changed_at(f: &Path) -> Option<SystemTime> {
    std::fs::metadata(f).and_then(|m| m.modified()).ok()
}

/// Every frame: writes unsaved work aside when it is time, and looks for changes from outside when the window gets
/// the focus back. Asks for no repaint while there is nothing to save.
pub(crate) fn tick(app: &mut App, ctx: &Context) {
    if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
        check_outside(app);
    }
    let every = f64::from(app.settings.general.autosave);
    if !app.persist || every <= 0.0 || app.start.is_some() || app.ed.editing() {
        return;
    }
    if !app.ed.dirty() {
        if let Some(r) = &app.safety.recovery {
            r.clear();
        }
        app.safety.copied = (0, ctx.input(|i| i.time));
        return;
    }
    if app.ed.revision() == app.safety.copied.0 {
        return;
    }
    let now = ctx.input(|i| i.time);
    let due = app.safety.copied.1 + every;
    if now < due {
        ctx.request_repaint_after_secs((due - now) as f32 + 0.05);
        return;
    }
    app.safety.copied = (app.ed.revision(), now);
    write_copy(app);
}

/// Writes the unsaved work aside, now.
fn write_copy(app: &mut App) {
    if app.safety.recovery.is_none() {
        app.safety.recovery = Recovery::new().map_err(|e| log::error!("recovery: {e}")).ok();
    }
    if let Some(r) = &app.safety.recovery
        && let Err(e) = r.write(app.ed.project(), app.file.as_deref())
    {
        log::error!("automatic copy: {e}");
    }
}

/// The window is closing as it should: the automatic copy isn't needed.
pub(crate) fn close(app: &mut App) {
    if let Some(r) = app.safety.recovery.take() {
        r.close();
    }
}

/// The project was read from this file, or there is none.
pub(crate) fn opened(app: &mut App, f: Option<&Path>) {
    app.safety.seen = f.and_then(|f| Some((f.to_owned(), changed_at(f)?)));
    if let Some(r) = &app.safety.recovery {
        r.clear();
    }
}

/// After the project was written: keeps an older version and a picture for the start screen.
pub(crate) fn saved(app: &mut App, f: &Path) {
    opened(app, Some(f));
    let keep = app.settings.general.backups as usize;
    let path = f.to_owned();
    let picture = first_picture(app);
    let ctx = app.ctx.clone();
    app.jobs.quietly(
        move |_| {
            if keep > 0 {
                autosave::backup(&path, keep)?;
            }
            if let Some(p) = picture {
                write_poster(&files::poster(&path), &p)?;
                pictures::forget(&ctx, &files::poster(&path));
            }
            Ok(())
        },
        |_, r: anyhow::Result<()>| {
            if let Err(e) = r {
                log::warn!("backup or picture: {e:#}");
            }
        },
    );
}

/// The picture of the first video or image on the timeline, if the thumbnails have it already.
fn first_picture(app: &App) -> Option<std::sync::Arc<qedit_media::Picture>> {
    let p: &Project = app.ed.project();
    let mut clips: Vec<_> = p.seq().clips().map(|(_, c)| c).collect();
    clips.sort_by_key(|c| c.start);
    clips.iter().find_map(|c| {
        let Source::Media { id, .. } = c.source else { return None };
        let m = p.media(id).filter(|m| !m.offline && m.kind != MediaKind::Audio)?;
        app.art.poster(m)
    })
}

fn write_poster(to: &Path, p: &qedit_media::Picture) -> anyhow::Result<()> {
    let rgba = image::RgbaImage::from_raw(p.width, p.height, p.rgba.clone());
    let Some(rgba) = rgba else { return Ok(()) };
    let rgb = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
    let mut bytes = std::io::Cursor::new(Vec::new());
    rgb.write_to(&mut bytes, image::ImageFormat::Jpeg)?;
    Ok(qedit_core::paths::write_file(to, &bytes.into_inner())?)
}

/// Another program (or another q-edit, or a cloud folder) wrote the project file since we did.
fn check_outside(app: &mut App) {
    let Some((f, then)) = app.safety.seen.clone() else { return };
    let Some(now) = changed_at(&f).filter(|&now| now != then && app.file.as_ref() == Some(&f)) else {
        return;
    };
    app.safety.seen = Some((f.clone(), now));
    let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
    app.open(
        Ask::new(
            format!("{name} was changed outside q-edit"),
            "Reload it to see those changes; what you changed here since saving is then lost. Or keep yours and \
             save over the file later.",
        )
        .button("Reload", move |app| app.load_project(f)),
    );
}

/// Work a crash left behind, offered at the start.
pub(crate) fn offer_recovery(app: &mut App) {
    let Some(l) = autosave::leftovers().into_iter().next() else { return };
    let name = l.project.as_deref().and_then(Path::file_stem).map(|s| s.to_string_lossy().into_owned());
    let when = l.written.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let text = format!(
        "q-edit didn't close properly. Unsaved work on {} from {} was kept.",
        name.as_deref().unwrap_or("a project that was never saved"),
        files::ago(when)
    );
    let other = l.clone();
    app.open(Ask::new("Recover unsaved work?", text).button("Recover", move |app| recover(app, l)).button(
        "Delete it",
        move |app| {
            autosave::discard(&other);
            offer_recovery(app);
        },
    ));
}

fn recover(app: &mut App, l: Leftover) {
    let base = l.project.clone().unwrap_or_else(|| l.file.clone());
    match file::open(&l.file, &probe) {
        Ok((p, _)) => {
            app.set_project(p.clone(), l.project.clone());
            opened(app, l.project.as_deref());
            // so that it counts as not saved
            app.ed.edit("Recover unsaved work", |q| {
                q.new_id();
            });
            write_copy(app);
            autosave::discard(&l);
        }
        Err(e) => {
            log::error!("recovering {}: {e:#}", base.display());
            let text = "The kept copy couldn't be read. It stays where it is.";
            app.toasts.with(Tone::Error, text, "Show", move |_| crate::window::show_in_folder(&l.file));
        }
    }
}
