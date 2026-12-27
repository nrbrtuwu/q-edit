//! Thumbnails and waveforms for the interface: made in the background, what is on screen first, and
//! kept on disk.
use crate::store::sound_filters;
use crate::stream::one;
use crate::{Cancel, Frame, FrameSpec, FrameStream, Layout, Program, RATE, cache, ffmpeg};
use anyhow::{Context, Result, bail};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use parking_lot::{Condvar, Mutex};
use qedit_core::{Fps, Media, MediaKind, TICKS, Time, paths};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{mem, thread};

/// A small picture, ready for the screen: RGBA, alpha not multiplied in.
#[derive(Debug)]
pub struct Picture {
    /// Different for every picture: what textures are kept by.
    pub id: u64,
    /// The time in the file it was asked for.
    pub time: Time,
    /// Only the last key picture before that time: shown until the right one is there, or in overviews.
    pub rough: bool,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Thumbnails are taken at whole multiples of 1/32 s, so that different zoom levels share them.
const UNIT: i64 = TICKS / 32;
/// From this distance on (4 s), the last key picture before a time is good enough to stay.
const FAR: i64 = 128;
/// Heights thumbnails are made in; the third kind is the poster.
const HEIGHTS: [u32; 2] = [90, 200];
const POSTER: usize = 2;
/// Decoded pictures kept in memory, in bytes.
const MOST: usize = 96 << 20;
/// What wasn't asked for again for so long while other things were is off the screen by now.
const STALE: Duration = Duration::from_millis(1500);

/// Gives out what is ready at once and asks for the rest; safe to call for everything on screen in
/// every frame. Dropping it stops all work.
pub struct Art(Arc<Inner>);

struct Inner {
    dir: PathBuf,
    state: Mutex<State>,
    wake: Condvar,
    stop: Cancel,
    notify: Box<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct State {
    files: HashMap<PathBuf, Entry>,
    /// Missing pictures and when they were last asked for; and those being made.
    wanted: HashMap<Want, Instant>,
    busy: HashMap<Want, Instant>,
    /// Missing waveforms, the newest last.
    waves: Vec<(PathBuf, u32)>,
    latest: Option<Instant>,
    clock: u64,
    bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Want {
    path: PathBuf,
    /// Index into HEIGHTS, or POSTER.
    size: usize,
    /// In UNITs.
    at: i64,
    /// Distance to the next one, in UNITs.
    grid: i64,
    /// Otherwise the last key picture before it will do.
    exact: bool,
}

struct Entry {
    media: Arc<Media>,
    disk: Disk,
    shots: [BTreeMap<i64, Shot>; 3],
    peaks: HashMap<u32, Wave>,
}

/// Whether it is known what is on disk. Nothing is made for a file before that.
#[derive(Clone, Copy, PartialEq)]
enum Disk {
    Unread,
    Reading,
    Read,
}

#[derive(Default)]
struct Shot {
    /// The rough one and the exact one.
    kinds: [Kind; 2],
    asked: u64,
}

#[derive(Default)]
struct Kind {
    /// As JPEG or PNG.
    file: Option<Arc<[u8]>>,
    picture: Option<Arc<Picture>>,
    failed: bool,
}

enum Wave {
    Coming,
    There(Arc<Peaks>),
    None,
}

impl Art {
    /// `notify` is called from other threads whenever something new is ready.
    pub fn new(notify: impl Fn() + Send + Sync + 'static) -> Art {
        Art::at(paths::cache_dir().join("art"), notify)
    }

    /// Keeps its files in another folder.
    pub fn at(dir: PathBuf, notify: impl Fn() + Send + Sync + 'static) -> Art {
        let (state, notify) = (Mutex::default(), Box::new(notify));
        let inner = Arc::new(Inner { dir, state, wake: Condvar::new(), stop: Cancel::new(), notify });
        type Work = fn(&Inner);
        let work: [(&str, Work); 5] = [
            // one is always free for what is quick
            ("pictures", |i| paint(i, true)),
            ("pictures", |i| paint(i, false)),
            ("pictures", |i| paint(i, false)),
            ("waveforms", listen),
            ("waveforms", listen),
        ];
        for (name, work) in work {
            let i = inner.clone();
            if let Err(e) = thread::Builder::new().name(name.into()).spawn(move || work(&i)) {
                log::error!("{e}");
            }
        }
        Art(inner)
    }

    /// The picture at t, or the nearest one there is until that is ready. `step` is the time one tile
    /// on screen covers: the shorter, the more exact. `height` in pixels of the screen.
    pub fn thumb(&self, media: &Media, t: Time, step: Time, height: u32) -> Option<Arc<Picture>> {
        let size = (height > HEIGHTS[0]) as usize;
        let (at, grid) = match media.kind {
            MediaKind::Audio => return None,
            MediaKind::Image => (0, 1),
            MediaKind::Video => {
                let grid = 1i64 << (step.0 / UNIT).clamp(1, 1 << 20).ilog2();
                let last = (media.info.dur.0 - 1).max(0) / UNIT / grid;
                (((t.0 + grid * UNIT / 2).div_euclid(grid * UNIT)).clamp(0, last) * grid, grid)
            }
        };
        self.shot(media, size, at, grid)
    }

    /// A bigger picture that stands for the file in lists: from a little after its start, the picture
    /// itself, or the cover of a song. None also if there isn't any.
    pub fn poster(&self, media: &Media) -> Option<Arc<Picture>> {
        self.shot(media, POSTER, (media.info.dur.0 / 10).min(TICKS * 3) / UNIT, 1)
    }

    fn shot(&self, media: &Media, size: usize, at: i64, grid: i64) -> Option<Arc<Picture>> {
        let mut state = self.0.state.lock();
        let s = &mut *state;
        s.clock += 1;
        let entry = entry(&mut s.files, media);
        let unsure = entry.disk != Disk::Read;
        let shot = entry.shots[size].entry(at).or_default();
        shot.asked = s.clock;
        let shot = &entry.shots[size][&at];
        let [rough, exact] = &shot.kinds;
        let far = grid >= FAR && exact.file.is_none();
        if let Some(p) = exact.picture.as_ref().or(rough.picture.as_ref().filter(|_| far)) {
            return Some(p.clone());
        }
        let near = |shots: &BTreeMap<i64, Shot>, kinds: &[usize]| {
            let there = |(t, s): (&i64, &Shot)| {
                Some(((at - t).abs(), kinds.iter().find_map(|k| s.kinds[*k].picture.clone())?))
            };
            let before = shots.range(..at).rev().take(200).find_map(there);
            let after = shots.range(at..).take(200).find_map(there);
            before.into_iter().chain(after).min_by_key(|(d, _)| *d)
        };
        // an exact one half a second off beats a key picture, which may be seconds off
        let other = if size == POSTER { POSTER } else { 1 - size };
        let close = near(&entry.shots[size], &[1]).filter(|(d, _)| *d <= 16);
        let open = |k: &Kind| !k.failed && (!media.offline || k.file.is_some() || unsure);
        let quick = media.kind == MediaKind::Video
            && size != POSTER
            && close.is_none()
            && rough.picture.is_none()
            && exact.file.is_none();
        let wants = [quick && open(rough), !far && open(exact)];
        let nearest = close
            .or_else(|| near(&entry.shots[size], &[1, 0]))
            .or_else(|| near(&entry.shots[other], &[1, 0]))
            .map(|(_, p)| p);
        let now = Instant::now();
        for exact in [false, true].into_iter().filter(|e| wants[*e as usize]) {
            s.latest = Some(now);
            let want = Want { path: media.path.clone(), size, at, grid, exact };
            if let Some(t) = s.busy.get_mut(&want) {
                *t = now;
            } else if s.wanted.insert(want, now).is_none() {
                self.0.wake.notify_all();
            }
        }
        nearest
    }

    /// The waveform of a sound in a file; while it is being made, as far as it is known. None before
    /// that, and if the sound can't be read.
    pub fn peaks(&self, media: &Media, stream: u32) -> Option<Arc<Peaks>> {
        let mut state = self.0.state.lock();
        let s = &mut *state;
        let peaks = &mut entry(&mut s.files, media).peaks;
        match peaks.get(&stream) {
            Some(Wave::There(p)) => return Some(p.clone()),
            Some(_) => return None,
            None if stream as usize >= media.info.audio.len() => return None,
            None => {}
        }
        peaks.insert(stream, Wave::Coming);
        s.waves.push((media.path.clone(), stream));
        self.0.wake.notify_all();
        None
    }
}

impl Drop for Art {
    fn drop(&mut self) {
        self.0.stop.cancel();
        drop(self.0.state.lock());
        self.0.wake.notify_all();
    }
}

fn entry<'a>(files: &'a mut HashMap<PathBuf, Entry>, media: &Media) -> &'a mut Entry {
    let same = |e: &Entry| {
        let (a, b) = (&e.media, media);
        a.info.modified == b.info.modified
            && a.info.bytes == b.info.bytes
            && a.proxy == b.proxy
            && a.offline == b.offline
    };
    if !files.get(&media.path).is_some_and(same) {
        let media = Arc::new(media.clone());
        let new = Entry {
            media: media.clone(),
            disk: Disk::Unread,
            shots: Default::default(),
            peaks: HashMap::new(),
        };
        files.insert(media.path.clone(), new);
    }
    files.get_mut(&media.path).expect("just put there")
}

/// Name of a file's things in the cache; another one as soon as the file changes.
pub(crate) fn name(media: &Media) -> String {
    let mut h = DefaultHasher::new();
    (1u32, &media.path, media.info.bytes, media.info.modified).hash(&mut h);
    format!("{:016x}", h.finish())
}

// ---------------------------------------------------------------- pictures

enum Task {
    /// Read what is on disk.
    Load(Arc<Media>),
    Unpack(Arc<Media>, Want, Arc<[u8]>),
    /// Pictures that follow each other at the same distance.
    Make(Arc<Media>, Vec<Want>),
}

/// The work of one thread. A quick one leaves the exact pictures to others.
fn paint(inner: &Inner, quick: bool) {
    while let Some(task) = inner.next(quick) {
        match task {
            Task::Load(media) => {
                let all = read_shots(&inner.dir.join(name(&media)));
                let mut s = inner.state.lock();
                if let Some(e) = s.files.get_mut(&media.path).filter(|e| Arc::ptr_eq(&e.media, &media)) {
                    for (size, exact, at, file) in all {
                        e.shots[size].entry(at).or_default().kinds[exact as usize].file = Some(file);
                    }
                    e.disk = Disk::Read;
                }
                drop(s);
                inner.wake.notify_all();
            }
            Task::Unpack(media, want, file) => {
                let picture = image::load_from_memory(&file).ok().map(|i| i.into_rgba8());
                let picture = picture.map(|i| (i.width(), i.height(), i.into_raw()));
                inner.put(&media, &want, picture, None);
            }
            Task::Make(media, run) => {
                let mut left = run.iter();
                let made = make(inner, &media, &run, &mut |frame| {
                    let Some(want) = left.next() else { return };
                    if inner.has(want) {
                        inner.state.lock().busy.remove(want);
                        return;
                    }
                    let (w, h, rgba) = (frame.width, frame.height, frame.rgba());
                    let keep = want.exact || want.grid >= FAR;
                    let file = keep.then(|| pack(&rgba, w, h, frame.layout == Layout::Rgba)).flatten();
                    if let Some(f) = &file {
                        let _ = append(&inner.dir.join(name(&media)), want, f);
                    }
                    inner.put(&media, want, Some((w, h, rgba)), file.map(Arc::from));
                });
                match made {
                    // the rest went off the screen meanwhile
                    Ok(()) => left.for_each(|w| _ = inner.state.lock().busy.remove(w)),
                    Err(e) => {
                        log::info!("thumbnails of {}: {e:#}", media.name);
                        left.for_each(|w| inner.put(&media, w, None, None));
                    }
                }
            }
        }
    }
}

impl Inner {
    fn next(&self, quick: bool) -> Option<Task> {
        let mut state = self.state.lock();
        loop {
            if self.stop.cancelled() {
                return None;
            }
            let s = &mut *state;
            let latest = s.latest;
            s.wanted.retain(|_, t| latest.is_none_or(|l| l - *t < STALE));
            // what is quick first, then what was asked for last
            let files = &s.files;
            let rank = |w: &Want| {
                let e = files.get(&w.path).filter(|e| e.disk != Disk::Reading)?;
                let shot = e.shots[w.size].get(&w.at);
                let there = shot.is_some_and(|s| s.kinds[w.exact as usize].file.is_some());
                let easy = !w.exact || there || e.disk == Disk::Unread;
                (easy || !quick).then_some(easy)
            };
            let ranked = s.wanted.iter().filter_map(|(w, t)| Some((rank(w)?, *t, w)));
            let Some(want) = ranked.max_by_key(|(easy, t, _)| (*easy, *t)).map(|(_, _, w)| w.clone()) else {
                self.wake.wait(&mut state);
                continue;
            };
            let e = s.files.get_mut(&want.path)?;
            let media = e.media.clone();
            if e.disk == Disk::Unread {
                e.disk = Disk::Reading;
                return Some(Task::Load(media));
            }
            let kind = |w: &Want, exact: bool| e.shots[w.size].get(&w.at).map(|s| &s.kinds[exact as usize]);
            if let Some(f) = kind(&want, want.exact).and_then(|k| k.file.clone()) {
                let asked = s.wanted.remove(&want)?;
                s.busy.insert(want.clone(), asked);
                return Some(Task::Unpack(media, want, f));
            }
            // it may have been made for another zoom level, or something better may be there by now
            let open = |w: &Want| {
                let nothing = |k: &Kind| k.file.is_none() && k.picture.is_none();
                s.wanted.contains_key(w)
                    && kind(w, true).is_none_or(nothing)
                    && kind(w, w.exact).is_none_or(|k| nothing(k) && !k.failed)
            };
            if !open(&want) {
                s.wanted.remove(&want);
                continue;
            }
            // tiles on screen seldom need every step: what lies between two of them is made as well
            let to = |at: i64| Want { at, ..want.clone() };
            let next = |from: i64, by: i64| (1..=3).map(|n| from + n * by).find(|t| open(&to(*t)));
            let (grid, most) = (want.grid, longest_run(&want, &media));
            let (mut first, mut last) = (want.at, want.at);
            while let Some(t) = next(first, -grid).filter(|t| (last - t) / grid < most * 2 / 3) {
                first = t;
            }
            while let Some(t) = next(last, grid).filter(|t| (t - first) / grid < most) {
                last = t;
            }
            let run: Vec<Want> = (first..=last).step_by(grid as usize).map(to).collect();
            for w in &run {
                if let Some(t) = s.wanted.remove(w) {
                    s.busy.insert(w.clone(), t);
                }
            }
            return Some(Task::Make(media, run));
        }
    }

