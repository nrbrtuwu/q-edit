//! Timelines into files. [`export`] renders every picture with the renderer of the preview, mixes the
//! sound with its mixer, and hands both to FFmpeg.
mod control;
mod frames;
mod options;
mod output;
mod stills;

pub use control::*;
pub use options::*;
pub use stills::{Ask, Stills, save_picture, still};

use anyhow::{Context, Error, Result, anyhow, bail};
use crossbeam_channel::bounded;
use output::Job;
use parking_lot::Mutex;
use qedit_audio::{Mixer, Sounds};
use qedit_core::{Fps, Project, SeqId, Source, Time, paths, subtitles};
use qedit_media::{Encoder, Program, RATE, SideInput, Sound, encoders, loudness};
use qedit_render::{Pixels, Readback, Renderer};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

/// What to export: a state of the project that later edits don't touch.
#[derive(Clone)]
pub struct Task {
    pub project: Arc<Project>,
    pub sequence: SeqId,
    /// The part of the timeline, see [`Range::of`].
    pub from: Time,
    pub to: Time,
    pub settings: Settings,
    /// The file to write; a folder for PNG pictures.
    pub path: PathBuf,
    /// The encoder the user likes in general, FFmpeg's name; empty = no wish.
    pub prefer: String,
    /// Leaves the computer to other programs.
    pub background: bool,
    /// Where decoded sound comes from; None = the store that all players share.
    pub sounds: Option<Sounds>,
}

/// What came out of it.
#[derive(Clone, Debug)]
pub struct Done {
    /// Where it is; not always the name that was asked for, see `notes`.
    pub path: PathBuf,
    pub bytes: u64,
    pub frames: i64,
    pub dur: Time,
    /// None for formats without a video encoder.
    pub encoder: Option<Encoder>,
    pub took: Duration,
    /// Things the user should know, in plain words.
    pub notes: Vec<String>,
}

/// Why a try failed.
enum Stop {
    /// Another encoder may do better.
    Encoder(String),
    Final(Error),
}

impl<E: Into<Error>> From<E> for Stop {
    fn from(e: E) -> Stop {
        Stop::Final(e.into())
    }
}

/// Writes the file; returns when it is complete. Until then it is called "name.exporting.mp4", and
/// nothing is left of it after an error or [`Control::cancel`].
pub fn export(task: &Task, control: &Control) -> Result<Done> {
    let begun = Instant::now();
    let mut notes = vec![];
    let given = task;
    let task = &prepare(task, &mut notes)?;
    let mut s = task.settings.clone();
    s.fix();
    let seq = task.project.sequence(task.sequence).context("The timeline doesn't exist any more.")?;
    if task.to <= task.from {
        bail!("There is nothing on the timeline to export.");
    }
    let dur = task.to - task.from;
    if !s.format.video().is_empty() {
        control.say("Looking for the encoder");
        if let Some(missing) = s.use_what_is_here(encoders()) {
            notes.push(format!(
                "{} can't be written on this computer, so this is {}.",
                missing.name(),
                s.codec.name()
            ));
        }
    }
    let (frame, fps, total) = (s.frame(seq, dur), s.fps(seq), s.frames(seq, dur));

    let mut ways = vec![None];
    if !s.format.video().is_empty() {
        ways = s.encoders(frame.width, frame.height, &task.prefer).into_iter().map(Some).collect();
        if ways.is_empty() {
            bail!("{} can't be written on this computer in this size. Choose another codec.", s.codec.name());
        }
    }
    let temp = Temp::new(&task.path, s.format)?;
    let chapters = chapter_file(&s, seq, task, &temp)?;
    let gain = match s.loudness.filter(|_| s.audio().is_some()) {
        Some(target) => gain(task, target, control, &mut notes)?,
        None => None,
    };

    let mut left = ways.into_iter();
    let mut encoder = left.next().flatten();
    let (mut kbps, mut tries) = (None, 0);
    loop {
        control.say("");
        temp.clear();
        let job = Job {
            settings: &s,
            frame,
            fps,
            dur,
            kbps,
            encoder,
            sound: None,
            gain,
            chapters: chapters.as_deref(),
            background: task.background,
            out: &temp.path,
        };
        match run(task, job, total, control, &mut notes) {
            Ok(()) => {}
            Err(_) if control.cancelled() => bail!("The export was cancelled."),
            Err(Stop::Final(e)) => return Err(e),
            Err(Stop::Encoder(why)) => {
                log::warn!("{}: {why}", encoder.map_or("ffmpeg", |e| e.id));
                let Some(next) = left.next().flatten() else {
                    let last = why.lines().last().unwrap_or("It gave no reason.").to_owned();
                    return Err(anyhow!("The file couldn't be written. FFmpeg says: {last}"));
                };
                let old = encoder.map_or("The encoder", Encoder::runs_on);
                notes.push(format!("{old} couldn't encode this, so it was done by: {}.", next.runs_on()));
                encoder = Some(next);
                continue;
            }
        }
        // a size that must not be passed is worth another try with less
        let Goal::Megabytes(mb) = s.goal else { break };
        let (now, most) = (temp.bytes() as f64, mb * 1e6);
        if now <= most || s.format.video().is_empty() || tries == 3 {
            break;
        }
        tries += 1;
        let was = kbps.or(s.target_kbps(dur)).unwrap_or(1000);
        kbps = Some(((was as f64 * most / now * 0.95) as u32).max(30));
        log::info!("{now} bytes instead of {most}: once more with {kbps:?} kbit/s");
        control.say("It was a little too big: once more, a bit smaller");
    }
    if let Goal::Megabytes(mb) = s.goal
        && temp.bytes() as f64 > mb * 1e6
    {
        notes.push(format!("It is larger than {mb} MB: that is too little for this length."));
    }
    let bytes = temp.bytes();
    let path = temp.keep(&mut notes)?;
    if s.captions.as_file() {
        subtitle_file(given, &path, &mut notes)?;
    }
    control.say("");
    log::info!("exported {} in {:?}", path.display(), begun.elapsed());
    let frames = if s.format.sound_only() { 0 } else { total };
    Ok(Done { path, bytes, frames, dur, encoder, took: begun.elapsed(), notes })
}

