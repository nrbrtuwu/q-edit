//! Decoders that run ahead of what is shown, each a "lane": one FFmpeg that delivers the pictures of one file in even
//! steps. What is wanted is given as a list of moments; a lane that will get to a picture soon goes on, else a new one is
//! opened there. So playing, stepping, dragging the playhead and cuts are all the same thing here.
use crate::frames::{Frames, Key, Numbers};
use parking_lot::{Condvar, Mutex};
use qedit_core::{ClipId, Fps, Media, MediaId, MediaKind, Project, SeqId, TICKS, Time};
use qedit_media::{Cancel, Frame, FrameSpec, FrameStream, Layout};
use qedit_render::{Need, scene};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::*};
use std::thread;
use std::time::{Duration, Instant};

/// This many pictures ahead it is quicker to go on decoding than to start again.
const REACH: i64 = 48;
/// Pictures a lane has ready long before its clip starts.
const WARM: i64 = 5;
const MOST_LANES: usize = 24;
/// So many are opened at the same time for clips that come later: until its first picture a decoder takes all the computer
/// has, and the one that is needed first should get it.
const MOST_OPENING: usize = 4;
/// So many of them for small pictures, at the same time.
const MOST_ROUGH: usize = 3;
/// Pixels of the small pictures that make dragging the playhead smooth.
const ROUGH: f64 = 480.0 * 270.0 * 1.2;

/// A picture that is to be shown.
#[derive(Clone, Debug)]
pub(crate) struct Want {
    pub key: Key,
    pub size: (u32, u32),
    pub clip: ClipId,
    media: MediaId,
    source: Time,
    /// Every picture of the file is needed, one after the other.
    each: bool,
}

/// One moment that will be shown.
#[derive(Clone, Debug)]
pub(crate) struct Tick {
    /// How many times playing has started over at the loop's end by then.
    pub seg: u32,
    pub frame: i64,
    pub wants: Vec<Want>,
}

/// How pictures are to be decoded.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Use {
    /// As good as they are shown.
    Sharp,
    /// The same, from the small copies if there are any.
    Playing,
    /// Small, and only with what the computer has to spare.
    Rough,
}

pub(crate) struct Job<'a> {
    pub ticks: &'a [Tick],
    /// So many are decoded in full; for later ones the decoders only get ready.
    pub near: usize,
    /// Moments a second, at normal speed.
    pub fps: Fps,
    pub what: Use,
}

pub(crate) struct Feeder {
    pub frames: Arc<Mutex<Frames>>,
    lanes: Vec<Lane>,
    notify: Arc<dyn Fn() + Send + Sync>,
    times: Arc<Times>,
    pub hardware: bool,
    pub proxies: bool,
}

/// Running averages, in microseconds.
#[derive(Default)]
struct Times {
    first: AtomicU32,
    next: AtomicU32,
}

fn average(to: &AtomicU32, t: Instant) {
    let (new, old) = (t.elapsed().as_micros() as u32, to.load(Relaxed));
    to.store(if old == 0 { new } else { old - old / 16 + new / 16 }, Relaxed);
}

impl Feeder {
    /// `notify` is called from other threads whenever a picture is there.
    pub fn new(limit: usize, notify: Arc<dyn Fn() + Send + Sync>) -> Feeder {
        let frames = Arc::new(Mutex::new(Frames::new(limit)));
        Feeder { frames, lanes: vec![], notify, times: Arc::default(), hardware: true, proxies: true }
    }

    /// The pictures seen at `t`, for a sequence drawn `k` times its size.
    pub fn wants(&self, p: &Project, seq: SeqId, t: Time, k: f64, what: Use) -> Vec<Want> {
        scene(p, seq, t).needs().iter().filter_map(|n| self.want(p, n, k, what)).collect()
    }

    /// None if there is nothing to decode: the file is missing, or empty.
    pub fn want(&self, p: &Project, need: &Need, k: f64, what: Use) -> Option<Want> {
        let m = p.media(need.media).filter(|m| !m.offline && m.info.width > 0 && m.info.height > 0)?;
        let (w, h) = (m.info.width as f64, m.info.height as f64);
        let share = (need.size.0.abs() * k / w).max(need.size.1.abs() * k / h);
        // in steps, so that a zoom doesn't start a new decoder for every pixel
        let mut f = 1.0f64;
        while f > 0.1 && f / 2.0 >= share * 0.9 {
            f /= 2.0;
        }
        while what == Use::Rough && w * h * f * f > ROUGH {
            f /= 2.0;
        }
        if what != Use::Sharp && self.proxies && m.proxy.is_some() {
            f = f.min(qedit_media::proxy_size(&m.info).0 as f64 / w);
        }
        let size = |v: f64| ((v * f).round() as u32).max(2);
        Some(Want {
            key: Numbers::of(m).key(need.source),
            size: (size(w), size(h)),
            clip: need.clip,
            media: need.media,
            source: need.source,
            each: need.each,
        })
    }