    fn has(&self, w: &Want) -> bool {
        let s = self.state.lock();
        let shot = s.files.get(&w.path).and_then(|e| e.shots[w.size].get(&w.at));
        shot.is_some_and(|s| {
            s.kinds[w.exact as usize..].iter().any(|k| k.file.is_some() || k.picture.is_some())
        })
    }

    /// Whether any of these is still looked at.
    fn needed(&self, run: &[Want]) -> bool {
        let s = self.state.lock();
        let Some(latest) = s.latest.filter(|_| !self.stop.cancelled()) else { return false };
        run.iter().any(|w| s.busy.get(w).is_some_and(|t| latest - *t < STALE))
    }

    fn put(
        &self,
        media: &Arc<Media>,
        want: &Want,
        picture: Option<(u32, u32, Vec<u8>)>,
        file: Option<Arc<[u8]>>,
    ) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut state = self.state.lock();
        let s = &mut *state;
        s.busy.remove(want);
        let entry = s.files.get_mut(&want.path).filter(|e| Arc::ptr_eq(&e.media, media));
        let Some(e) = entry.filter(|_| !self.stop.cancelled()) else { return };
        let shot = e.shots[want.size].entry(want.at).or_default();
        let kind = &mut shot.kinds[want.exact as usize];
        kind.failed = picture.is_none();
        kind.file = file.or(kind.file.take()).filter(|_| !kind.failed);
        if let Some((width, height, rgba)) = picture {
            s.bytes += rgba.len();
            let (id, time) = (NEXT.fetch_add(1, Ordering::Relaxed), Time(want.at * UNIT));
            kind.picture = Some(Arc::new(Picture { id, time, rough: !want.exact, width, height, rgba }));
        }
        if shot.kinds[1].picture.is_some()
            && let Some(p) = mem::take(&mut shot.kinds[0]).picture
        {
            s.bytes = s.bytes.saturating_sub(p.rgba.len());
        }
        if s.bytes > MOST {
            s.forget();
        }
        drop(state);
        (self.notify)();
    }
}

