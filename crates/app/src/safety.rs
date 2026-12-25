//! Around the project file: its picture for the start screen, and noticing that another program changed it.
use crate::files;
use crate::overlay::Ask;
use crate::{App, pictures};
use egui::Context;
use qedit_core::{MediaKind, Project, Source};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What [`App`] remembers for it.
#[derive(Default)]
pub struct Safety {
    /// The project file as it was last read or written.
    seen: Option<(PathBuf, SystemTime)>,
}

fn changed_at(f: &Path) -> Option<SystemTime> {
    std::fs::metadata(f).and_then(|m| m.modified()).ok()
}

/// Every frame: looks for changes from outside when the window gets the focus back.
pub(crate) fn tick(app: &mut App, ctx: &Context) {
    if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
        check_outside(app);
    }
}

/// The project was read from this file, or there is none.
pub(crate) fn opened(app: &mut App, f: Option<&Path>) {
    app.safety.seen = f.and_then(|f| Some((f.to_owned(), changed_at(f)?)));
}

/// After the project was written: keeps a picture for the start screen.
pub(crate) fn saved(app: &mut App, f: &Path) {
    opened(app, Some(f));
    let Some(picture) = first_picture(app) else { return };
    let path = f.to_owned();
    let ctx = app.ctx.clone();
    app.jobs.quietly(
        move |_| {
            write_poster(&files::poster(&path), &picture)?;
            pictures::forget(&ctx, &files::poster(&path));
            Ok(())
        },
        |_, r: anyhow::Result<()>| {
            if let Err(e) = r {
                log::warn!("project picture: {e:#}");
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