    /// Bytes of the pictures of one moment.
    pub fn bytes(t: &Tick) -> usize {
        t.wants.iter().map(|w| Frame::bytes(w.size.0, w.size.1, Layout::Yuv420)).sum()
    }

    /// Sets the decoders to work on what is wanted, the most important first. What nobody has asked for during `keep` is
    /// closed; until then it waits, in case it goes on there.
    pub fn assign(&mut self, p: &Project, jobs: &[Job], keep: Duration) {
        let frames = self.frames.clone();
        let frames = frames.lock();
        self.lanes.retain(|l| !l.gate.done.load(Acquire));
        let mut made: Vec<i64> = self.lanes.iter().map(|l| l.gate.made.load(Acquire)).collect();
        // the last picture wanted of every lane; None = it isn't needed
        let mut until: Vec<Option<i64>> = vec![None; made.len()];
        for job in jobs {
            for (i, tick) in job.ticks.iter().enumerate() {
                for w in &tick.wants {
                    let there = match job.what {
                        Use::Rough => frames.has_any(w.key),
                        _ => frames.has(w.key, w.size),
                    };
                    if there || frames.broken(w.key.file) {
                        continue;
                    }
                    let fits =
                        |l: &Lane| job.what == Use::Rough || l.size.0 >= w.size.0 && l.size.1 >= w.size.1;
                    let found = (0..self.lanes.len()).filter(|n| fits(&self.lanes[*n])).find_map(|n| {
                        let slot = self.lanes[n].slot(w).filter(|s| *s >= made[n])?;
                        let at = made[n].max(until[n].map_or(0, |u| u + 1));
                        (slot - at <= REACH).then_some((n, slot))
                    });
                    let (n, slot) = found.unwrap_or_else(|| {
                        let opening =
                            || (0..made.len()).filter(|n| made[*n] == 0 && until[*n].is_some()).count();
                        if i >= job.near && opening() >= MOST_OPENING {
                            return (usize::MAX, 0);
                        }
                        let rough = || self.lanes.iter().filter(|l| l.spec.background).count();
                        if self.lanes.len() >= MOST_LANES || job.what == Use::Rough && rough() >= MOST_ROUGH {
                            return (usize::MAX, 0);
                        }
                        let Some(lane) = self.open(p, job, i, w) else { return (usize::MAX, 0) };
                        let slot = if w.each { lane.slot(w).unwrap_or(0) } else { 0 };
                        self.lanes.push(lane);
                        made.push(0);
                        until.push(None);
                        (self.lanes.len() - 1, slot)
                    });
                    if let Some(u) = until.get_mut(n) {
                        let slot = if i < job.near || slot < WARM { slot } else { -1 };
                        *u = Some(u.unwrap_or(-1).max(slot));
                    }
                }
            }
        }
        let now = Instant::now();
        for (l, u) in self.lanes.iter_mut().zip(&until) {
            l.gate.want(u.unwrap_or(-1));
            if u.is_some() {
                l.used = now;
            }
        }
        // a full house: what isn't needed right now makes room for what is
        let keep = if self.lanes.len() >= MOST_LANES { Duration::ZERO } else { keep };
        self.lanes.retain(|l| now - l.used <= if l.spec.background { Duration::ZERO } else { keep });
    }

    /// Whether a picture is there or a lane that has begun will get to it soon.
    pub fn at_hand(&self, w: &Want) -> bool {
        let frames = self.frames.lock();
        frames.has(w.key, w.size)
            || frames.broken(w.key.file)
            || self.lanes.iter().any(|l| {
                let made = l.gate.made.load(Acquire);
                let soon = |s: i64| s >= made && s - made <= REACH;
                made > 0 && l.size.0 >= w.size.0 && l.slot(w).is_some_and(soon)
            })
    }

    pub fn lanes(&self) -> usize {
        self.lanes.len()
    }
    /// Milliseconds until a new decoder's first picture and for each one after it.
    pub fn times(&self) -> (f32, f32) {
        (self.times.first.load(Relaxed) as f32 / 1e3, self.times.next.load(Relaxed) as f32 / 1e3)
    }
    /// Ends all decoders.
    pub fn close(&mut self) {
        self.lanes.clear();
    }