/// How many pictures in a row are worth decoding in one go.
fn longest_run(w: &Want, media: &Media) -> i64 {
    let secs = if w.size == POSTER || w.grid >= FAR {
        0.0
    } else if w.exact {
        16.0
    } else {
        // few pictures get decoded, but all of the file is read
        (150e6 * media.info.dur.secs() / media.info.bytes.max(1) as f64).min(90.0)
    };
    ((secs * 32.0 / w.grid as f64) as i64).clamp(1, 48)
}

impl State {
    /// Lets go of the pictures nobody asked for lately; they are still there as files.
    fn forget(&mut self) {
        let shots = || self.files.values().flat_map(|e| &e.shots).flat_map(|m| m.values());
        let size = |s: &Shot| s.kinds.iter().flat_map(|k| &k.picture).map(|p| p.rgba.len()).sum::<usize>();
        let mut ages: Vec<(u64, usize)> =
            shots().map(|s| (s.asked, size(s))).filter(|(_, bytes)| *bytes > 0).collect();
        ages.sort_unstable();
        let (mut limit, mut left) = (0, ages.iter().map(|a| a.1).sum::<usize>());
        for (asked, bytes) in ages {
            if left <= MOST / 3 * 2 {
                break;
            }
            (limit, left) = (asked, left - bytes);
        }
        for s in self.files.values_mut().flat_map(|e| &mut e.shots).flat_map(|m| m.values_mut()) {
            if s.asked <= limit {
                s.kinds.iter_mut().for_each(|k| k.picture = None);
            }
        }
        self.bytes = left;
    }
}

