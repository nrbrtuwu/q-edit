//! Keeping work safe: unsaved work is written aside now and then, and saved versions are kept.
use crate::{Project, paths};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn millis() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// The same for the same text in every build (FNV-1a).
pub(crate) fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Unsaved work of this running q-edit. Its lock file stays locked while q-edit runs, so that
/// another one can tell a crash from a window that is still open.
pub struct Recovery {
    stem: PathBuf,
    _lock: File,
}

/// Work a q-edit that no longer runs left behind; open `file` with [`crate::file::load`].
#[derive(Clone, Debug)]
pub struct Leftover {
    pub file: PathBuf,
    /// The project file it belongs to, if it had been saved.
    pub project: Option<PathBuf>,
    pub written: SystemTime,
}

impl Recovery {
    pub fn new() -> io::Result<Recovery> {
        let dir = paths::recovery_dir();
        fs::create_dir_all(&dir)?;
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stem = dir.join(format!("{}-{}-{n}", millis(), std::process::id()));
        let lock = File::create(stem.with_extension("lock"))?;
        lock.try_lock()?;
        Ok(Recovery { stem, _lock: lock })
    }

    /// Writes the unsaved state of the project that is saved at `project` (None: never saved).
    pub fn write(&self, p: &Project, project: Option<&Path>) -> io::Result<()> {
        let info = json!({ "project": project });
        paths::write_file(&self.stem.with_extension("json"), info.to_string().as_bytes())?;
        paths::write_file(&self.stem.with_extension("qedit"), &serde_json::to_vec(p)?)
    }

    /// Nothing is unsaved anymore.
    pub fn clear(&self) {
        let _ = fs::remove_file(self.stem.with_extension("qedit"));
        let _ = fs::remove_file(self.stem.with_extension("json"));
    }

    /// q-edit is closing normally. (Merely dropping keeps the work, as after a crash.)
    pub fn close(self) {
        self.clear();
        let lock = self.stem.with_extension("lock");
        drop(self);
        let _ = fs::remove_file(lock);
    }
}

/// What crashed runs left behind, newest first.
pub fn leftovers() -> Vec<Leftover> {
    let mut out = vec![];
    for e in fs::read_dir(paths::recovery_dir()).into_iter().flatten().flatten() {
        let path = e.path();
        let ext = path.extension().unwrap_or_default();
        if ext != "lock" && ext != "qedit" {
            continue;
        }
        let lock = path.with_extension("lock");
        let running = File::open(&lock).is_ok_and(|f| f.try_lock().is_err());
        let file = path.with_extension("qedit");
        if running || (ext == "qedit" && lock.exists()) {
            continue;
        }
        let Ok(written) = fs::metadata(&file).and_then(|m| m.modified()) else {
            let _ = fs::remove_file(&lock);
            continue;
        };
        let info = fs::read(path.with_extension("json")).ok();
        let info: Value = info.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let project = info["project"].as_str().map(PathBuf::from);
        out.push(Leftover { file, project, written });
    }
    out.sort_by_key(|l| std::cmp::Reverse(l.written));
    out
}

/// Throws left-behind work away (also after it was recovered and saved).
pub fn discard(l: &Leftover) {
    for ext in ["qedit", "json", "lock"] {
        let _ = fs::remove_file(l.file.with_extension(ext));
    }
}

fn backup_dir(project: &Path) -> PathBuf {
    let full = std::path::absolute(project).unwrap_or_else(|_| project.into());
    let stem = full.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let key = hash(&full.to_string_lossy().to_lowercase());
    paths::user_dir().join("backups").join(format!("{stem}-{key:016x}"))
}

/// The kept versions of a project file, newest first.
pub fn backups(project: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(backup_dir(project)).into_iter().flatten().flatten();
    let mut out: Vec<PathBuf> =
        entries.map(|e| e.path()).filter(|f| f.extension().is_some_and(|x| x == "qedit")).collect();
    out.sort();
    out.reverse();
    out
}

/// Call after saving: keeps a numbered copy of the file, and no more than `keep` of them.
pub fn backup(project: &Path, keep: usize) -> io::Result<()> {
    let data = fs::read(project)?;
    let old = backups(project);
    if old.first().is_some_and(|f| fs::read(f).is_ok_and(|d| d == data)) {
        return Ok(());
    }
    // the number is the last one plus one, padded so that names sort like numbers
    let last = old.first().and_then(|f| f.file_stem()?.to_str()?.parse::<u64>().ok());
    let name = format!("{:08}.qedit", last.unwrap_or(0) + 1);
    paths::write_file(&backup_dir(project).join(name), &data)?;
    for f in backups(project).into_iter().skip(keep.max(1)) {
        fs::remove_file(f)?;
    }
    Ok(())
}
