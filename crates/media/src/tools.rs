//! Finding and starting FFmpeg and whisper.cpp.
use crate::Cancel;
use anyhow::{Context, Result, anyhow, bail};
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use std::{env, io, mem, thread};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, CreatePipe};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, TerminateProcess,
};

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
        let find = |dirs: &[PathBuf], exe: &str| {
            let there = dirs.iter().map(|d| d.join(exe)).find(|p| p.is_file())?;
            Some(behind_shim(&there).unwrap_or(there))
        };
        let ff = dirs("ffmpeg", "QEDIT_FFMPEG");
        Some(Tools {
            ffmpeg: find(&ff, "ffmpeg.exe")?,
            ffprobe: find(&ff, "ffprobe.exe")?,
            whisper: find(&dirs("whisper", "QEDIT_WHISPER"), "whisper-cli.exe"),
        })
    }
}

/// What Scoop puts on PATH only starts the real program, which a file next to it names. Doing that
/// ourselves saves a process every time.
fn behind_shim(exe: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(exe.with_extension("shim")).ok()?;
    let (_, path) = text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == "path")?;
    Some(PathBuf::from(path.trim().trim_matches('"'))).filter(|p| p.is_file())
}

/// A command without a console window; background work also gets a lower priority, so that playing
/// and editing stay smooth.
pub fn command(exe: &Path, background: bool) -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW | if background { BELOW_NORMAL_PRIORITY_CLASS } else { 0 });
    c
}

/// FFmpeg, ready for its arguments; it only reports errors.
pub fn ffmpeg(background: bool) -> Result<Command> {
    let tools = Tools::get().context("FFmpeg wasn't found. Install q-edit again to get it back.")?;
    let mut c = command(&tools.ffmpeg, background);
    c.args(["-hide_banner", "-nostdin", "-v", "error"]);
    Ok(c)
}

/// How much a program may write ahead of its reader: enough that the two hardly ever wait for each other.
const PIPE: u32 = 1 << 20;
/// The same for what a program reads: a few whole pictures, so that it never waits for the rest of one.
const FEED: u32 = 16 << 20;

/// A running program and what it writes. It is ended when this is dropped, when its `Cancel` is
/// used, and at the latest together with q-edit itself; none of that ever waits.
pub struct Program {
    child: Child,
    out: File,
    log: Arc<Log>,
    kill: Arc<Kill>,
    cancel: Cancel,
}

impl Program {
    pub fn start(mut cmd: Command, cancel: &Cancel) -> Result<Program> {
        cmd.stdin(Stdio::null());
        Program::spawn(cmd, cancel)
    }

    /// Starts a program that reads what is written into the file; closing that is the end of its input.
    pub fn feed(mut cmd: Command, cancel: &Cancel) -> Result<(Program, File)> {
        let (theirs, ours) = pipe(FEED)?;
        cmd.stdin(Stdio::from(theirs));
        Ok((Program::spawn(cmd, cancel)?, File::from(ours)))
    }

    fn spawn(mut cmd: Command, cancel: &Cancel) -> Result<Program> {
        cancel.check()?;
        let (out, theirs) = pipe(PIPE)?;
        cmd.stdout(theirs).stderr(Stdio::piped());
        let name =
            Path::new(cmd.get_program()).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let mut child = cmd.spawn().with_context(|| format!("{name} can't be started"))?;
        drop(cmd); // closes our copy of the writing end, else reading would never see the end
        let kill = Arc::new(Kill { job: job(&child), process: child.as_handle().try_clone_to_owned()? });
        cancel.watch(&kill);
        let log = Arc::new(Log::default());
        let (err, to) = (child.stderr.take(), log.clone());
        thread::Builder::new().name(format!("{name} messages")).stack_size(256 << 10).spawn(move || {
            if let Some(err) = err {
                to.collect(err);
            }
        })?;
        Ok(Program { child, out, log, kill, cancel: cancel.clone() })
    }

    /// Ends it now.
    pub fn stop(&self) {
        self.kill.now();
    }