/// Looks for what would go wrong later, and takes out captions that shall not be in the picture.
fn prepare(task: &Task, notes: &mut Vec<String>) -> Result<Task> {
    let mut task = task.clone();
    let p = Arc::make_mut(&mut task.project);
    let same = |a: &Path| {
        a == task.path
            || fs::canonicalize(a).is_ok_and(|a| fs::canonicalize(&task.path).is_ok_and(|b| a == b))
    };
    if let Some(m) = p.media.iter().find(|m| same(&m.path)) {
        bail!("The export would write over {}, which is used in the project. Choose another name.", m.name);
    }
    let mut used = vec![];
    let mut open = vec![task.sequence];
    let mut seen = vec![];
    while let Some(id) = open.pop() {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let Some(s) = p.sequence(id) else { continue };
        for (_, c) in s.clips().filter(|(_, c)| c.on) {
            match c.source {
                Source::Media { id, .. } => used.push(id),
                Source::Sequence { id } => open.push(id),
                _ => {}
            }
        }
    }
    let mut missing = vec![];
    for m in &mut p.media {
        m.offline |= !m.path.is_file();
        if m.offline && used.contains(&m.id) {
            missing.push(m.name.clone());
        }
    }
    if !missing.is_empty() {
        notes.push(format!("Missing files are shown as a red picture: {}.", missing.join(", ")));
    }
    if !task.settings.captions.in_picture() {
        for s in p.sequences.iter_mut().filter(|s| seen.contains(&s.id)) {
            for c in s.video.iter_mut().flat_map(|t| &mut t.clips) {
                c.on &= !c.is_caption();
            }
        }
    }
    Ok(task)
}

fn chapter_file(
    s: &Settings,
    seq: &qedit_core::Sequence,
    task: &Task,
    temp: &Temp,
) -> Result<Option<PathBuf>> {
    let can = matches!(
        s.format,
        Format::Mp4 | Format::Mov | Format::Mkv | Format::Webm | Format::M4a | Format::Mp3
    );
    let all = chapters(seq, task.from, task.to);
    if !s.chapters || !can || all.is_empty() {
        return Ok(None);
    }
    let path = temp.side("chapters.txt");
    paths::write_file(&path, output::chapter_file(&all, task.to - task.from).as_bytes())?;
    Ok(Some(path))
}