/// Decodes the pictures of a run, in order, for as long as they are needed.
fn make(inner: &Inner, media: &Media, run: &[Want], done: &mut dyn FnMut(&Frame)) -> Result<()> {
    let first = &run[0];
    if media.kind == MediaKind::Audio {
        return cover(media, &inner.stop).map(|f| done(&f));
    }
    let (w, h) = (media.info.width.max(1) as f64, media.info.height.max(1) as f64);
    let k = if first.size == POSTER { (480.0 / w).min(360.0 / h) } else { HEIGHTS[first.size] as f64 / h };
    let size = ((w * k).round().clamp(2.0, 1200.0) as u32, (h * k).round().max(2.0) as u32);
    let proxy = media.proxy.as_ref().is_some_and(|p| p.exists());
    let fps = Fps::new(32, first.grid as u32);
    let mut spec = FrameSpec::of(media, proxy, Time(first.at * UNIT), fps, size);
    (spec.background, spec.hw, spec.keys) = (true, true, !first.exact);
    if run.len() == 1 {
        done(&*one(spec, &inner.stop)?);
        return Ok(());
    }
    let mut stream = FrameStream::open(&spec)?;
    inner.stop.also(&stream.stopper());
    for i in 0..run.len() {
        if !inner.needed(&run[i..]) {
            break;
        }
        done(&*stream.next().context("no picture")?);
    }
    Ok(())
}

