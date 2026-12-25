//! What the rest of the program sees, and the clock.
use crate::director::Director;
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, unbounded};
use image::RgbaImage;
use parking_lot::{Condvar, Mutex, RwLock};
use qedit_audio::{Meters, Mixer, Output};
use qedit_core::{Fps, Project, Rect, SeqId, Sequence, Time};
use qedit_media::PcmStore;
use qedit_render::Gpu;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The size the preview is decoded and drawn at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// As large as it is shown; smaller while playing if the computer can't keep up.
    #[default]
    Auto,
    /// As large as the sequence, a half and a quarter of that.
    Full,
    Half,
    Quarter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub quality: Quality,
    /// Memory for decoded pictures, in bytes.
    pub cache: usize,
    /// The graphics card may decode where that is quicker.
    pub hardware: bool,
    /// Plays the small copies of files that have one. A standing picture always comes from the original.
    pub proxies: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { quality: Quality::Auto, cache: 2 << 30, hardware: true, proxies: true }
    }
}

/// A texture that finished pictures are drawn into, used again and again. `id` stays the same, so that a program needs to
/// register each only once.
#[derive(Debug)]
pub struct Surface {
    pub id: u64,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}

/// A finished picture. Its surface isn't drawn over while somebody holds it.
#[derive(Clone, Debug)]
pub struct Picture {
    pub surface: Arc<Surface>,
    /// The frame of the sequence it shows.
    pub time: Time,
    /// The part of the sequence's frame it shows, see [`Engine::set_view`].
    pub part: Rect,
    /// False: something softer or a neighbouring picture that is replaced as soon as the right one is there.
    pub exact: bool,
    /// Counts up: another number is another picture.
    pub number: u64,
}

/// How well it goes.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Pictures shown and left out since playing started.
    pub shown: u32,
    pub dropped: u32,
    /// From opening a file until its first picture, and for every further one, in ms.
    pub open_ms: f32,
    pub decode_ms: f32,
    /// To put a picture together, in ms.
    pub render_ms: f32,
    /// Seconds decoded ahead of the playhead.
    pub buffered: f32,
    /// Bytes of decoded pictures in memory, and at most.
    pub cache: (usize, usize),
    pub decoders: usize,
    /// How far Auto went down: 0 = as shown, 1 = half, 2 = a quarter.
    pub lowered: u8,
    /// From the last seek until some and until the exact picture was there, in ms.
    pub rough_ms: f32,
    pub seek_ms: f32,
    /// From the last play() until it moved, in ms.
    pub start_ms: f32,
    pub size: (u32, u32),
}

/// What is to be shown and since when.
pub(crate) struct Clock {
    pub project: Arc<Project>,
    pub seq: SeqId,
    pub playing: bool,
    /// The sound has started, so time passes.
    pub sounding: bool,
    /// The position while it doesn't, and where the sound started.
    pub at: Time,
    pub rate: f64,
    pub until: Option<Time>,
    range: Option<(Time, Time)>,
    /// The range that is repeated, if the playhead gets there.
    pub looped: Option<(Time, Time)>,
    pub end: Time,
    /// Counts what was asked for; pictures of earlier runs are out of date.
    pub run: u64,
    /// How often the loop has started over.
    pub seg: u32,
    pub asked: Instant,
}

impl Clock {
    pub fn sequence(&self) -> &Sequence {
        self.project.sequence(self.seq).unwrap_or_else(|| self.project.seq())
    }
    pub fn fps(&self) -> Fps {
        self.sequence().fps
    }
    /// Where playing ends that has got to `at`.
    fn set_end(&mut self, at: Time) {
        let s = self.sequence();
        let (from, to) = s.range();
        let whole = if at >= from && at < to { to } else { s.end() };
        self.looped = self.range.filter(|r| r.1 > r.0 && at < r.1 && self.rate > 0.0 && self.until.is_none());
        self.end = self.looped.map(|r| r.1).or(self.until).unwrap_or(whole);
    }
    /// Seconds until a frame is due, negative when it is past; it stays until the next one is.
    pub fn due_in(&self, seg: u32, frame: i64, pos: Time) -> f64 {
        if !self.sounding {
            return f64::MAX;
        }
        if seg != self.seg {
            return if seg < self.seg { -1.0 } else { (self.end - pos).secs() / self.rate + 1e-3 };
        }
        let fps = self.fps();
        if self.rate > 0.0 {
            (fps.time(frame) - pos).secs() / self.rate
        } else {
            (pos - fps.time(frame + 1)).secs() / -self.rate + 1e-6
        }
    }
}