/// The captions beside the video: same name, .srt, times counted from the start of the export.
fn subtitle_file(task: &Task, path: &Path, notes: &mut Vec<String>) -> Result<()> {
    let mut cues = task.project.sequence(task.sequence).map(subtitles::cues_of).unwrap_or_default();
    cues.retain(|c| c.end > task.from && c.start < task.to);
    for c in &mut cues {
        c.start = c.start.max(task.from) - task.from;
        c.end = c.end.min(task.to) - task.from;
    }
    if cues.is_empty() {
        notes.push("There are no captions, so no .srt file was made.".into());
        return Ok(());
    }
    subtitles::write(&path.with_extension("srt"), &cues)
}

/// The file while it is being written. It is deleted unless it is kept.
struct Temp {
    path: PathBuf,
    name: PathBuf,
    folder: bool,
    kept: bool,
}

impl Temp {
    fn new(name: &Path, format: Format) -> Result<Temp> {
        let dir = name.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir).with_context(|| format!("The folder {} can't be made.", dir.display()))?;
        let stem = name.file_stem().context("The file needs a name.")?.to_string_lossy();
        let folder = format == Format::Png;
        // a folder's name may contain a dot that isn't an ending
        let own = if folder { name.file_name().unwrap_or_default().to_string_lossy() } else { stem };
        let own = paths::shorten(&own, 200);
        let ext = if folder { String::new() } else { format!(".{}", format.ext()) };
        let mut path = dir.join(format!("{own}.exporting{ext}"));
        // another export, or another q-edit, may be writing the same name
        let mut n = 2;
        while path.exists() && fs::rename(&path, &path).is_err() {
            path = dir.join(format!("{own} {n}.exporting{ext}"));
            n += 1;
        }
        let t = Temp { path, name: name.into(), folder, kept: false };
        t.clear();
        Ok(t)
    }

    /// Starts with nothing.
    fn clear(&self) {
        let _ = if self.folder { fs::remove_dir_all(&self.path) } else { fs::remove_file(&self.path) };
        if self.folder {
            let _ = fs::create_dir(&self.path);
        }
    }

    fn side(&self, end: &str) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(format!(".{end}"));
        name.into()
    }

    fn bytes(&self) -> u64 {
        let size = |p: &Path| fs::metadata(p).map_or(0, |m| m.len());
        match fs::read_dir(&self.path) {
            Ok(all) if self.folder => all.flatten().map(|f| size(&f.path())).sum(),
            _ => size(&self.path),
        }
    }

    /// Gives it its name. If that belongs to a file somebody has open, it gets a free one.
    fn keep(mut self, notes: &mut Vec<String>) -> Result<PathBuf> {
        let free = |i: u32| {
            let n = &self.name;
            let ext = n.extension().filter(|_| !self.folder).map(|e| format!(".{}", e.to_string_lossy()));
            let stem = if self.folder { n.file_name() } else { n.file_stem() };
            n.with_file_name(format!(
                "{} ({i}){}",
                stem.unwrap_or_default().to_string_lossy(),
                ext.unwrap_or_default()
            ))
        };
        // a folder of pictures is never mixed with or replaced by another one
        let mut to = self.name.clone();
        if self.folder && fs::remove_dir(&to).is_err() && to.exists() {
            to = (2..).map(free).find(|p| !p.exists()).unwrap_or(to);
        }
        if let Err(e) = fs::rename(&self.path, &to) {
            log::warn!("renaming to {}: {e}", to.display());
            to = (2..).map(free).find(|p| !p.exists()).unwrap_or(to);
            fs::rename(&self.path, &to).context("The finished file couldn't be given its name.")?;
        }
        if to != self.name {
            let name = to.file_name().unwrap_or_default().to_string_lossy();
            notes.push(format!("The old file was in use or full of pictures, so this one is called {name}."));
        }
        self.kept = true;
        Ok(to)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.side("chapters.txt"));
        if self.kept {
            return;
        }
        // the encoder that was just ended may hold the file a moment longer
        for _ in 0..40 {
            let gone = if self.folder { fs::remove_dir_all(&self.path) } else { fs::remove_file(&self.path) };
            if gone.is_ok() || !self.path.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        log::warn!("{} couldn't be deleted", self.path.display());
    }
}