/// The picture that comes with a song.
fn cover(media: &Media, stop: &Cancel) -> Result<Frame> {
    let mut c = ffmpeg(true)?;
    c.arg("-i").arg(&media.path).args(["-map", "0:v:0", "-frames:v", "1"]);
    c.args([
        "-vf",
        "scale=360:360:force_original_aspect_ratio=decrease",
        "-c:v",
        "png",
        "-f",
        "image2pipe",
        "-",
    ]);
    let i = image::load_from_memory(&Program::start(c, stop)?.output()?)?.into_rgba8();
    Ok(Frame::new(i.width(), i.height(), Layout::Rgba, i.into_raw()))
}

fn pack(rgba: &[u8], w: u32, h: u32, alpha: bool) -> Option<Vec<u8>> {
    let mut out = vec![];
    if alpha {
        PngEncoder::new(&mut out).write_image(rgba, w, h, ExtendedColorType::Rgba8).ok()?;
    } else {
        let rgb: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        JpegEncoder::new_with_quality(&mut out, 88).encode(&rgb, w, h, ExtendedColorType::Rgb8).ok()?;
    }
    Some(out)
}

/// All thumbnails of a file are in one file: size and kind, time, length, data; and again.
fn append(file: &Path, want: &Want, data: &[u8]) -> Result<()> {
    fs::create_dir_all(file.parent().context("no folder")?)?;
    let mut all = vec![b'q', want.size as u8 | if want.exact { 0 } else { ROUGH_BIT }];
    all.extend(want.at.to_le_bytes());
    all.extend((data.len() as u32).to_le_bytes());
    all.extend(data);
    Ok(File::options().append(true).create(true).open(file)?.write_all(&all)?) // in one go
}

const ROUGH_BIT: u8 = 128;

/// (size, exact, time, data)
fn read_shots(file: &Path) -> Vec<(usize, bool, i64, Arc<[u8]>)> {
    let all = fs::read(file).unwrap_or_default();
    if !all.is_empty() {
        cache::touch(file);
    }
    let (mut out, mut rest) = (vec![], &all[..]);
    while let Some((head, more)) = rest.split_first_chunk::<14>() {
        let at = i64::from_le_bytes(head[2..10].try_into().expect("8 bytes"));
        let len = u32::from_le_bytes(head[10..].try_into().expect("4 bytes")) as usize;
        let size = (head[1] & !ROUGH_BIT) as usize;
        if head[0] != b'q' || size > POSTER || more.len() < len {
            break;
        }
        out.push((size, head[1] & ROUGH_BIT == 0, at, Arc::from(&more[..len])));
        rest = &more[len..];
    }
    out
}

// ---------------------------------------------------------------- waveforms

/// How loud a stretch of sound is: its lowest and highest sample and its average power, -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
    pub rms: f32,
}

/// Square roots in 127 steps: fine for quiet sounds, small enough to keep hours in memory.
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Bin {
    min: i8,
    max: i8,
    rms: u8,
}

/// Samples in a bin of the finest level; every level above has bins four times as long.
const BIN: usize = 64;
const LEVELS: usize = 8;
/// Samples in a block, and bins of all levels for one channel of it.
const BLOCK: usize = BIN << (2 * (LEVELS - 1));
const BINS: usize = ((1 << (2 * LEVELS)) - 1) / 3;

/// A waveform, measured at many scales so that any zoom is drawn quickly.
#[derive(Clone, Default)]
pub struct Peaks {
    channels: usize,
    samples: usize,
    complete: bool,
    /// For every BLOCK samples: BINS of the first channel, then those of the second.
    blocks: Vec<Arc<[Bin]>>,
}

impl Peaks {
    /// 1 or 2
    pub fn channels(&self) -> usize {
        self.channels
    }
    /// How much of the sound was measured so far, from the file's start.
    pub fn len(&self) -> Time {
        Time::from_samples(self.samples as i64, RATE)
    }
    pub fn is_empty(&self) -> bool {
        self.samples == 0
    }
    pub fn complete(&self) -> bool {
        self.complete
    }

