//! `q-edit render`: exports without a window, for scripts and tests.

/// Like println! and the like, but an export goes on when nobody reads what it says any more.
macro_rules! say {
    ($($x:tt)*) => {{ let _ = writeln!(std::io::stdout(), $($x)*); }};
}
macro_rules! say_on {
    ($($x:tt)*) => {{ let _ = write!(std::io::stdout(), $($x)*); }};
}
macro_rules! warn_out {
    ($($x:tt)*) => {{ let _ = writeln!(std::io::stderr(), $($x)*); }};
}
use crate::settings;
use qedit_core::{Fps, Project, Sequence, Time, clock, parse_time};
use qedit_engine::export::{self as ex, Control, Format, Preset, Settings, Task};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const HELP: &str = "\
Exports a project without opening a window.

  q-edit render project.qedit film.mp4 [options]

  --preset NAME       settings to use, see --list; without it the file's ending decides
  --range IN OUT      only this part, like 0:05 1:12.5 or 00:00:05:00; without it the marked part
  --all               everything, whatever is marked
  --sequence NAME     another sequence than the one that was open last
  --quality 0..100    instead of the preset's
  --size MB           largest size of the file
  --encoder NAME      FFmpeg's name of an encoder, like libx264
  --overwrite         replace the file if it exists
  --at TIME           one picture instead, for film.png or film.jpg
  --list              names of all presets

A name without an ending becomes a folder of PNG pictures. The result is 0 when the file is complete,
1 when something failed and 2 when the command isn't right.
In a terminal use `start /wait q-edit render ...` to wait for the end.";

/// What is wrong with the command itself.
struct Wrong(String);

#[derive(Default)]
struct Args {
    project: PathBuf,
    out: PathBuf,
    preset: Option<String>,
    range: Option<(String, String)>,
    all: bool,
    sequence: Option<String>,
    quality: Option<u32>,
    size: Option<f64>,
    encoder: Option<String>,
    overwrite: bool,
    at: Option<String>,
    list: bool,
    help: bool,
}

fn read(args: &[String]) -> Result<Args, Wrong> {
    let mut a = Args::default();
    let mut files = vec![];
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| Wrong(format!("{arg} needs a value.")));
        let number = |v: String| v.parse::<f64>().map_err(|_| Wrong(format!("{v} isn't a number.")));
        match arg.as_str() {
            "--preset" => a.preset = Some(value()?),
            "--range" => a.range = Some((value()?, value()?)),
            "--all" => a.all = true,
            "--sequence" => a.sequence = Some(value()?),
            "--quality" => a.quality = Some(number(value()?)?.clamp(0.0, 100.0) as u32),
            "--size" => a.size = Some(number(value()?)?),
            "--encoder" => a.encoder = Some(value()?),
            "--overwrite" => a.overwrite = true,
            "--at" => a.at = Some(value()?),
            "--list" => a.list = true,
            "--help" | "-h" | "/?" => a.help = true,
            f if f.starts_with("--") => return Err(Wrong(format!("There is no option {f}."))),
            f => files.push(PathBuf::from(f)),
        }
    }
    if a.list || a.help {
        return Ok(a);
    }
    let [project, out] = <[PathBuf; 2]>::try_from(files).map_err(|_| {
        Wrong("Give a project and the file to write: q-edit render project.qedit film.mp4".into())
    })?;
    (a.project, a.out) = (project, out);
    Ok(a)
}

/// The built-in presets and those saved on the export page.
fn all_presets() -> Vec<Preset> {
    let own = settings::load()
        .1
        .panels
        .remove("export")
        .and_then(|mut v| serde_json::from_value::<Vec<Preset>>(v.get_mut("own")?.take()).ok());
    ex::presets().iter().cloned().chain(own.unwrap_or_default()).collect()
}