/// A picture that waits for its moment.
pub(crate) struct Next {
    pub run: u64,
    pub seg: u32,
    pub frame: i64,
    pub picture: Picture,
}

#[derive(Default)]
pub(crate) struct Screen {
    pub queue: VecDeque<Next>,
    pub current: Option<Picture>,
}

/// Locks are taken in the order of the fields.
pub(crate) struct Shared {
    pub clock: Mutex<Clock>,
    pub screen: Mutex<Screen>,
    pub output: RwLock<Output>,
    pub stats: Mutex<Stats>,
    /// Wakes the thread that shows pictures.
    pub beat: Condvar,
    pub on_frame: Box<dyn Fn() + Send + Sync>,
    quit: AtomicBool,
}

impl Shared {
    pub fn position(&self, c: &Clock) -> Time {
        if !c.sounding {
            return c.at;
        }
        let p = self.output.read().position();
        if c.rate > 0.0 { p.min(c.end) } else { p }
    }

    /// Makes the newest picture that is due the current one. Returns whether that changed something and in how many
    /// seconds the next one is due.
    fn advance(&self, c: &Clock, pos: Time) -> (bool, f64) {
        let mut s = self.screen.lock();
        let mut changed = false;
        while let Some(n) = s.queue.front() {
            if n.run == c.run {
                let left = c.due_in(n.seg, n.frame, pos);
                if left > 0.0 {
                    return (changed, left);
                }
                changed = true;
            }
            let next = s.queue.pop_front();
            if changed && let Some(n) = next {
                s.current = Some(n.picture);
            }
        }
        (changed, 0.005)
    }

    /// Shows a picture at once.
    pub fn show(&self, p: Picture) {
        self.screen.lock().current = Some(p);
        (self.on_frame)();
    }
}

pub(crate) enum Msg {
    /// The clock was set to something else.
    Go,
    /// The project has changed; or it is another one.
    Project {
        other: bool,
    },
    View((u32, u32), Option<Rect>),
    Options(Options),
    /// A picture was decoded, or one was shown.
    Frame,
    Quit,
}

/// Plays a sequence. Nothing here blocks, except `snapshot`.
pub struct Engine {
    s: Arc<Shared>,
    tx: Sender<Msg>,
    threads: Vec<JoinHandle<()>>,
    gpu: Gpu,
    store: Arc<PcmStore>,
}

/// All engines share their decoded sound; when the last one is gone, its decoders are, too.
pub(crate) fn store() -> Arc<PcmStore> {
    static ONE: Mutex<Weak<PcmStore>> = Mutex::new(Weak::new());
    let mut one = ONE.lock();
    one.upgrade().unwrap_or_else(|| {
        let new = Arc::new(PcmStore::new());
        *one = Arc::downgrade(&new);
        new
    })
}

fn mixer(store: &Arc<PcmStore>) -> Mixer {
    let store = store.clone();
    Mixer::new(Arc::new(move |key| store.get(key)))
}