    fn open(&self, p: &Project, job: &Job, i: usize, w: &Want) -> Option<Lane> {
        let m = p.media(w.media)?;
        // where the same clip is in the moments after this one
        let (mut path, mut size) = (vec![w.source], w.size);
        for t in job.ticks[i + 1..].iter().take(40).take_while(|t| t.seg == job.ticks[i].seg) {
            let Some(n) = t.wants.iter().find(|n| n.clip == w.clip && n.key.file == w.key.file) else {
                break;
            };
            path.push(n.source);
            size = (size.0.max(n.size.0), size.1.max(n.size.1));
        }
        let proxy = self.proxies && job.what != Use::Sharp;
        let spec = FrameSpec {
            hw: self.hardware,
            background: job.what == Use::Rough,
            ..FrameSpec::of(m, proxy, w.source, job.fps, size)
        };
        let next = job.ticks.get(i + 1).map_or(1, |t| t.frame - job.ticks[i].frame);
        let steps = if w.each { None } else { steps(m, &path, job.fps) };
        let spec = match steps {
            None if w.each => {
                // slow motion may stay between the same two pictures for longer than it is looked ahead
                let back = path.iter().find(|t| **t != w.source).map_or_else(
                    || {
                        p.sequences.iter().find_map(|s| s.clip(w.clip)).is_some_and(|c| c.reversed)
                            != (next < 0)
                    },
                    |t| *t < w.source,
                );
                let pair = job.ticks[i].wants.iter().filter(|n| n.clip == w.clip && n.media == w.media);
                let start = if back { pair.map(|n| n.source).max() } else { None };
                FrameSpec {
                    start: start.unwrap_or(w.source),
                    fps: m.info.fps.unwrap_or_default(),
                    reversed: back,
                    ..spec
                }
            }

            Some((speed, reversed)) => FrameSpec { speed, reversed, ..spec },
            None => along(p, w.clip, &path, next, &spec).unwrap_or_else(|| FrameSpec {
                fps: m.info.fps.unwrap_or_default(),
                reversed: path.last() < path.first(),
                ..spec
            }),
        };
        let l = Lane {
            numbers: Numbers::of(m),
            size,
            image: m.kind == MediaKind::Image,
            spec: spec.clone(),
            gate: Arc::default(),
            used: Instant::now(),
        };
        let (gate, frames, notify) = (l.gate.clone(), self.frames.clone(), self.notify.clone());
        let (numbers, image, times) = (l.numbers, l.image, self.times.clone());
        let work = move || {
            if let Err(e) = decode(&spec, numbers, image, &gate, &frames, &notify, &times)
                && !gate.cancel.cancelled()
            {
                log::warn!("{}: {e:#}", spec.path.file_name().unwrap_or_default().to_string_lossy());
                frames.lock().fail(numbers.file);
            }
            gate.done.store(true, Release);
            notify();
        };
        match thread::Builder::new().name("decoder".into()).spawn(work) {
            Ok(_) => Some(l),
            Err(e) => {
                log::error!("{e}");
                None
            }
        }
    }
}

/// The even steps in which a clip runs through its file: speed, and whether it goes backwards. None when the steps aren't
/// even: its speed changes, or it is in a sequence with another frame rate inside of this one.
fn steps(m: &Media, path: &[Time], fps: Fps) -> Option<(f64, bool)> {
    let mut n = path.len() - 1;
    // the end may stand still on the last picture
    while n >= 1 {
        let per = (path[n] - path[0]).0 as f64 / n as f64;
        let even =
            |(k, t): (usize, &Time)| ((*t - path[0]).0 as f64 - per * k as f64).abs() < TICKS as f64 / 5000.0;
        if per != 0.0 && path[..=n].iter().enumerate().all(even) {
            let speed = per.abs() / TICKS as f64 * fps.as_f64();
            let round = (speed * 1e4).round() / 1e4;
            return Some((if (round - speed).abs() < 1e-5 { round } else { speed }, per < 0.0));
        }
        n = if n > 4 { n / 2 } else { 0 };
    }
    (m.kind == MediaKind::Image).then_some((1.0, false))
}

