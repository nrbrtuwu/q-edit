//! Where q-edit keeps its own files.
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
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    fs::write(&tmp, data)?;
    // a virus scanner may hold the old file for a moment
    let mut tries = 0;
    loop {
        match fs::rename(&tmp, path) {
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            r => return r,
        }
    }
}
