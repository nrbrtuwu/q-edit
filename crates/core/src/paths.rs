//! Where q-edit keeps its own files.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

/// %APPDATA%\q-edit; the environment variable QEDIT_HOME puts it elsewhere (tests always do).
pub fn user_dir() -> PathBuf {
    env::var_os("QEDIT_HOME").map(PathBuf::from).unwrap_or_else(|| {
        env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from).join("q-edit")
    })
}
/// Can be deleted at any time.
pub fn cache_dir() -> PathBuf {
    user_dir().join("cache").join("v3")
}
/// Unsaved work, for after a crash.
pub fn recovery_dir() -> PathBuf {
    user_dir().join("recovery3")
}
/// Speech models, shared with the 1.x and 2.x versions.
pub fn models_dir() -> PathBuf {
    user_dir().join("models")
}
/// Writes a file completely or not at all.
pub fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Windows allows 255 characters, and the name may have them all
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!("{}.tmp", shorten(&name, 200)));
    let written = fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(data)?;
        // on the disk before it takes the place of the old one, or a power cut could leave neither
        f.sync_data()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    // a virus scanner may hold the old file for a moment
    let mut tries = 0;
    loop {
        match fs::rename(&tmp, path) {
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            r => {
                if r.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                return r;
            }
        }
    }
}

/// The name, or its beginning if it is longer than `most` (as Windows counts).
pub fn shorten(name: &str, most: usize) -> &str {
    let mut len = 0;
    let end = name.char_indices().find(|(_, c)| {
        len += c.len_utf16();
        len > most
    });
    end.map_or(name, |(i, _)| &name[..i])
}
