//! Project files (`.qedit`): the JSON of [`Project`]. Media is found again next to the project when
//! the whole folder was moved; what can't be found stays in the project as offline.
use crate::{FORMAT, MediaId, MediaInfo, MediaKind, Project, edit, paths};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::{fs, io};

/// File extension of projects, without the dot.
pub const EXTENSION: &str = "qedit";

/// Writes the project, with each media file's path relative to the project's folder as well.
pub fn save(p: &Project, path: &Path) -> Result<()> {
    let mut p = p.clone();
    p.format = FORMAT;
    let base = std::path::absolute(path)?;
    let base = base.parent().unwrap_or(Path::new("."));
    for m in &mut p.media {
        // an offline file may still have its old relative place, which is worth keeping
        if !m.offline {
            m.rel = relative(&m.path, base);
        }
    }
    let json = serde_json::to_vec_pretty(&p)?;
    paths::write_file(path, &json).with_context(|| format!("Could not save {}", path.display()))
}

/// Reads a project of this version. The notes are things the user should be told.
/// For files that may come from version 1 or 2 use [`open`].
pub fn load(path: &Path) -> Result<(Project, Vec<String>)> {
    let data = read_json(path)?;
    if data.get("sequences").is_none() && data.get("clips").is_some() {
        bail!("{} was made by an older version of q-edit. Open it with File > Open.", path.display());
    }
    from_value(data, path)
}

/// Reads a project of any version. `probe` tells what a media file is; only old files need it.
pub fn open(
    path: &Path,
    probe: &dyn Fn(&Path) -> Option<(MediaKind, MediaInfo)>,
) -> Result<(Project, Vec<String>)> {
    let data = read_json(path)?;
    if data.get("sequences").is_none() && data.get("clips").is_some() {
        let base = path.parent().unwrap_or(Path::new("."));
        return Ok(crate::legacy::convert(&data, base, probe));
    }
    from_value(data, path)
}

pub(crate) fn read_json(path: &Path) -> Result<Value> {
    let bytes = fs::read(path).with_context(|| format!("Could not read {}", path.display()))?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(bytes)
        .with_context(|| format!("{} is damaged or not a q-edit project", path.display()))
}

fn from_value(data: Value, path: &Path) -> Result<(Project, Vec<String>)> {
    let format = data.get("format").and_then(Value::as_u64).unwrap_or(0);
    if format > u64::from(FORMAT) {
        bail!("{} was saved by a newer version of q-edit. Update q-edit to open it.", path.display());
    }
    let mut p: Project = serde_json::from_value(data)
        .with_context(|| format!("{} is damaged or not a q-edit project", path.display()))?;
    let base = path.parent().unwrap_or(Path::new("."));
    for m in &mut p.media {
        if !m.path.is_file() {
            match m.rel.as_ref().map(|r| base.join(r)).filter(|f| f.is_file()) {
                Some(found) => m.path = tidy(&found),
                None => m.offline = true,
            }
        }
        m.proxy = m.proxy.take().filter(|f| f.is_file());
    }
    edit::check(&mut p);
    let notes = missing_note(&p).into_iter().collect();
    Ok((p, notes))
}

pub(crate) fn missing_note(p: &Project) -> Option<String> {
    let names: Vec<&str> = p.media.iter().filter(|m| m.offline).map(|m| m.name.as_str()).collect();
    let more = if names.len() > 8 { format!(" and {} more", names.len() - 8) } else { String::new() };
    (!names.is_empty()).then(|| {
        format!(
            "Missing files: {}{more}. Their clips stay on the timeline; use Find missing files to look \
             for them.",
            names[..names.len().min(8)].join(", ")
        )
    })
}

/// Without "." and ".." parts.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if matches!(out.components().next_back(), Some(Component::Normal(_))) => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// The way from folder `base` to `path`; None if they are on different drives.
fn relative(path: &Path, base: &Path) -> Option<String> {
    let (path, base) = (tidy(path), tidy(base));
    let (a, b): (Vec<_>, Vec<_>) = (path.components().collect(), base.components().collect());
    let same = |x: &Component, y: &Component| x.as_os_str().eq_ignore_ascii_case(y.as_os_str());
    let n = a.iter().zip(&b).take_while(|(x, y)| same(x, y)).count();
    if n == 0 || !path.is_absolute() {
        return None;
    }
    let ups = std::iter::repeat_n("..".into(), b.len() - n);
    let rest = a[n..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned());
    Some(ups.chain(rest).collect::<Vec<String>>().join("/"))
}

/// Points a media file at another file. False if there is none there.
pub fn relink(p: &mut Project, media: MediaId, path: &Path) -> bool {
    let Some(m) = p.media_mut(media).filter(|_| path.is_file()) else { return false };
    m.path = path.to_path_buf();
    m.name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    (m.rel, m.proxy, m.offline) = (None, None, false);
    true
}

/// Looks through a folder and the folders in it for the missing files: same name and, if the size
/// is known, same size. Returns how many were found.
pub fn find_missing(p: &mut Project, folder: &Path) -> usize {
    let file_name = |path: &Path| {
        let s = path.to_string_lossy();
        s.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase()
    };
    let mut wanted: HashMap<String, Vec<(MediaId, u64)>> = HashMap::new();
    for m in p.media.iter().filter(|m| m.offline) {
        wanted.entry(file_name(&m.path)).or_default().push((m.id, m.info.bytes));
    }
    let mut found = 0;
    let mut left = 200_000; // a whole drive picked by mistake must not take forever
    let mut folders = std::collections::VecDeque::from([(folder.to_path_buf(), 0)]);
    while let Some((dir, depth)) = folders.pop_front() {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for e in entries.filter_map(io::Result::ok) {
            if wanted.is_empty() || left == 0 {
                return found;
            }
            left -= 1;
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() && depth < 12 {
                folders.push_back((e.path(), depth + 1));
                continue;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            let Some(list) = wanted.get_mut(&name) else { continue };
            let size = e.metadata().map_or(0, |m| m.len());
            list.retain(|&(id, bytes)| {
                let fits = bytes == 0 || bytes == size;
                if fits && relink(p, id, &e.path()) {
                    found += 1;
                    return false;
                }
                true
            });
            if list.is_empty() {
                wanted.remove(&name);
            }
        }
    }
    found
}
