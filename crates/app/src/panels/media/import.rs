//! Bringing files into the project: probed in the background, folders become bins.
use crate::files::probe;
use crate::drag::Part;
use crate::panels::timeline;
use crate::{App, files};
use qedit_core::edit::{self, Place};
use qedit_core::{Bin, BinId, ClipId, Label, Media, MediaId, MediaInfo, MediaKind, Project, Time};
use std::path::{Path, PathBuf};

/// A file to read, and the folders it came in, outermost first.
type Wanted = (PathBuf, Vec<String>);
type Found = (PathBuf, Vec<String>, Option<(MediaKind, MediaInfo)>);

/// Files and folders as the media files in them.
fn expand(path: &Path, folders: &mut Vec<String>, out: &mut Vec<Wanted>) {
    if !path.is_dir() {
        return out.push((path.to_owned(), folders.clone()));
    }
    folders.push(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
    let mut inside: Vec<PathBuf> =
        std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.path()).collect();
    inside.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    for f in inside {
        if (f.is_dir() && folders.len() < 8) || qedit_media::is_media(&f) {
            expand(&f, folders, out);
        }
    }
    folders.pop();
}

/// The bin with this name in `parent`, made if there is none.
pub(crate) fn bin(p: &mut Project, parent: Option<BinId>, name: &str) -> BinId {
    if let Some(b) = p.bins.iter().find(|b| b.parent == parent && b.name == name) {
        return b.id;
    }
    let id = BinId(p.new_id());
    p.bins.push(Bin { id, name: name.into(), parent });
    id
}

/// Adds what was read; what the project has already stays as it is.
fn add(p: &mut Project, found: Vec<Found>, into: Option<BinId>) -> Vec<MediaId> {
    let mut ids = vec![];
    for (path, folders, media) in found {
        let Some((kind, info)) = media else { continue };
        if let Some(m) = p.media.iter().find(|m| m.path == path) {
            ids.push(m.id);
            continue;
        }
        let into = folders.iter().fold(into, |at, name| Some(bin(p, at, name)));
        let id = MediaId(p.new_id());
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        p.media.push(Media {
            id,
            path,
            rel: None,
            name,
            kind,
            info,
            bin: into,
            label: Label::None,
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        });
        ids.push(id);
    }
    ids
}

/// Reads these files and folders and adds them to the media, in `into`. Project files among them are opened instead.
pub fn import(app: &mut App, paths: Vec<PathBuf>, into: Option<BinId>) {
    if paths.iter().any(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(files::PROJECT))) {
        return app.open_files(paths);
    }
    let paths = crate::panels::captions::take_subtitles(app, paths);
    let waiting = app.ui.media.pending.clone();
    let paths: Vec<PathBuf> = paths.into_iter().filter(|p| !waiting.contains(p)).collect();
    if paths.is_empty() {
        return;
    }
    app.ui.media.pending.extend(paths.iter().cloned());
    let asked = paths.clone();
    let remote = app.remote();
    // reading must not land in a project that was opened meanwhile
    let project = app.opened;
    app.jobs.start(
        "Reading media",
        move |job| {
            let mut all = vec![];
            paths.iter().for_each(|p| expand(p, &mut vec![], &mut all));
            let total = all.len();
            let mut found = vec![];
            for (i, (path, folders)) in all.into_iter().enumerate() {
                if job.cancelled() {
                    break;
                }
                job.progress(i as f32 / total as f32);
                let media = probe(&path);
                found.push((path, folders, media));
                remote.repaint();
            }
            Ok(found)
        },
        move |app, r: anyhow::Result<Vec<Found>>| {
            app.ui.media.pending.retain(|p| !asked.contains(p));
            let Ok(found) = r else { return };
            if app.opened != project {
                return;
            }
            let bad = found.iter().filter(|f| f.2.is_none()).count();
            if bad > 0 {
                app.toasts.warn(match bad {
                    1 => "One file couldn't be read. Is it a video, picture or sound?".to_string(),
                    n => format!("{n} files couldn't be read. Are they videos, pictures or sound?"),
                });
            } else if found.is_empty() {
                app.toasts.info("There is no video, picture or sound in there.");
            }
            let new = found
                .iter()
                .any(|f| f.2.is_some() && !app.ed.project().media.iter().any(|m| m.path == f.0));
            let begin = std::mem::take(&mut app.ui.media.begin);
            if new {
                let video = found.iter().filter_map(|f| f.2.as_ref()).find(|m| m.0 == MediaKind::Video);
                let size = video.map(|m| (m.1.width / 2 * 2, m.1.height / 2 * 2)).filter(|_| begin);
                let ids = app.ed.edit("Import media", |p| {
                    if let Some((w, h)) = size {
                        edit::set_frame(p, w, h);
                    }
                    add(p, found, into)
                });
                if begin {
                    on_timeline(app, &ids);
                }
                app.sel.media.set(ids.clone());
                super::proxies_for_large(app, &ids);
            }
        },
    );
}