/// One try with one encoder.
fn run(task: &Task, job: Job, total: i64, control: &Control, notes: &mut Vec<String>) -> Result<(), Stop> {
    let first = task.from.samples(RATE);
    let samples = task.to.samples(RATE) - first;
    if job.settings.format.sound_only() {
        let job = Job { sound: Some("pipe:0"), ..job };
        let (mut program, to) = Program::feed(output::command(&job)?, control.canceller())?;
        control.begin(samples);
        let heard = write_sound(task, to, first, samples, control, true);
        return finish(&mut program, heard, control, notes);
    }

    let side = job.settings.audio().map(|_| SideInput::new()).transpose()?;
    let name = side.as_ref().map(|s| s.path.clone());
    let job = Job { sound: name.as_deref(), ..job };
    let (mut program, to) = Program::feed(output::command(&job)?, control.canceller())?;
    control.begin(total);
    let made = thread::scope(|s| {
        let sound =
            side.map(|side| s.spawn(move || write_sound(task, side.open()?, first, samples, control, false)));
        let seen = write_pictures(task, &job, to, total, control);
        if seen.is_err() {
            program.stop(); // also ends the thread for the sound
        } else {
            control.say("Finishing the file");
        }
        // FFmpeg may have ended without ever opening the sound
        if let Some(name) = &name
            && program.ended_or(|| sound.as_ref().is_none_or(|t| t.is_finished()))
        {
            SideInput::give_up(name);
        }
        let heard = sound.map_or(Ok(vec![]), |t| t.join().unwrap_or_else(|_| Err(anyhow!("sound"))));
        seen.and(heard)
    });
    finish(&mut program, made, control, notes)
}

/// Waits for FFmpeg and finds the real reason if something went wrong on the way.
fn finish(
    program: &mut Program,
    made: Result<Vec<String>>,
    control: &Control,
    notes: &mut Vec<String>,
) -> Result<(), Stop> {
    let broken = match made {
        Ok(more) => {
            for n in more {
                if !notes.contains(&n) {
                    notes.push(n);
                }
            }
            None
        }
        // FFmpeg closed its end: it says why itself
        Err(e) if e.downcast_ref::<std::io::Error>().is_some() => Some(e),
        Err(e) => return Err(Stop::Final(e)),
    };
    let ended = program.finish();
    control.canceller().check()?;
    let why = match (ended, broken) {
        (Ok(()), None) => return Ok(()),
        (Err(e), _) => format!("{e:#}"),
        (_, Some(e)) => format!("{}\n{e:#}", program.messages()),
    };
    match output::explain(&why) {
        Some(text) => Err(Stop::Final(anyhow!("{why}").context(text))),
        None => Err(Stop::Encoder(why)),
    }
}

/// Renders everything and writes it to the encoder.
fn write_pictures(
    task: &Task,
    job: &Job,
    mut to: fs::File,
    total: i64,
    control: &Control,
) -> Result<Vec<String>> {
    let (w, h) = (job.frame.width, job.frame.height);
    let rgba = output::wants_rgba(job.settings);
    let gpu = stills::gpu()?;
    let mut renderer = Renderer::new(&gpu);
    let mut back = Readback::new(&gpu, w, h, if rgba { Pixels::Rgba } else { Pixels::Nv12 }, 4);
    let mut feed = frames::Feeder::new(&task.project, task.sequence, task.from, job.fps, total, job.frame);
    feed.transparent = job.settings.transparent && job.settings.can_be_transparent();
    feed.background = task.background;
    control.canceller().also(&feed.cancel);

    let (tx, rx) = bounded::<Vec<u8>>(4);
    let (give, free) = bounded::<Vec<u8>>(8);
    thread::scope(|s| {
        let writer = s.spawn(move || -> Result<()> {
            let mut shower = output::Shower { control: control.clone(), size: (w, h), rgba, last: None };
            for (n, data) in rx.iter().enumerate() {
                to.write_all(&data)?;
                shower.see(&data);
                control.advance(n as i64 + 1);
                let _ = give.try_send(data);
            }
            Ok(())
        });
        let send = |data: &[u8]| {
            let mut buf = free.try_recv().unwrap_or_default();
            buf.clear();
            buf.extend_from_slice(data);
            tx.send(buf).is_ok()
        };
        let made = (|| -> Result<bool> {
            while let Some((scene, frames)) = feed.next()? {
                control.go_on()?;
                let missing = std::cell::Cell::new(false);
                let get = |need: &qedit_render::Need| {
                    let f = frames::find(&frames, need);
                    missing.set(missing.get() | f.is_none());
                    f
                };
                let picture = renderer.render(&scene, &get, w, h);
                if missing.get() {
                    bail!("A picture is missing."); // rather no file than a wrong one
                }
                if back.full() && !back.pop(send)?.unwrap_or(true) {
                    return Ok(false);
                }
                back.push(picture);
            }
            while let Some(ok) = back.pop(send)? {
                if !ok {
                    return Ok(false);
                }
            }
            Ok(true)
        })();
        drop(tx);
        let written = writer.join().unwrap_or_else(|_| Err(anyhow!("The writer stopped.")));
        made?;
        written.map(|()| vec![])
    })
}