impl Engine {
    /// Shows `project` at its start. `sound`: where it is heard; [`Output::silent`] for none. `on_frame` is called from
    /// another thread whenever there is another picture or playing has ended: the interface should then draw itself.
    pub fn new(
        gpu: &Gpu,
        project: Arc<Project>,
        sound: Output,
        options: Options,
        on_frame: impl Fn() + Send + Sync + 'static,
    ) -> Result<Engine> {
        let store = store();
        let seq = project.active;
        sound.set_mixer(mixer(&store));
        sound.set(project.clone(), seq);
        let clock = Clock {
            project,
            seq,
            playing: false,
            sounding: false,
            at: Time::ZERO,
            rate: 1.0,
            until: None,
            range: None,
            looped: None,
            end: Time::ZERO,
            run: 0,
            seg: 0,
            asked: Instant::now(),
        };
        let s = Arc::new(Shared {
            clock: Mutex::new(clock),
            screen: Mutex::default(),
            output: RwLock::new(sound),
            stats: Mutex::default(),
            beat: Condvar::new(),
            on_frame: Box::new(on_frame),
            quit: AtomicBool::new(false),
        });
        let (tx, rx) = unbounded();
        let mut e = Engine { s: s.clone(), tx: tx.clone(), threads: vec![], gpu: gpu.clone(), store };
        e.start("director", {
            let (gpu, s, tx) = (gpu.clone(), s.clone(), tx.clone());
            move || Director::new(&gpu, s, rx, tx, options).run()
        })?;
        e.start("pictures", move || show(&s, &tx))?;
        Ok(e)
    }
    fn start(&mut self, name: &str, f: impl FnOnce() + Send + 'static) -> Result<()> {
        let t =
            thread::Builder::new().name(name.into()).spawn(f).context("The preview couldn't be started")?;
        self.threads.push(t);
        Ok(())
    }
    fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }
    fn tell_sound(&self, c: &Clock) {
        self.s.output.read().set(c.project.clone(), c.seq);
    }

    /// The project after a change. Cheap; what was decoded stays, and playing goes on.
    pub fn set_project(&self, p: Arc<Project>) {
        let mut c = self.s.clock.lock();
        if Arc::ptr_eq(&c.project, &p) {
            return;
        }
        c.project = p;
        if c.playing {
            let at = self.s.position(&c);
            c.set_end(at);
        }
        self.tell_sound(&c);
        self.send(Msg::Project { other: false });
    }
    /// Another project: stops, goes to its start and forgets the pictures of the old one.
    pub fn open_project(&self, p: Arc<Project>) {
        let mut c = self.s.clock.lock();
        self.s.output.read().stop();
        (c.seq, c.project, c.range) = (p.active, p, None);
        (c.playing, c.sounding, c.at, c.run, c.asked) = (false, false, Time::ZERO, c.run + 1, Instant::now());
        self.tell_sound(&c);
        self.send(Msg::Project { other: true });
    }
    /// Shows another sequence of the project, at `at`.
    pub fn set_sequence(&self, seq: SeqId, at: Time) {
        let mut c = self.s.clock.lock();
        self.s.output.read().stop();
        (c.seq, c.range) = (seq, None);
        (c.playing, c.sounding, c.at, c.run, c.asked) = (false, false, at, c.run + 1, Instant::now());
        self.tell_sound(&c);
        self.send(Msg::Project { other: false });
    }
    pub fn sequence(&self) -> SeqId {
        self.s.clock.lock().seq
    }

    /// Goes to `t`; while playing it goes on from there.
    pub fn seek(&self, t: Time) {
        let mut c = self.s.clock.lock();
        let t = t.max(Time::ZERO);
        if !c.playing && c.at == t {
            return;
        }
        if c.playing {
            self.s.output.read().stop();
        }
        (c.at, c.sounding, c.seg, c.run, c.asked) = (t, false, 0, c.run + 1, Instant::now());
        c.set_end(t);
        self.send(Msg::Go);
    }
    /// A short bit of the sound at `t`, while standing.
    pub fn scrub_sound(&self, t: Time) {
        if !self.playing() {
            self.s.output.read().scrub(t);
        }
    }
    /// Plays from the current position: 1 = normal, 2 = twice as fast, negative = backwards. Ends at `until`, else at the out
    /// mark or the end of the sequence.
    pub fn play(&self, rate: f64, until: Option<Time>) {
        let mut c = self.s.clock.lock();
        if rate == 0.0 || c.playing && (c.rate, c.until) == (rate, until) {
            return;
        }
        let at = self.s.position(&c);
        if c.playing {
            self.s.output.read().stop();
        }
        (c.at, c.rate, c.until, c.playing, c.sounding) = (at, rate, until, true, false);
        (c.seg, c.run, c.asked) = (0, c.run + 1, Instant::now());
        c.set_end(at);
        self.send(Msg::Go);
    }
    /// Stops on the frame that is seen.
    pub fn pause(&self) {
        let mut c = self.s.clock.lock();
        if !c.playing {
            return;
        }
        let at = c.fps().floor(self.s.position(&c));
        self.s.output.read().stop();
        (c.at, c.playing, c.sounding, c.run, c.asked) = (at, false, false, c.run + 1, Instant::now());
        self.send(Msg::Go);
        drop(c);
        (self.s.on_frame)(); // the meters have fallen
    }
    pub fn playing(&self) -> bool {
        self.s.clock.lock().playing
    }
    pub fn rate(&self) -> f64 {
        self.s.clock.lock().rate
    }
    /// What is heard right now; while standing the time of the picture.
    pub fn position(&self) -> Time {
        self.s.position(&self.s.clock.lock())
    }
    /// Playing starts over at the first time when it reaches the second one. None = it ends at the end.
    pub fn loop_range(&self, range: Option<(Time, Time)>) {
        let mut c = self.s.clock.lock();
        if c.range == range {
            return;
        }
        c.range = range;
        if c.playing {
            let at = self.s.position(&c);
            c.set_end(at);
            self.send(Msg::Project { other: false });
        }
    }

    pub fn set_options(&self, o: Options) {
        self.send(Msg::Options(o));
    }
    /// How large the picture is shown, in pixels of the screen, and which part of the frame (in pixels of the sequence) if it
    /// isn't all of it: a viewer that is zoomed in.
    pub fn set_view(&self, size: (u32, u32), part: Option<Rect>) {
        self.send(Msg::View(size, part));
    }
    /// The picture that belongs to what is heard now, or the last one there was. None only before the first one.
    pub fn frame(&self) -> Option<Picture> {
        let c = self.s.clock.lock();
        let (changed, _) = self.s.advance(&c, self.s.position(&c));
        if changed {
            self.send(Msg::Frame);
        }
        self.s.screen.lock().current.clone()
    }
    /// Levels of what is heard now; empty while standing.
    pub fn meters(&self) -> Meters {
        self.s.output.read().meters()
    }
    /// Volume of the preview (1 = as it is mixed), and silence.
    pub fn set_volume(&self, volume: f32, mute: bool) {
        let o = self.s.output.read();
        o.set_volume(volume);
        o.set_mute(mute);
    }
    /// Plays on another device from now on.
    pub fn set_sound(&self, sound: Output) {
        sound.set_mixer(mixer(&self.store));
        self.pause();
        let c = self.s.clock.lock();
        sound.set(c.project.clone(), c.seq);
        *self.s.output.write() = sound;
    }
    /// The sound output in use; None if there is no sound.
    pub fn sound_device(&self) -> Option<String> {
        self.s.output.read().device()
    }
    /// When the first sample of this playback was heard, to line up a recording with it.
    pub fn started_at(&self) -> Option<Instant> {
        self.s.output.read().started_at()
    }
    pub fn stats(&self) -> Stats {
        self.s.stats.lock().clone()
    }
    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }
    /// The picture at `t` from the original files, see [`crate::snapshot`]. Waits for it.
    pub fn snapshot(&self, t: Time, width: u32, height: u32) -> Result<RgbaImage> {
        let (p, seq) = {
            let c = self.s.clock.lock();
            (c.project.clone(), c.seq)
        };
        crate::snapshot(&self.gpu, &p, seq, t, width, height)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.s.quit.store(true, SeqCst);
        self.send(Msg::Quit);
        drop(self.s.clock.lock());
        self.s.beat.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Shows every picture when its time has come, starts loops over and notices the end.
fn show(s: &Shared, tx: &Sender<Msg>) {
    let mut told = Instant::now();
    while !s.quit.load(SeqCst) {
        let mut c = s.clock.lock();
        if !(c.playing && c.sounding) {
            if !s.quit.load(SeqCst) {
                s.beat.wait(&mut c);
            }
            continue;
        }
        let pos = s.position(&c);
        if if c.rate > 0.0 { pos >= c.end } else { pos <= Time::ZERO } {
            if let Some((from, _)) = c.looped {
                s.output.read().play(from, c.rate);
                (c.at, c.seg) = (from, c.seg + 1);
                // a playhead that came from before the loop is inside of it now
                c.set_end(from);
                continue;
            }
            s.output.read().stop();
            (c.at, c.playing, c.sounding, c.run) = (pos, false, false, c.run + 1);
            drop(c);
            let _ = tx.send(Msg::Go);
            (s.on_frame)();
            continue;
        }
        let (changed, next) = s.advance(&c, pos);
        drop(c);
        if changed || told.elapsed() > Duration::from_millis(50) {
            let _ = tx.send(Msg::Frame);
            (s.on_frame)();
            told = Instant::now();
        }
        // unlike waiting for a signal, this is exact to less than a millisecond
        thread::sleep(Duration::from_secs_f64(next.clamp(0.0005, 0.008)));
    }
}

pub(crate) type Messages = Receiver<Msg>;