/// A clip whose speed changes: the decoder follows its curve. `next` is how many frames of the timeline are between two
/// moments. None if that isn't the way it goes, or if the curve is too long for a command.
fn along(p: &Project, clip: ClipId, path: &[Time], next: i64, spec: &FrameSpec) -> Option<FrameSpec> {
    let clip = p.sequences.iter().find_map(|s| s.clip(clip)).filter(|c| !c.ramp.is_empty())?;
    let warp = clip.warp();
    if next == 0 || path.len() < 3 || warp.pieces().len() > qedit_media::MOST_PIECES {
        return None;
    }
    let fps = Fps::new(spec.fps.num, spec.fps.den * next.unsigned_abs() as u32);
    let reversed = clip.reversed != (next < 0);
    let spec = FrameSpec { fps, reversed, warp: Some(Arc::new(warp)), ..spec.clone() };
    let near = |(k, t): (usize, &Time)| (*t - spec.time(k as i64)).abs().0 < TICKS / 5000;
    let good = path.iter().enumerate().take_while(|x| near(*x)).count();
    (good >= 3 && good * 2 >= path.len()).then_some(spec)
}

struct Lane {
    numbers: Numbers,
    size: (u32, u32),
    image: bool,
    spec: FrameSpec,
    gate: Arc<Gate>,
    used: Instant,
}

/// What a lane and its thread share.
#[derive(Default)]
struct Gate {
    /// Number of the last picture wanted.
    want: Mutex<Option<i64>>,
    more: Condvar,
    /// Pictures delivered.
    made: AtomicI64,
    /// Nothing more comes.
    done: AtomicBool,
    cancel: Cancel,
}

impl Gate {
    fn want(&self, n: i64) {
        *self.want.lock() = Some(n);
        self.more.notify_one();
    }
}

impl Lane {
    /// Which of its pictures is the wanted one.
    fn slot(&self, w: &Want) -> Option<i64> {
        if w.key.file != self.numbers.file {
            return None;
        }
        if self.image {
            return Some(0);
        }
        let n = self.spec.number(w.source).round() as i64;
        [n, n - 1, n + 1].into_iter().find(|n| *n >= 0 && self.numbers.key(self.spec.time(*n)) == w.key)
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.gate.cancel.cancel();
        // the lock makes sure that the thread is either before its check or waiting
        drop(self.gate.want.lock());
        self.gate.more.notify_one();
    }
}

fn decode(
    spec: &FrameSpec,
    numbers: Numbers,
    image: bool,
    gate: &Gate,
    frames: &Mutex<Frames>,
    notify: &Arc<dyn Fn() + Send + Sync>,
    times: &Times,
) -> anyhow::Result<()> {
    let begin = Instant::now();
    gate.cancel.check()?;
    let mut stream = FrameStream::open(spec)?;
    gate.cancel.also(&stream.stopper());
    let (mut n, mut last) = (0, None);
    loop {
        let mut want = gate.want.lock();
        while want.is_none_or(|w| w < n) && !gate.cancel.cancelled() {
            gate.more.wait(&mut want);
        }
        drop(want);
        gate.cancel.check()?;
        let t = Instant::now();
        let Some(f) = stream.next() else {
            anyhow::bail!("{}", stream.error().unwrap_or("no picture"));
        };
        average(if n == 0 { &times.first } else { &times.next }, if n == 0 { begin } else { t });
        let key = numbers.key(spec.time(n));
        if last != Some(key) {
            frames.lock().put(key, f);
        }
        last = Some(key);
        n += 1;
        // after put(): whoever sees this number finds the picture
        gate.made.store(n, Release);
        notify();
        if image {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::MediaInfo;

    #[test]
    fn even_steps_are_found() {
        let info = MediaInfo { fps: Some(Fps::new(60, 1)), ..Default::default() };
        let m = crate::testing::media(1, "a.mp4", MediaKind::Video, info);
        let fps = Fps::new(30, 1);
        let path = |f: &dyn Fn(i64) -> Time| (0..41).map(f).collect::<Vec<_>>();
        let at = Time::from_secs(3.0);
        assert_eq!(steps(&m, &path(&|n| at + fps.time(n).scale(1.5)), fps), Some((1.5, false)));
        assert_eq!(steps(&m, &path(&|n| at - fps.time(n).scale(0.3)), fps), Some((0.3, true)));
        // it stops at the end of the file
        assert_eq!(steps(&m, &path(&|n| at + fps.time(n.min(20))), fps), Some((1.0, false)));
        // every picture twice, as in a slower sequence inside of this one
        assert_eq!(steps(&m, &path(&|n| at + fps.time(n / 2)), fps), None);
        assert_eq!(steps(&m, &[at], fps), None);
    }
}