/// Shows another file in the selected clips, which keep their place and settings.
pub fn replace_file(app: &mut App) {
    let clips: Vec<ClipId> = app.sel.clips.iter().collect();
    ask_files(app, "Replace with this file", move |app, files| {
        let Some(path) = files.into_iter().next() else { return };
        let project = app.opened;
        app.jobs.start(
            "Reading media",
            move |_| Ok((probe(&path), path)),
            move |app, r: anyhow::Result<_>| {
                let Ok((media, path)) = r else { return };
                if app.opened != project {
                    return;
                }
                if media.is_none() {
                    return app.toasts.warn("This file couldn't be read. Is it a video, picture or sound?");
                }
                replace_with(app, &clips, (path, vec![], media));
            },
        );
    });
}

fn replace_with(app: &mut App, clips: &[ClipId], file: Found) {
    let into = app.ui.media.bin;
    app.ed.edit("Replace file", |p| {
        if let Some(&id) = add(p, vec![file], into).first() {
            edit::replace_media(p, clips, id);
        }
    });
}

/// Pictures one after another, sound beside them from the start.
fn on_timeline(app: &mut App, ids: &[MediaId]) {
    let kind = |id: &MediaId| app.ed.project().media(*id).map(|m| m.kind);
    let (sound, seen): (Vec<_>, Vec<_>) = ids.iter().copied().partition(|id| kind(id) == Some(MediaKind::Audio));
    if !seen.is_empty() {
        timeline::add_media(app, &seen, Part::Both, Time::ZERO, None, Place::Append);
    }
    for id in sound {
        let track = timeline::drops::room(app, &[id], Time::ZERO);
        timeline::add_media(app, &[id], Part::Both, Time::ZERO, Some(track), Place::Overwrite);
    }
    app.seek(Time::ZERO);
    app.run("zoom-fit");
}

/// Asks for files to import.
pub fn ask(app: &mut App) {
    ask_files(app, "Import media", |app, files| {
        let into = app.ui.media.bin;
        import(app, files, into);
    });
}

/// Asks for videos, pictures and sound.
pub fn ask_files(app: &mut App, title: &str, then: impl FnOnce(&mut App, Vec<PathBuf>) + Send + 'static) {
    let all: Vec<&str> = [qedit_media::VIDEO_EXT, qedit_media::IMAGE_EXT, qedit_media::AUDIO_EXT].concat();
    let kinds: &[(&str, &[&str])] = &[
        ("Video, pictures and sound", &all),
        ("Video", qedit_media::VIDEO_EXT),
        ("Pictures", qedit_media::IMAGE_EXT),
        ("Sound", qedit_media::AUDIO_EXT),
        ("Every file", &["*"]),
    ];
    app.ask_open("import", title, kinds, then);
}

/// Every frame: what was dropped or given at the start and nobody else took.
pub(crate) fn take_incoming(app: &mut App) {
    if !app.incoming.is_empty() && app.start.is_none() {
        let files = std::mem::take(&mut app.incoming);
        import(app, files, app.ui.media.bin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn another_file_keeps_place_and_settings() {
        let mut app = testing::app(testing::sample());
        let seq = app.ed.project().seq().clone();
        let (video, sound) = (seq.video[0].clips[0].clone(), seq.audio[0].clips[0].clone());
        let info = MediaInfo { dur: Time::from_secs(60.0), width: 640, height: 360, ..Default::default() };
        let info = MediaInfo { audio: vec![Default::default()], ..info };
        let file = (PathBuf::from("other.mp4"), vec![], Some((MediaKind::Video, info)));
        replace_with(&mut app, &[video.id, sound.id], file);
        let p = app.ed.project();
        for old in [video, sound] {
            let new = p.seq().clip(old.id).unwrap();
            assert_eq!((new.start, new.dur, &new.props), (old.start, old.dur, &old.props));
            assert_eq!(p.media_of(new).unwrap().name, "other.mp4");
        }
    }

    #[test]
    fn subtitles_among_the_files_become_captions() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("film.SRT");
        std::fs::write(&f, "1\n00:00:01,000 --> 00:00:02,000\nHello there\n").unwrap();
        let mut app = testing::app(Project::new(1280, 720, Default::default(), 1, 1));
        import(&mut app, vec![f], None);
        let said: Vec<_> = app.ed.project().seq().clips().filter_map(|(_, c)| Some(c.text()?.text.clone())).collect();
        assert_eq!(said, ["Hello there"]);
        assert!(app.jobs.list().is_empty(), "nothing is left to read");
    }
}
