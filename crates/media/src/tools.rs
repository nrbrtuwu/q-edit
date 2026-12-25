//! Finding and starting FFmpeg and whisper.cpp.
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub whisper: Option<PathBuf>,
}

impl Tools {
    /// Next to q-edit.exe (ffmpeg\, whisper\) as installed, else the folder in QEDIT_FFMPEG /
    /// QEDIT_WHISPER, else PATH. None without FFmpeg.
    pub fn get() -> Option<&'static Tools> {
        static TOOLS: OnceLock<Option<Tools>> = OnceLock::new();
        TOOLS.get_or_init(Tools::find).as_ref()
    }
    fn find() -> Option<Tools> {
        let own = env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let dirs = |folder: &str, var: &str| {
            let mut d: Vec<PathBuf> = own.iter().map(|p| p.join(folder)).collect();
            d.extend(env::var_os(var).map(PathBuf::from));
            d.extend(env::var_os("PATH").iter().flat_map(env::split_paths));
            d
        };
        let find = |dirs: &[PathBuf], exe: &str| dirs.iter().map(|d| d.join(exe)).find(|p| p.is_file());
        let ff = dirs("ffmpeg", "QEDIT_FFMPEG");
        Some(Tools {
            ffmpeg: find(&ff, "ffmpeg.exe")?,
            ffprobe: find(&ff, "ffprobe.exe")?,
            whisper: find(&dirs("whisper", "QEDIT_WHISPER"), "whisper-cli.exe"),
        })
    }
}

/// A command without a console window; background work also gets a lower priority, so that playing
/// and editing stay smooth.
pub fn command(exe: &Path, background: bool) -> Command {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
    let mut c = Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW | if background { BELOW_NORMAL_PRIORITY_CLASS } else { 0 });
    c
}