    /// Waits until it has ended (true) or `done` says that nobody has to know any more.
    pub fn ended_or(&mut self, done: impl Fn() -> bool) -> bool {
        loop {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return true;
            }
            if done() {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Fills buf with what the program writes; less than its length only at the end.
    pub fn fill(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() {
            match self.out.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        n
    }

    /// The first number one of FFmpeg's expressions wrote with `print()`. It is written before the
    /// picture or sound it belongs to, so this hardly waits once there is output.
    pub fn printed(&self) -> Option<f64> {
        let end = Instant::now() + Duration::from_secs(2);
        let mut s = self.log.state.lock();
        while s.printed.is_none() && !s.ended && !self.log.changed.wait_until(&mut s, end).timed_out() {}
        s.printed
    }

    /// What the program said about problems so far.
    pub fn messages(&self) -> String {
        self.log.state.lock().lines.iter().cloned().collect::<Vec<_>>().join("\n")
    }

    /// Calls f with every line the program writes, until it has ended.
    pub fn lines(&mut self, mut f: impl FnMut(&str)) -> Result<()> {
        let mut line = vec![];
        let mut out = BufReader::new(&self.out);
        while out.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            f(String::from_utf8_lossy(&line).trim());
            line.clear();
        }
        self.finish()
    }

    /// Everything the program still writes, once it has ended; an error with its messages if it failed.
    pub fn output(mut self) -> Result<Vec<u8>> {
        let mut all = vec![];
        self.out.read_to_end(&mut all)?;
        self.finish()?;
        Ok(all)
    }

    /// Waits until the program has ended by itself; an error with its messages if it failed.
    pub fn finish(&mut self) -> Result<()> {
        let status = self.child.wait()?;
        self.cancel.check()?;
        if !status.success() {
            let end = Instant::now() + Duration::from_secs(1);
            let mut s = self.log.state.lock();
            while !s.ended && !self.log.changed.wait_until(&mut s, end).timed_out() {}
            drop(s);
            bail!("{}", self.messages());
        }
        Ok(())
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.kill.now();
    }
}

/// Ends a program and everything it started, from any thread. What is left of it would keep the pipe
/// open, and its reader would wait for ever.
pub(crate) struct Kill {
    process: OwnedHandle,
    job: Option<OwnedHandle>,
}
impl Kill {
    pub(crate) fn now(&self) {
        unsafe {
            if let Some(job) = &self.job {
                TerminateJobObject(job.as_raw_handle(), 1);
            }
            TerminateProcess(self.process.as_raw_handle(), 1);
        }
    }
}

/// The last messages of a program.
#[derive(Default)]
struct Log {
    state: Mutex<LogState>,
    changed: Condvar,
}
#[derive(Default)]
struct LogState {
    lines: VecDeque<String>,
    printed: Option<f64>,
    ended: bool,
}
impl Log {
    fn collect(&self, from: impl Read) {
        let (mut from, mut line) = (BufReader::new(from), vec![]);
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            let mut s = self.state.lock();
            if text.starts_with("[Eval @") {
                s.printed = s.printed.or(text.rsplit(' ').next().and_then(|v| v.parse().ok()));
            } else if !text.is_empty() {
                if s.lines.len() == 40 {
                    s.lines.pop_front();
                }
                s.lines.push_back(text);
            }
            self.changed.notify_all();
        }
        self.state.lock().ended = true;
        self.changed.notify_all();
    }
}

/// (our reading end, the program's writing end)
fn pipe(size: u32) -> Result<(File, OwnedHandle)> {
    let (mut r, mut w): (*mut c_void, *mut c_void) =
        (null::<c_void>().cast_mut(), null::<c_void>().cast_mut());
    if unsafe { CreatePipe(&mut r, &mut w, null(), size) } == 0 {
        return Err(anyhow!(io::Error::last_os_error()));
    }
    Ok(unsafe { (File::from(OwnedHandle::from_raw_handle(r)), OwnedHandle::from_raw_handle(w)) })
}

/// Another input for a program besides the one of [`Program::feed`]: it opens `path` like a file and
/// reads what is written here.
pub struct SideInput {
    /// What the program gets as the name of its input.
    pub path: String,
    pipe: OwnedHandle,
}

impl SideInput {
    pub fn new() -> Result<SideInput> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = format!(r"\\.\pipe\qedit-{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed));
        let name: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // outbound, and nobody else may have made a pipe of this name before
        let mode = 2 | 0x0008_0000;
        // SAFETY: the name ends in 0 and lives as long as the call; the handle is checked and owned
        let pipe = unsafe {
            let h = CreateNamedPipeW(name.as_ptr(), mode, 0, 1, 1 << 20, 0, 0, null());
            if h as isize == -1 {
                return Err(anyhow!(io::Error::last_os_error()));
            }
            OwnedHandle::from_raw_handle(h)
        };
        Ok(SideInput { path, pipe })
    }

    /// Waits until the program has opened it. Call `sync_all` on the file after the last byte: closing
    /// it before everything was read would lose the rest.
    pub fn open(self) -> Result<File> {
        // SAFETY: a valid handle, and no overlapped structure is needed for a waiting call
        let ok = unsafe { ConnectNamedPipe(self.pipe.as_raw_handle(), std::ptr::null_mut()) } != 0;
        let e = io::Error::last_os_error();
        // 535: it was quicker than we were
        if !ok && e.raw_os_error() != Some(535) {
            return Err(anyhow!(e));
        }
        Ok(File::from(self.pipe))
    }

    /// Ends a waiting [`open`](Self::open) in another thread when the program has ended before opening it.
    pub fn give_up(path: &str) {
        let _ = File::open(path);
    }
}

/// A job for a program and all it starts. Windows ends them when the job's handle is closed, so also
/// when q-edit crashes.
fn job(child: &Child) -> Option<OwnedHandle> {
    unsafe {
        let h = CreateJobObjectW(null(), null());
        if h.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(h);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        SetInformationJobObject(h, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size);
        (AssignProcessToJobObject(h, child.as_raw_handle()) != 0).then_some(job)
    }
}