    /// One value for each column on screen: the first covers the file from `from` to `from + step`
    /// (seconds), the others follow. A negative step goes backwards. A few thousand columns take well
    /// under a millisecond at any zoom.
    pub fn columns(&self, channel: usize, from: f64, step: f64, out: &mut [Peak]) {
        let (from, step) = (from * RATE as f64, step * RATE as f64);
        let mut level = 0;
        while level + 1 < LEVELS && (BIN << (2 * level + 2)) as f64 <= step.abs() / 4.0 {
            level += 1;
        }
        let bin = BIN << (2 * level);
        let channel = channel.min(self.channels.saturating_sub(1));
        let start = channel * BINS + (BINS - (((1 << (2 * (LEVELS - level))) - 1) / 3));
        for (i, o) in out.iter_mut().enumerate() {
            let (a, b) = (from + i as f64 * step, from + (i + 1) as f64 * step);
            let (a, b) = (a.min(b).max(0.0), a.max(b).min(self.samples as f64));
            *o = Peak::default();
            if a >= b {
                continue;
            }
            let (first, last) = (a as usize / bin, ((b.ceil() as usize).max(1) - 1) / bin);
            let (mut min, mut max, mut power) = (127i8, -127i8, 0.0);
            for j in first..=last {
                let Some(block) = self.blocks.get(j * bin / BLOCK) else { break };
                let b = block[start + j % (BLOCK / bin)];
                (min, max) = (min.min(b.min), max.max(b.max));
                power += (b.rms as f32 / 255.0).powi(4);
            }
            let open = |v: i8| (v as f32 / 127.0) * (v as f32 / 127.0).abs();
            *o = Peak { min: open(min), max: open(max), rms: (power / (last - first + 1) as f32).sqrt() };
        }
    }
}

/// Measures up to BLOCK samples.
fn measure(sound: &[[i16; 2]], channels: usize) -> Arc<[Bin]> {
    let mut out = Vec::with_capacity(BINS * channels);
    for c in 0..channels {
        // lowest, highest, average of the squares
        let mut row: Vec<(f32, f32, f32)> = (0..BLOCK / BIN)
            .map(|i| {
                let part = sound.get(i * BIN..).map_or(&[][..], |s| &s[..s.len().min(BIN)]);
                let (mut min, mut max, mut sum) = (i16::MAX, i16::MIN, 0u64);
                for s in part {
                    (min, max) = (min.min(s[c]), max.max(s[c]));
                    sum += (s[c] as i32 * s[c] as i32) as u64;
                }
                if part.is_empty() {
                    return (0.0, 0.0, 0.0);
                }
                (min as f32 / 32768.0, max as f32 / 32768.0, sum as f32 / part.len() as f32 / 1_073_741_824.0)
            })
            .collect();
        loop {
            let root = |v: f32| (v.abs().sqrt().copysign(v) * 127.0).round() as i8;
            out.extend(row.iter().map(|(a, b, p)| Bin {
                min: root(*a),
                max: root(*b),
                rms: (p.sqrt().sqrt() * 255.0).round() as u8,
            }));
            if row.len() == 1 {
                break;
            }
            row = row
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| {
                    p.iter()
                        .fold((1.0f32, -1.0f32, 0.0), |m, v| (m.0.min(v.0), m.1.max(v.1), m.2 + v.2 / 4.0))
                })
                .collect();
        }
    }
    out.into()
}

fn listen(inner: &Inner) {
    loop {
        let (media, stream) = {
            let mut s = inner.state.lock();
            loop {
                if inner.stop.cancelled() {
                    return;
                }
                match s.waves.pop() {
                    Some((path, n)) => match s.files.get(&path) {
                        Some(e) => break (e.media.clone(), n),
                        None => continue,
                    },
                    None => inner.wake.wait(&mut s),
                }
            }
        };
        let show = |p: Option<Peaks>| {
            let wave = p.map_or(Wave::None, |p| Wave::There(Arc::new(p)));
            if let Some(e) = inner.state.lock().files.get_mut(&media.path)
                && Arc::ptr_eq(&e.media, &media)
            {
                e.peaks.insert(stream, wave);
            }
            if !inner.stop.cancelled() {
                (inner.notify)();
            }
        };
        let file = inner.dir.join(format!("{}_{stream}.wave", name(&media)));
        let peaks = read_wave(&file).map(Ok).unwrap_or_else(|| {
            let p = hear(&media, stream, &inner.stop, &|p| show(Some(p)))?;
            if let Err(e) = write_wave(&file, &p) {
                log::warn!("waveform: {e:#}");
            }
            Ok::<_, anyhow::Error>(p)
        });
        if let Err(e) = &peaks {
            log::info!("waveform of {}: {e:#}", media.name);
        }
        show(peaks.ok());
    }
}