/// The sound store of the task, else the one that all players share.
fn sounds(task: &Task) -> Sounds {
    task.sounds.clone().unwrap_or_else(|| {
        let store = crate::engine::store();
        Arc::new(move |key| store.get(key))
    })
}

/// Sound of a task that is mixed when it is read, in order.
struct Mix {
    mixer: Mutex<Mixer>,
    first: i64,
    len: i64,
    control: Control,
    stop: AtomicBool,
}

impl Mix {
    fn new(task: &Task, first: i64, len: i64, control: &Control) -> Mix {
        let mut mixer = Mixer::new(sounds(task));
        mixer.set(task.project.clone(), task.sequence);
        Mix { mixer: Mutex::new(mixer), first, len, control: control.clone(), stop: AtomicBool::new(false) }
    }
}

impl Sound for Mix {
    fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool {
        self.stop.fetch_or(self.control.cancelled(), Relaxed);
        let (at, mut m) = (self.first + at, self.mixer.lock());
        m.wait(at, at + out.len() as i64);
        m.mix(at, out, None)
    }
    fn wait(&self, _: i64) {}
    fn len(&self) -> Option<i64> {
        Some(self.len)
    }
}

/// Decibels to add for a loudness; None if there is nothing to be heard.
fn gain(task: &Task, target: f64, control: &Control, notes: &mut Vec<String>) -> Result<Option<f64>> {
    control.say("Measuring the loudness");
    let first = task.from.samples(RATE);
    let mix = Mix::new(task, first, task.to.samples(RATE) - first, control);
    let l = loudness::measure(&mix, Time::ZERO, task.to - task.from, &mix.stop);
    control.canceller().check()?;
    match l?.integrated {
        Some(now) => Ok(Some((target - now).clamp(-40.0, 30.0))),
        None => {
            notes
                .push("It is too quiet or too short to measure its loudness, so that wasn't changed.".into());
            Ok(None)
        }
    }
}

/// Mixes and writes the sound; the result are things the user should know.
fn write_sound(
    task: &Task,
    mut to: fs::File,
    first: i64,
    samples: i64,
    control: &Control,
    alone: bool,
) -> Result<Vec<String>> {
    let mix = Mix::new(task, first, samples, control);
    let mut block = vec![[0f32; 2]; 4800];
    let mut bytes: Vec<u8> = Vec::with_capacity(block.len() * 8);
    let (mut at, mut whole) = (0, true);
    while at < samples {
        if alone {
            control.go_on()?;
        }
        let n = block.len().min((samples - at) as usize);
        whole &= mix.read(at, &mut block[..n]);
        bytes.clear();
        block[..n].iter().flatten().for_each(|v| bytes.extend(v.to_le_bytes()));
        to.write_all(&bytes)?;
        at += n as i64;
        if alone {
            control.advance(at);
        }
        control.canceller().check()?;
    }
    if !alone {
        to.sync_all().ok(); // see SideInput::open
    }
    let lost = "Some sound couldn't be read and is silent.".to_owned();
    Ok(if whole { vec![] } else { vec![lost] })
}

/// Pictures a second and more for people: "1080p60".
pub fn size_name(f: &Frame, fps: Fps) -> String {
    format!("{} x {}, {} fps", f.width, f.height, fps.label())
}