fn settings_for(a: &Args) -> Result<Settings, Wrong> {
    let ext = a.out.extension().unwrap_or_default().to_string_lossy();
    let by_ext = if ext.is_empty() { Some(Format::Png) } else { Format::from_ext(&ext) };
    let mut s = match &a.preset {
        Some(name) => {
            let all = all_presets();
            let is = |p: &&Preset| p.id.eq_ignore_ascii_case(name) || p.name.eq_ignore_ascii_case(name);
            let p = all.iter().find(is);
            let p =
                p.ok_or_else(|| Wrong(format!("There is no preset \"{name}\". --list shows them all.")))?;
            let s = p.settings.clone();
            if by_ext.is_some_and(|f| f != s.format) || by_ext.is_none() {
                return Err(Wrong(format!("The preset \"{}\" makes {} files.", p.name, s.format.name())));
            }
            s
        }
        None => Settings::for_format(by_ext.ok_or_else(|| Wrong(format!(".{ext} files can't be made.")))?),
    };
    if let Some(q) = a.quality {
        s.goal = ex::Goal::Quality(q);
    }
    if let Some(mb) = a.size {
        s.goal = ex::Goal::Megabytes(mb);
    }
    if let Some(e) = &a.encoder {
        let e = qedit_media::Encoder::by_id(e).ok_or_else(|| Wrong(format!("There is no encoder {e}.")))?;
        if !s.format.video().contains(&e.codec) {
            return Err(Wrong(format!("{} files can't hold {}.", s.format.name(), e.codec.name())));
        }
        (s.codec, s.encoder) = (e.codec, e.id.into());
    }
    Ok(s)
}

fn time(text: &str, fps: Fps) -> Result<Time, Wrong> {
    parse_time(text, fps, Time::ZERO).ok_or_else(|| Wrong(format!("{text} isn't a time.")))
}

fn pick<'a>(p: &'a Project, a: &Args) -> Result<&'a Sequence, Wrong> {
    match &a.sequence {
        None => Ok(p.seq()),
        Some(n) => p.sequences.iter().find(|s| s.name.eq_ignore_ascii_case(n)).ok_or_else(|| {
            let all: Vec<&str> = p.sequences.iter().map(|s| s.name.as_str()).collect();
            Wrong(format!("There is no sequence \"{n}\". There are: {}.", all.join(", ")))
        }),
    }
}

/// The answer to a first argument that only asks something; no window is needed for it.
pub fn about(arg: &str) -> Option<String> {
    match arg {
        "--version" | "-V" => Some(format!("q-edit {}", crate::VERSION)),
        "--help" | "-h" | "/?" => Some(format!(
            "q-edit {}\n\n  q-edit [project or media files]   opens them\n\n{HELP}",
            crate::VERSION
        )),
        _ => None,
    }
}

/// Does what the arguments after "render" say; the program's exit code.
pub fn render(args: &[String]) -> u8 {
    let a = match read(args) {
        Ok(a) => a,
        Err(Wrong(text)) => return wrong(&text),
    };
    if a.help {
        say!("{HELP}");
        return 0;
    }
    if a.list {
        for p in all_presets() {
            say!("{:<18} {:<26} {}", p.id, p.name, p.about);
        }
        return 0;
    }
    match work(&a) {
        Ok(code) => code,
        Err(Wrong(text)) => wrong(&text),
    }
}

fn wrong(text: &str) -> u8 {
    warn_out!("{text}\nq-edit render --help tells more.");
    2
}

fn failed(e: &anyhow::Error) -> u8 {
    log::error!("render: {e:#}");
    warn_out!("{e:#}");
    1
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.into())
}

fn work(a: &Args) -> Result<u8, Wrong> {
    let (project, notes) =
        match qedit_core::file::open(&absolute(&a.project), &|p| qedit_media::probe(p).ok()) {
            Ok(p) => crate::files::with_sounds(p),
            Err(e) => return Ok(failed(&e)),
        };
    notes.iter().for_each(|n| warn_out!("{n}"));
    let seq = pick(&project, a)?;
    let out = absolute(&a.out);
    if out.exists() && !a.overwrite {
        return Err(Wrong(format!("{} exists already. --overwrite replaces it.", out.display())));
    }
    if let Some(at) = &a.at {
        let t = seq.fps.floor(time(at, seq.fps)?);
        let f = Settings::default().frame(seq, Time::SECOND);
        let made = ex::still(&project, seq.id, t, &f, false).and_then(|p| ex::save_picture(p, &out));
        return Ok(made.map_or_else(|e| failed(&e), |()| 0));
    }
    let s = settings_for(a)?;
    let (from, to) = match &a.range {
        Some((from, to)) => {
            let (from, to) = (seq.fps.round(time(from, seq.fps)?), seq.fps.round(time(to, seq.fps)?));
            (from, to.min(seq.end()))
        }
        None if a.all => (Time::ZERO, seq.end()),
        None => seq.range(),
    };
    if from >= to {
        return Err(Wrong("There is nothing to export in that part of the timeline.".into()));
    }
    let own = settings::load().0.export;
    let sequence = seq.id;
    let task = Task {
        project: Arc::new(project),
        sequence,
        from,
        to,
        settings: s,
        path: out,
        prefer: own.encoder,
        background: own.low_priority,
        sounds: None,
    };
    Ok(run(task))
}