/// Decodes and measures a sound, showing it a few times a second while it grows.
fn hear(media: &Media, stream: u32, stop: &Cancel, show: &dyn Fn(Peaks)) -> Result<Peaks> {
    let i = &media.info;
    let mut c = ffmpeg(true)?;
    c.args(["-copyts", "-vn", "-i"]).arg(&media.path).args(["-map", &format!("0:a:{stream}"), "-af"]);
    c.arg(sound_filters(i, stream, i.start) + ",aformat=sample_fmts=s16:channel_layouts=stereo");
    c.args(["-f", "s16le", "pipe:1"]);
    let mut program = Program::start(c, stop)?;
    let mono = i.audio.get(stream as usize).is_some_and(|a| a.channels == 1);
    let mut peaks = Peaks { channels: if mono { 1 } else { 2 }, ..Peaks::default() };
    let (mut sound, mut data) = (Vec::with_capacity(BLOCK), vec![0u8; 1 << 18]);
    let mut shown = Instant::now();
    loop {
        let want = data.len().min((BLOCK - sound.len()) * 4);
        let got = program.fill(&mut data[..want]);
        sound.extend(
            data[..got]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| [i16::from_le_bytes([v[0], v[1]]), i16::from_le_bytes([v[2], v[3]])]),
        );
        peaks.samples += got / 4;
        stop.check()?;
        let end = got < want;
        if !sound.is_empty() && (end || sound.len() == BLOCK) {
            peaks.blocks.push(measure(&sound, peaks.channels));
            sound.clear();
        }
        if end {
            break;
        }
        if shown.elapsed() > Duration::from_millis(400) {
            shown = Instant::now();
            let mut p = peaks.clone();
            if !sound.is_empty() {
                p.blocks.push(measure(&sound, p.channels));
            }
            show(p);
        }
    }
    if peaks.samples == 0 {
        program.finish()?;
        bail!("no sound");
    }
    peaks.complete = true;
    Ok(peaks)
}

const WAVE: &[u8; 8] = b"qwave 1\n";

fn write_wave(file: &Path, p: &Peaks) -> Result<()> {
    let mut all = Vec::with_capacity(24 + p.blocks.len() * BINS * p.channels * 3);
    all.extend(WAVE);
    all.extend((p.channels as u64).to_le_bytes());
    all.extend((p.samples as u64).to_le_bytes());
    all.extend(p.blocks.iter().flat_map(|b| b.iter()).flat_map(|b| [b.min as u8, b.max as u8, b.rms]));
    Ok(paths::write_file(file, &all)?)
}

