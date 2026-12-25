//! Templates: a logo, titles, music and so on, placed once and reused. Each is a folder with a
//! project file, copies of its media and a preview picture.
use crate::{ClipId, SeqId};
use crate::{Effect, MediaId, MediaInfo, MediaKind, Project, Source, edit, legacy, paths};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const PROJECT: &str = "project.qedit";
const INFO: &str = "template.json";
const OLD_PROJECT: &str = "template.qedit";
const PREVIEW: &str = "preview.png";

/// A saved template.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub name: String,
    pub dir: PathBuf,
    pub preview: Option<PathBuf>,
    /// Made by version 1 or 2.
    pub old: bool,
}

/// Where templates are saved.
pub fn folder() -> PathBuf {
    paths::user_dir().join("templates3")
}

/// All templates, by name; those of older versions too.
pub fn list() -> Vec<Template> {
    let mut out = vec![];
    for (root, old) in [(folder(), false), (paths::user_dir().join("templates"), true)] {
        for e in fs::read_dir(root).into_iter().flatten().flatten() {
            let dir = e.path();
            let file = dir.join(if old { OLD_PROJECT } else { PROJECT });
            if !file.is_file() || dir.extension().is_some_and(|x| x == "saving") {
                continue;
            }
            let info = crate::file::read_json(&dir.join(if old { OLD_PROJECT } else { INFO }));
            let info = info.unwrap_or_default();
            let info = if old { &info["template"] } else { &info };
            let folder_name = e.file_name().to_string_lossy().into_owned();
            let name = info["name"].as_str().map_or(folder_name, String::from);
            let preview = Some(dir.join(PREVIEW)).filter(|f| f.is_file());
            out.push(Template { name, dir, preview, old });
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// A name Windows accepts for a folder.
fn folder_name(name: &str) -> String {
    let s: String =
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*."#.contains(c) { '_' } else { c }).collect();
    let s = s.trim().chars().take(60).collect::<String>();
    // "CON", "NUL" and friends are devices
    let device = ["con", "prn", "aux", "nul"].contains(&s.to_lowercase().as_str());
    if s.is_empty() || device { format!("Template {s}").trim().into() } else { s }
}

/// Copies `source` into `dir` under a name not used there yet; returns that name.
fn copy_in(source: &Path, dir: &Path, used: &mut HashSet<String>) -> Result<String> {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut name = format!("{stem}{ext}");
    let mut n = 2;
    let own = [PROJECT, INFO, PREVIEW];
    while own.contains(&name.to_lowercase().as_str()) || !used.insert(name.to_lowercase()) {
        name = format!("{stem} ({n}){ext}");
        n += 1;
    }
    fs::copy(source, dir.join(&name)).with_context(|| format!("Could not copy {}", source.display()))?;
    Ok(name)
}

/// Saves the chosen clips of the active sequence, with everything about the frame, as a template.
/// With `stretch`, they become as long as whatever is added to a project made from it. `preview` is
/// a PNG picture for the list. A template of the same name is replaced.
pub fn save(
    p: &Project,
    clips: &[ClipId],
    name: &str,
    stretch: bool,
    preview: Option<&[u8]>,
) -> Result<Template> {
    let name = name.trim();
    if name.is_empty() {
        bail!("Give the template a name.");
    }
    let mut p = p.clone();
    let keep: HashSet<ClipId> = clips.iter().copied().collect();
    let active = p.active;
    let seq = p.seq_mut();
    for (_, t) in seq.all_tracks_mut() {
        t.clips.retain(|c| keep.contains(&c.id));
        for c in &mut t.clips {
            c.fill = stretch;
        }
    }
    if seq.clips().next().is_none() {
        bail!("Select the clips the template should keep.");
    }
    (seq.mark_in, seq.mark_out) = (None, None);
    seq.markers.clear();

    // only the sequences and files that are still used
    let mut seqs: HashSet<SeqId> = HashSet::from([active]);
    let mut todo = vec![active];
    let mut used_media: HashSet<MediaId> = HashSet::new();
    while let Some(id) = todo.pop() {
        for (_, c) in p.sequence(id).into_iter().flat_map(|s| s.clips()) {
            match c.source {
                Source::Media { id, .. } => {
                    used_media.insert(id);
                }
                Source::Sequence { id } if seqs.insert(id) => todo.push(id),
                _ => {}
            }
        }
    }
    p.sequences.retain(|s| seqs.contains(&s.id));
    p.media.retain(|m| used_media.contains(&m.id));
    p.bins.clear();
    p.export = None;
    if let Some(m) = p.media.iter().find(|m| !m.path.is_file()) {
        bail!("{} is missing; find it before saving the template.", m.name);
    }

    let existing = list().into_iter().find(|t| !t.old && t.name.eq_ignore_ascii_case(name));
    let dest = existing.map_or_else(
        || {
            let base = folder_name(name);
            let mut dir = folder().join(&base);
            let mut n = 2;
            while dir.exists() {
                dir = folder().join(format!("{base} ({n})"));
                n += 1;
            }
            dir
        },
        |t| t.dir,
    );
    let mut tmp = dest.clone().into_os_string();
    tmp.push(".saving");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).context("Could not create the template folder")?;
    let written = (|| {
        let mut used = HashSet::new();
        for m in &mut p.media {
            let file = copy_in(&m.path, &tmp, &mut used)?;
            (m.path, m.rel, m.proxy) = (dest.join(&file), Some(file), None);
            (m.mark_in, m.mark_out, m.bin) = (None, None, None);
        }
        let mut luts: HashMap<PathBuf, PathBuf> = HashMap::new();
        for s in &mut p.sequences {
            for (_, t) in s.all_tracks_mut() {
                for e in t.clips.iter_mut().flat_map(|c| &mut c.effects) {
                    let Effect { file: Some(f), .. } = e else { continue };
                    if !luts.contains_key(f) && f.is_file() {
                        let file = copy_in(f, &tmp, &mut used)?;
                        luts.insert(f.clone(), dest.join(file));
                    }
                    if let Some(new) = luts.get(f) {
                        *f = new.clone();
                    }
                }
            }
        }
        fs::write(tmp.join(PROJECT), serde_json::to_vec_pretty(&p)?)?;
        let info = json!({ "name": name, "stretch": stretch });
        fs::write(tmp.join(INFO), serde_json::to_vec_pretty(&info)?)?;
        if let Some(png) = preview {
            fs::write(tmp.join(PREVIEW), png)?;
        }
        anyhow::Ok(())
    })();
    let moved = written.and_then(|()| {
        // a virus scanner may still be looking at the new files
        for attempt in 0.. {
            let _ = fs::remove_dir_all(&dest);
            match fs::rename(&tmp, &dest) {
                Ok(()) => break,
                Err(e) if attempt == 20 => return Err(e.into()),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
        Ok(())
    });
    if moved.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    moved.context("Could not save the template")?;
    let preview = Some(dest.join(PREVIEW)).filter(|f| f.is_file());
    Ok(Template { name: name.into(), dir: dest, preview, old: false })
}

/// A copy (a hard link where possible) that stays when the template is changed or deleted:
/// projects made from it go on using it.
fn keep_file(path: &Path) -> Result<PathBuf> {
    let meta = fs::metadata(path)?;
    let stamp =
        meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let key = crate::autosave::hash(&format!("{}|{}|{stamp}", path.display(), meta.len()));
    let dir = paths::user_dir().join("template_media").join(format!("{key:016x}"));
    let dest = dir.join(path.file_name().unwrap_or_default());
    if !dest.exists() {
        fs::create_dir_all(&dir)?;
        if fs::hard_link(path, &dest).is_err() {
            fs::copy(path, &dest)?;
        }
    }
    Ok(dest)
}

/// A new, untitled project from a template. `probe` is only needed for old templates.
pub fn load(
    t: &Template,
    probe: &dyn Fn(&Path) -> Option<(MediaKind, MediaInfo)>,
) -> Result<(Project, Vec<String>)> {
    let (mut p, notes) = if t.old {
        legacy::load(&t.dir.join(OLD_PROJECT), probe)?
    } else {
        crate::file::load(&t.dir.join(PROJECT))?
    };
    for m in &mut p.media {
        if !m.offline && m.path.starts_with(&t.dir) {
            m.path = keep_file(&m.path).with_context(|| format!("Could not copy {}", m.name))?;
        }
        m.rel = None;
    }
    for s in &mut p.sequences {
        for (_, track) in s.all_tracks_mut() {
            for e in track.clips.iter_mut().flat_map(|c| &mut c.effects) {
                if let Some(f) = e.file.as_mut().filter(|f| f.starts_with(&t.dir)) {
                    *f = keep_file(f).context("Could not copy the LUT")?;
                }
            }
        }
    }
    edit::check(&mut p);
    Ok((p, notes))
}

/// Gives a template another name.
pub fn rename(t: &Template, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        bail!("Give the template a name.");
    }
    let file = t.dir.join(if t.old { OLD_PROJECT } else { INFO });
    let mut data = crate::file::read_json(&file).unwrap_or_else(|_| json!({}));
    if !data.is_object() {
        bail!("That template could not be read.");
    }
    if t.old {
        if !data["template"].is_object() {
            data["template"] = Value::Object(Default::default());
        }
        data["template"]["name"] = name.into();
    } else {
        data["name"] = name.into();
    }
    Ok(paths::write_file(&file, &serde_json::to_vec_pretty(&data)?)?)
}

/// Removes a template. Projects made from it keep their files.
pub fn delete(t: &Template) -> Result<()> {
    fs::remove_dir_all(&t.dir).with_context(|| format!("Could not delete the template {}", t.name))
}
