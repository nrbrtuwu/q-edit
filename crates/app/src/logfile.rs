//! The log: user_dir()/logs/q-edit.log, with the four before it. Errors people see in plain words are here in full.
use log::{Level, LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;
use std::fs::{self, File};
use std::io::Write;
use std::time::{Instant, SystemTime};

struct Logger {
    file: Mutex<File>,
    start: Instant,
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        // of the libraries only what went wrong
        let ours = m.target().starts_with("q_edit") || m.target().starts_with("qedit");
        m.level() <= if ours { Level::Debug } else { Level::Warn }
    }
    fn log(&self, r: &Record) {
        if self.enabled(r.metadata()) {
            let line = format!(
                "{:9.3} {:5} {}: {}\n",
                self.start.elapsed().as_secs_f32(),
                r.level(),
                r.target(),
                r.args()
            );
            if cfg!(debug_assertions) {
                eprint!("{line}");
            }
            self.file.lock().write_all(line.as_bytes()).ok();
        }
    }
    fn flush(&self) {}
}

/// Where the logs are.
pub fn folder() -> std::path::PathBuf {
    qedit_core::paths::user_dir().join("logs")
}

/// Starts the log and writes down panics. Without a place to write there is no log, that's all.
pub fn start() {
    let dir = folder();
    fs::create_dir_all(&dir).ok();
    let name = |i: usize| dir.join(if i == 0 { "q-edit.log".into() } else { format!("q-edit-{i}.log") });
    for i in (0..4).rev() {
        fs::rename(name(i), name(i + 1)).ok();
    }
    let Ok(file) = File::create(name(0)) else { return };
    if log::set_boxed_logger(Box::new(Logger { file: Mutex::new(file), start: Instant::now() })).is_err() {
        return;
    }
    log::set_max_level(LevelFilter::Debug);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    log::info!("q-edit {} started at {now}", crate::VERSION);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{info}\n{}", std::backtrace::Backtrace::force_capture());
        before(info);
    }));
}