fn read_wave(file: &Path) -> Option<Peaks> {
    let all = fs::read(file).ok()?;
    cache::touch(file);
    let rest = all.strip_prefix(WAVE)?;
    let (channels, rest) = rest.split_first_chunk::<8>()?;
    let (samples, rest) = rest.split_first_chunk::<8>()?;
    let (channels, samples) = (u64::from_le_bytes(*channels) as usize, u64::from_le_bytes(*samples) as usize);
    if !(1..=2).contains(&channels) || rest.len() != samples.div_ceil(BLOCK) * BINS * channels * 3 {
        return None;
    }
    let bin = |b: &[u8; 3]| Bin { min: b[0] as i8, max: b[1] as i8, rms: b[2] };
    let blocks =
        rest.chunks(BINS * channels * 3).map(|b| b.as_chunks::<3>().0.iter().map(bin).collect()).collect();
    Some(Peaks { channels, samples, complete: true, blocks })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::probe;
    use crate::testing::*;
    use qedit_core::MediaId;

    pub(crate) fn media(path: &Path) -> Media {
        let (kind, info) = probe(path).unwrap();
        Media {
            id: MediaId(1),
            path: path.into(),
            rel: None,
            name: "test".into(),
            kind,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        }
    }
    #[track_caller]
    fn until<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let t = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(t.elapsed().as_secs() < 20, "nothing came");
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn seen(p: &Picture) -> i64 {
        let red: Vec<u8> = p.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        number(&red, p.width, p.height)
    }

    #[test]
    fn thumbnails_show_their_time_and_stay_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        ff(&format!(
            "-f lavfi -i {} -c:v libx264 -preset ultrafast -g 100 {}",
            q(Path::new(&numbered("32", 640, 320, 180))),
            q(&file)
        ));
        let m = media(&file);
        let cache = dir.path().join("cache");
        let news = Arc::new(AtomicU64::new(0));
        let n = news.clone();
        let art = Art::at(cache.clone(), move || _ = n.fetch_add(1, Ordering::Relaxed));
        let secs = Time::from_secs;
        assert!(art.thumb(&m, secs(3.0), secs(1.0), 60).is_none());
        let exact = |art: &Art, m: &Media, t: f64, step: f64, height: u32| {
            until(|| {
                art.thumb(m, secs(t), secs(step), height)
                    .filter(|p| !p.rough && (p.time.secs() - t).abs() <= step / 2.0)
            })
        };
        // in one go, single ones, and more than there is
        let row: Vec<f64> = (0..20).map(|i| 5.0 + i as f64 * 0.25).collect();
        until(|| {
            row.iter()
                .all(|t| art.thumb(&m, secs(*t), secs(0.25), 60).is_some_and(|p| p.time == secs(*t)))
                .then_some(())
        });
        for t in &row {
            assert_eq!(seen(&exact(&art, &m, *t, 0.25, 60)), (t * 32.0) as i64);
        }
        let p = exact(&art, &m, 13.0, 1.0, 150);
        assert_eq!((seen(&p), p.width, p.height), (13 * 32, 356, 200));
        assert!(art.thumb(&m, secs(12.9), secs(0.03), 150).is_some(), "the nearest one meanwhile");
        let end =
            until(|| art.thumb(&m, secs(99.0), secs(1.0), 60).filter(|p| !p.rough && p.time == secs(19.0)));
        assert_eq!(seen(&end), 19 * 32);
        // the last key picture shows up first where tiles are apart, and is enough where they are far apart
        let first = until(|| art.thumb(&m, secs(16.0), secs(2.0), 150).filter(|p| p.time == secs(16.0)));
        assert_eq!(seen(&first), if first.rough { 500 } else { 512 });
        assert_eq!(seen(&exact(&art, &m, 16.0, 2.0, 150)), 512);
        let far = until(|| art.thumb(&m, secs(16.1), secs(4.0), 60).filter(|p| p.time == secs(16.0)));
        assert_eq!((seen(&far), far.rough), (500, true));
        let poster = until(|| art.poster(&m));
        assert_eq!((poster.width, poster.height, seen(&poster)), (480, 270, 64));
        assert!(news.load(Ordering::Relaxed) >= 23);
        // the next session doesn't need the file for them
        drop(art);
        // Windows takes a moment to let go of the file after an FFmpeg has been ended
        until(|| fs::remove_file(&file).ok());
        let art = Art::at(cache, || {});
        assert_eq!(seen(&exact(&art, &m, 13.0, 1.0, 150)), 13 * 32);
        assert_eq!(seen(&until(|| art.poster(&m))), 64);
        assert!(!art.0.state.lock().files[&m.path].shots[1][&416].kinds[1].failed);
        // covers of songs, and transparency
        let (png, song) = (dir.path().join("p.png"), dir.path().join("s.mp3"));
        ff(&format!("-f lavfi -i color=red@0.5:s=100x100,format=rgba -frames:v 1 {}", q(&png)));
        ff(&format!(
            "-f lavfi -i sine=d=1 -i {} -map 0 -map 1 -c:v mjpeg -disposition:v attached_pic {}",
            q(&png),
            q(&song)
        ));
        let p = until(|| art.poster(&media(&song)));
        assert!((p.width, p.height) == (360, 360) && p.rgba[0] > 200 && p.rgba[1] < 40, "{:?}", &p.rgba[..4]);
        let p = until(|| art.poster(&media(&png)));
        assert!((120..136).contains(&p.rgba[3]), "{:?}", &p.rgba[..4]);
    }

    #[test]
    fn waveforms_are_right_at_every_zoom() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.wav");
        // left: a tone from 10 s to 20 s; right: always, quieter
        ff(&format!(
            "-f lavfi -i aevalsrc='0.8*between(t,10,20)*sin(2*PI*500*t)|0.1*sin(2*PI*500*t)':s=48000:d=60 -c:a pcm_s16le {}",
            q(&file)
        ));
        let m = media(&file);
        let cache = dir.path().join("cache");
        for _ in 0..2 {
            let art = Art::at(cache.clone(), || {});
            assert!(art.peaks(&m, 1).is_none());
            let p = until(|| art.peaks(&m, 0).filter(|p| p.complete()));
            assert_eq!((p.channels(), p.len()), (2, Time::from_secs(60.0)));
            let near = |a: f32, b: f32| (a - b).abs() < 0.015;
            for step in [0.005, 0.1, 1.0, 10.0] {
                let mut row = vec![Peak::default(); (60.0 / step) as usize + 3];
                p.columns(0, 0.0, step, &mut row);
                for (i, v) in row.iter().enumerate() {
                    let (a, b) = (i as f64 * step, (i + 1) as f64 * step);
                    let top = if a >= 10.0 && b <= 20.001 { 0.8 } else { 0.0 };
                    if (a - 10.0).abs() > step + 0.002 && (a - 20.0).abs() > step + 0.002 {
                        let ok = near(v.max, top) && near(v.min, -top) && near(v.rms, top * 0.707);
                        assert!(ok, "{step} {i}: {v:?}");
                    }
                }
                p.columns(1, 0.0, step, &mut row);
                assert!(near(row[2].max, 0.1) && near(row[2].rms, 0.0707), "{:?}", row[2]);
                assert_eq!(row[row.len() - 1], Peak::default());
                let (mut a, mut b) = (vec![Peak::default(); 8], vec![Peak::default(); 8]);
                p.columns(0, 12.0 - 4.0 * step, step, &mut a);
                p.columns(0, 12.0 + 4.0 * step, -step, &mut b);
                b.reverse();
                assert_eq!(a, b);
            }
        }
        let t = Instant::now();
        let long = Peaks {
            blocks: vec![measure(&vec![[99, 99]; BLOCK], 2); 600],
            samples: 600 * BLOCK,
            channels: 2,
            complete: true,
        };
        let mut row = vec![Peak::default(); 4000];
        let made = t.elapsed();
        (0..10).for_each(|i| long.columns(0, i as f64, 3.2, &mut row));
        assert!(
            row[0].max > 0.0 && t.elapsed() - made < Duration::from_millis(200),
            "{:?}",
            t.elapsed() - made
        );
    }
}