fn run(task: Task) -> u8 {
    let control = stop_with_ctrl_c().clone();
    let mine = control.clone();
    let work = std::thread::spawn(move || ex::export(&task, &mine));
    let shown = std::io::stdout().is_terminal();
    let (mut told, mut note) = (0, String::new());
    while !work.is_finished() {
        std::thread::sleep(Duration::from_millis(100));
        let percent = (control.progress() * 100.0) as u32;
        let now = control.note();
        if shown {
            let left = control.left().map_or(String::new(), |l| {
                format!(
                    "  {} left, {:.0} pictures/s",
                    clock(Time::from_secs(l.as_secs() as f64)),
                    control.speed()
                )
            });
            say_on!("\r{percent:3} %{left}  {now:<60.60}");
        } else if percent >= told + 10 {
            told = percent / 10 * 10;
            say!("{told} %");
        } else if now != note && !now.is_empty() {
            say!("{now}");
        }
        note = now;
        std::io::stdout().flush().ok();
    }
    if shown {
        say_on!("\r{:78}\r", "");
    }
    match work.join() {
        Ok(Ok(d)) => {
            d.notes.iter().for_each(|n| say!("{n}"));
            let mb = d.bytes as f64 / 1e6;
            let speed = d.dur.secs() / d.took.as_secs_f64().max(0.001);
            say!("{} ({mb:.1} MB, {}, {speed:.1} times as fast as it plays)", d.path.display(), clock(d.dur));
            0
        }
        Ok(Err(e)) => failed(&e),
        Err(_) => failed(&anyhow::anyhow!("Something went wrong inside q-edit. The log has details.")),
    }
}

/// Ctrl+C ends the export properly, so that no half file stays.
fn stop_with_ctrl_c() -> &'static Control {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(f: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    static CONTROL: OnceLock<Control> = OnceLock::new();
    unsafe extern "system" fn stop(_: u32) -> i32 {
        if let Some(c) = CONTROL.get() {
            c.cancel();
        }
        1
    }
    let c = CONTROL.get_or_init(Control::new);
    // SAFETY: the function lives as long as the program and only sets a flag
    unsafe { SetConsoleCtrlHandler(Some(stop), 1) };
    c
}

/// q-edit is a program with a window, so it has no console of its own: takes the one it was started
/// from, unless its output goes into a file or another program.
pub(crate) fn use_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn GetStdHandle(which: u32) -> isize;
    }
    // SAFETY: numbers only; -11 is the standard output, -1 the process that started this one
    unsafe {
        if matches!(GetStdHandle(-11i32 as u32), 0 | -1) {
            AttachConsole(-1i32 as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    #[test]
    fn questions_need_no_window() {
        assert!(about("--help").unwrap().contains("render"));
        assert!(about("--version").unwrap().contains(crate::VERSION));
        assert!(about("film.qedit").is_none());
    }

    #[test]
    fn arguments() {
        let a = read(&args("a.qedit b.mp4 --preset discord --range 0:01 0:02 --quality 40")).ok().unwrap();
        assert_eq!((a.project, a.out), ("a.qedit".into(), "b.mp4".into()));
        assert_eq!((a.preset.as_deref(), a.quality), (Some("discord"), Some(40)));
        assert_eq!(a.range, Some(("0:01".into(), "0:02".into())));
        assert!(read(&args("a.qedit")).is_err() && read(&args("a b --what")).is_err());
        let s = |text: &str| settings_for(&read(&args(text)).ok().unwrap());
        assert_eq!(s("a b.mkv").ok().unwrap().format, Format::Mkv);
        assert_eq!(s("a b").ok().unwrap().format, Format::Png);
        assert!(s("a b.xyz").is_err() && s("a b.mp4 --preset gif").is_err());
        assert!(s("a b.webm --encoder libx264").is_err());
    }
}
