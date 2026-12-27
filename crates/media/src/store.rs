//! Whole sounds, decoded once into the cache, readable from any place while they still grow.
//!
//! A sound is kept in files of half a minute that are mapped into memory, so reading needs no locks
//! and no system calls. What somebody waits for is decoded first: playing from the middle of a long
//! recording starts at once.
use crate::{Cancel, PcmKey, Program, RATE, Sound, ffmpeg, probe};
use anyhow::{Context, Result};
use memmap2::{MmapOptions, MmapRaw};
use parking_lot::{Condvar, Mutex};
use qedit_core::{MediaInfo, TICKS, Time, paths};
use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, OnceLock, Weak};
use std::thread;
use std::time::{Duration, Instant};

/// Samples in one file of the cache.
const PART: i64 = 30 * RATE as i64;
/// A day; what is longer than that isn't heard.
const PARTS: usize = 2880;
/// Where two runs of FFmpeg meet, one fades into the other over this many samples.
const JOIN: usize = 960;
const WORKERS: usize = 3;
const RETRY: Duration = Duration::from_secs(5);
/// Speech without hum and hiss, and evenly loud. The noise filter is NOISE_LATE samples late.
const CLEAN_VOICE: &str = "highpass=f=80,apad=pad_len=1200,afftdn=nr=12:nf=-40:tn=1,\
    acompressor=threshold=0.1:ratio=3:attack=10:release=200:makeup=2";
const NOISE_LATE: i64 = 1200;

/// The sounds in use. Dropping it stops all decoding.
pub struct PcmStore(Arc<Shared>);

struct Shared {
    dir: PathBuf,
    sounds: Mutex<HashMap<PcmKey, Weak<Pcm>>>,
    /// Sounds that aren't complete and that nobody works on.
    waiting: Mutex<Vec<Weak<Pcm>>>,
    more: Condvar,
    stop: Cancel,
}

impl Default for PcmStore {
    fn default() -> PcmStore {
        PcmStore::new()
    }
}

impl PcmStore {
    pub fn new() -> PcmStore {
        PcmStore::at(paths::cache_dir().join("pcm"))
    }

    /// Keeps the decoded sounds in another folder.
    pub fn at(dir: PathBuf) -> PcmStore {
        let (sounds, waiting) = (Mutex::default(), Mutex::default());
        let shared = Arc::new(Shared { dir, sounds, waiting, more: Condvar::new(), stop: Cancel::new() });
        for _ in 0..WORKERS {
            let s = shared.clone();
            if let Err(e) = thread::Builder::new().name("sound decoder".into()).spawn(move || work(&s)) {
                log::error!("{e}");
            }
        }
        PcmStore(shared)
    }

    /// The sound for a key, at once: it is opened and decoded in the background, for as long as
    /// somebody holds it. The same key gives the same sound.
    pub fn get(&self, key: &PcmKey) -> Arc<dyn Sound> {
        // backwards is the same sound, read from its end
        let forward = PcmKey { reversed: false, ..key.clone() };
        let mut sounds = self.0.sounds.lock();
        // a file that couldn't be read may be back by now
        let failed = |p: &Arc<Pcm>| p.error.get().is_some_and(|(_, t)| t.elapsed() > RETRY);
        let there = sounds.get(&forward).and_then(Weak::upgrade).filter(|p| !failed(p));
        let pcm = there.unwrap_or_else(|| {
            sounds.retain(|_, p| p.strong_count() > 0);
            let pcm = Arc::new(Pcm::new(forward.clone(), self.0.stop.clone()));
            sounds.insert(forward, Arc::downgrade(&pcm));
            self.0.queue(&pcm);
            pcm
        });
        if key.reversed { Arc::new(Backwards(pcm)) } else { pcm }
    }
}

impl Drop for PcmStore {
    fn drop(&mut self) {
        self.0.stop.cancel();
        drop(self.0.waiting.lock());
        self.0.more.notify_all();
    }
}

impl Shared {
    fn queue(&self, pcm: &Arc<Pcm>) {
        self.waiting.lock().push(Arc::downgrade(pcm));
        self.more.notify_one();
    }

    fn next(&self) -> Option<Arc<Pcm>> {
        let mut w = self.waiting.lock();
        loop {
            if self.stop.cancelled() {
                return None;
            }
            w.retain(|p| p.strong_count() > 0);
            match (0..w.len()).max_by_key(|i| w[*i].upgrade().map_or(0, |p| p.urgency())) {
                Some(i) => {
                    if let Some(p) = w.swap_remove(i).upgrade() {
                        return Some(p);
                    }
                }
                None => self.more.wait(&mut w),
            }
        }
    }

    fn has_more_urgent(&self, than: u64) -> bool {
        self.waiting
            .lock()
            .iter()
            .filter_map(Weak::upgrade)
            .any(|p| p.urgency() > than && p.wanted().is_some())
    }
}

fn work(shared: &Shared) {
    while let Some(pcm) = shared.next() {
        match pcm.decode(shared) {
            Ok(true) => {}
            Ok(false) => shared.queue(&pcm),
            Err(_) if shared.stop.cancelled() => {}
            Err(e) => pcm.fail(e),
        }
    }
}

/// One sound, forwards.
struct Pcm {
    key: PcmKey,
    parts: Box<[Part]>,
    /// Nothing is heard from here on; i64::MAX while that isn't known.
    end: AtomicI64,
    /// `end` is the real length, not just a place without sound.
    known: AtomicBool,
    /// Length of the file at this speed, -1 until it is opened. Backwards starts there.
    whole: AtomicI64,
    /// What somebody waits for, and when he asked.
    asked: AtomicI64,
    when: AtomicU64,
    error: OnceLock<(String, Instant)>,
    lock: Mutex<()>,
    changed: Condvar,
    stop: Cancel,
}

#[derive(Default)]
struct Part {
    map: OnceLock<MmapRaw>,
    /// Samples decoded so far, from its start.
    filled: AtomicU32,
    done: AtomicBool,
}

impl Part {
    /// A pair of 16 bit samples; anybody may read while a worker writes.
    fn sample(&self, i: usize) -> Option<&AtomicU32> {
        let map = self.map.get().filter(|_| i < PART as usize)?;
        Some(unsafe { &*map.as_ptr().cast::<AtomicU32>().add(i) })
    }
}

fn pair(v: u32) -> [f32; 2] {
    [v as u16 as i16 as f32 / 32768.0, (v >> 16) as u16 as i16 as f32 / 32768.0]
}
fn packed(v: [f32; 2]) -> u32 {
    let [l, r] = v.map(|x| (x * 32768.0).round().clamp(-32768.0, 32767.0) as i16 as u16 as u32);
    l | r << 16
}

impl Pcm {
    fn new(key: PcmKey, stop: Cancel) -> Pcm {
        Pcm {
            key,
            parts: (0..PARTS).map(|_| Part::default()).collect(),
            end: AtomicI64::new(i64::MAX),
            known: AtomicBool::new(false),
            whole: AtomicI64::new(-1),
            asked: AtomicI64::new(0),
            when: AtomicU64::new(0),
            error: OnceLock::new(),
            lock: Mutex::new(()),
            changed: Condvar::new(),
            stop,
        }
    }

    fn ask(&self, at: i64) {
        static CLOCK: AtomicU64 = AtomicU64::new(1);
        self.asked.store(at.max(0), Relaxed);
        self.when.store(CLOCK.fetch_add(1, Relaxed), Relaxed);
    }
    /// Opening is quick and often all there is to do, so that comes before anything else.
    fn urgency(&self) -> u64 {
        if self.whole.load(Acquire) < 0 { u64::MAX } else { self.when.load(Relaxed) }
    }
    /// The first sample missing around the place somebody waits for.
    fn wanted(&self) -> Option<i64> {
        let a = self.asked.load(Relaxed);
        self.gap(a, a.saturating_add(PART))
    }
    /// The first sample between two places that isn't decoded yet.
    fn gap(&self, from: i64, to: i64) -> Option<i64> {
        let mut p = from.max(0);
        while p < to.min(self.end.load(Acquire)) {
            let i = p / PART;
            let filled = self.parts.get(i as usize)?.filled.load(Acquire) as i64;
            if p % PART >= filled {
                return Some(i * PART + filled);
            }
            p = i * PART + filled;
        }
        None
    }
    fn tell(&self) {
        drop(self.lock.lock());
        self.changed.notify_all();
    }
    fn fail(&self, e: anyhow::Error) {
        let name = self.key.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        log::warn!("sound of {name}: {e:#}");
        let _ = self.error.set((format!("The sound of {name} can't be decoded"), Instant::now()));
        self.tell();
    }

    /// Works on what is missing, most wanted first. False: it isn't complete, but something else is
    /// more urgent or nobody needs it any more. Whoever asks for it again finds it in the queue.
    fn decode(self: &Arc<Pcm>, shared: &Shared) -> Result<bool> {
        let info = probe(&self.key.path)?.1;
        let dir = self.open(&shared.dir, &info)?;
        while let Some(p) = self.gap(self.asked.load(Relaxed), i64::MAX).or_else(|| self.gap(0, i64::MAX)) {
            if Arc::strong_count(self) == 1 {
                return Ok(false);
            }
            if !self.run((p / PART) as usize, &info, &dir, shared)? {
                return Ok(false);
            }
        }
        self.known.store(true, Release);
        self.tell();
        Ok(true)
    }

    /// Finds what is in the cache already.
    fn open(&self, root: &Path, info: &MediaInfo) -> Result<PathBuf> {
        let k = &self.key;
        let mut h = DefaultHasher::new();
        (2u32, &k.path, info.bytes, info.modified, k.stream, k.speed, k.keep_pitch, k.clean_voice)
            .hash(&mut h);
        if k.pitch() != 1.0 {
            k.pitch.hash(&mut h);
        }
        let dir = root.join(format!("{:016x}", h.finish()));
        if self.whole.load(Acquire) >= 0 {
            return Ok(dir);
        }
        fs::create_dir_all(&dir).context("cache folder")?;
        fs::write(dir.join("used"), b"")?; // its time tells when the sound was last needed
        if let Some(end) = fs::read_to_string(dir.join("length")).ok().and_then(|t| t.parse().ok()) {
            self.end.store(end, Release);
            self.known.store(true, Release);
        }
        let end = self.end.load(Acquire);
        for f in fs::read_dir(&dir)?.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            let Some(i) = name.strip_suffix(".pcm").and_then(|n| n.parse::<usize>().ok()) else { continue };
            if let Some(p) = self.parts.get(i)
                && let Ok(map) = map(&f.path())
                && p.map.set(map).is_ok()
            {
                p.filled.store((end - i as i64 * PART).clamp(0, PART) as u32, Release);
                p.done.store(true, Release);
            }
        }
        let whole = info.dur.secs() * RATE as f64 / k.speed();
        self.whole.store(whole.round() as i64, Release);
        self.tell();
        Ok(dir)
    }

    /// Decodes from the start of a part on: until the end, a part that is there already, or until
    /// something else is wanted. False: leave this sound for now.
    fn run(self: &Arc<Pcm>, first: usize, info: &MediaInfo, dir: &Path, shared: &Shared) -> Result<bool> {
        let k = self.key.speed();
        // codecs and filters need a moment before they are right
        let run_up = match first {
            0 => 0,
            _ if self.key.clean_voice => 3 * RATE as i64,
            _ => RATE as i64 / 2,
        };
        let start = first as i64 * PART;
        let input = ((start - run_up) as f64 * k).floor() as i64;
        let join = if first > 0 && self.parts[first - 1].done.load(Acquire) { JOIN } else { 0 };
        let late = if self.key.clean_voice { NOISE_LATE } else { 0 };
        let mut skip = (start as f64 - input as f64 / k).round() as i64 - join as i64 + late;

        let mut program = self.start(input, info)?;
        let mut data = vec![0u8; 1 << 16];
        while skip > 0 {
            let n = (skip as usize * 4).min(data.len());
            if program.fill(&mut data[..n]) < n {
                break;
            }
            skip -= n as i64 / 4;
        }
        if join > 0 {
            self.blend(&mut program, first - 1, PART as usize - JOIN, false);
        }
        for i in first..PARTS {
            let part = &self.parts[i];
            if part.done.load(Acquire) {
                self.blend(&mut program, i, 0, true);
                return Ok(true);
            }
            let file = dir.join(format!("{i:04}.tmp"));
            if part.map.get().is_none() {
                // the cache may be cleared at any time: what is in use stays readable
                fs::create_dir_all(dir).context("The cache folder can't be written")?;
                let _ = part.map.set(map(&file).context("The cache folder is full or can't be written")?);
            }
            let mut filled = 0;
            while filled < PART {
                let want = data.len().min((PART - filled) as usize * 4);
                let got = program.fill(&mut data[..want]) / 4;
                for (j, v) in data[..got * 4].as_chunks::<4>().0.iter().enumerate() {
                    if let Some(s) = part.sample(filled as usize + j) {
                        s.store(u32::from_le_bytes(*v), Relaxed);
                    }
                }
                filled += got as i64;
                part.filled.fetch_max(filled as u32, Release);
                self.tell();
                self.stop.check()?;
                if got * 4 < want {
                    break;
                }
                if Arc::strong_count(self) == 1 {
                    return Ok(false);
                }
            }
            if i == 0 && filled == 0 {
                program.finish()?; // says what is wrong with it
            }
            let mut keep = filled > 0;
            if filled < PART {
                // the end, or, right after a jump, a place behind it
                self.end.fetch_min(i as i64 * PART + filled, AcqRel);
                if filled > 0 || i == 0 || i > first {
                    self.known.store(true, Release);
                    keep &= fs::write(dir.join("length"), self.end.load(Acquire).to_string()).is_ok();
                }
            }
            if keep && let Err(e) = fs::rename(&file, file.with_extension("pcm")) {
                log::info!("sound not kept for the next time: {e}");
            }
            part.done.store(filled > 0, Release);
            self.tell();
            if filled < PART {
                return Ok(true);
            }
            if self.wanted().is_some_and(|g| !(i + 1..i + 3).contains(&((g / PART) as usize))) {
                return Ok(true);
            }
            if shared.has_more_urgent(self.when.load(Relaxed)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Fades between what is in a part and what the program goes on with, so that the seam isn't
    /// heard: stretched sound and time stamps in milliseconds never meet exactly.
    fn blend(&self, program: &mut Program, part: usize, at: usize, to_old: bool) {
        let mut data = [0u8; JOIN * 4];
        let got = program.fill(&mut data);
        for (j, v) in data[..got].as_chunks::<4>().0.iter().enumerate() {
            if let Some(s) = self.parts[part].sample(at + j) {
                let (new, old) = (pair(u32::from_le_bytes(*v)), pair(s.load(Relaxed)));
                let x = (j as f32 + 0.5) / JOIN as f32;
                let x = if to_old { 1.0 - x } else { x };
                s.store(packed([0, 1].map(|c| old[c] + (new[c] - old[c]) * x)), Relaxed);
            }
        }
    }

    /// FFmpeg, giving out the sound from input sample `from` on (counted at 48 kHz, before the speed).
    fn start(&self, from: i64, info: &MediaInfo) -> Result<Program> {
        let zero = info.start + Time::from_samples(from, RATE);
        for lead in [1.0, 8.0, 60.0, f64::MAX] {
            let sought = from as f64 / RATE as f64 > lead;
            let mut c = ffmpeg(true)?;
            c.args(["-copyts", "-vn"]);
            if sought {
                let at = format!("{:.6}", zero.secs() - lead);
                c.args(["-noaccurate_seek", "-seek_timestamp", "1", "-ss", &at]);
            }
            let mut f = vec![sound_filters(info, self.key.stream, zero)];
            f.extend(speed_filters(self.key.speed(), self.key.pitch(), self.key.keep_pitch));
            if self.key.clean_voice {
                f.push(CLEAN_VOICE.into());
            }
            f.push("aformat=sample_fmts=s16:channel_layouts=stereo".into());
            c.arg("-i").arg(&self.key.path).args(["-map", &format!("0:a:{}", self.key.stream)]);
            c.args(["-af", &f.join(","), "-f", "s16le", "pipe:1"]);
            let p = Program::start(c, &self.stop)?;
            // landed behind the wanted place: go back further
            if !sought || p.printed().is_some_and(|t| t <= TICKS as f64 / 500.0) {
                return Ok(p);
            }
        }
        unreachable!("the last one starts at the beginning")
    }
}

/// Sample 0 of the result is what is heard at `zero` (a time stamp of the file): silence if the sound
/// starts later, and gaps in the recording stay gaps. 48 kHz stereo.
pub(crate) fn sound_filters(info: &MediaInfo, stream: u32, zero: Time) -> String {
    let mono = info.audio.get(stream as usize).is_some_and(|a| a.channels == 1);
    // one channel is as loud on both sides as it was
    let stereo = if mono { "pan=stereo|c0=c0|c1=c0" } else { "aformat=channel_layouts=stereo" };
    format!(
        "asettb=1/{TICKS},asetpts='st(0,PTS-{});if(eq(N,0),print(ld(0),16),ld(0))',aresample={RATE}:async=1:\
         min_comp=0.00001:min_hard_comp=0.04:first_pts=0,{stereo},aformat=sample_fmts=fltp",
        zero.0
    )
}

/// atempo keeps the pitch (best between half and double speed, so several share the work); otherwise
/// it is played faster like a tape: r1 samples become r2, whatever rate they are said to have.
/// `pitch`: how much higher, on top of what a changed speed does without `keep_pitch`.
fn speed_filters(k: f64, pitch: f64, keep_pitch: bool) -> Vec<String> {
    // like a tape by the change of pitch, then the length alone
    let tape = if keep_pitch { pitch } else { k * pitch };
    let mut out = tape_filters(tape);
    out.extend(length_filters(k / tape));
    out
}

/// Faster or slower like a tape.
fn tape_filters(k: f64) -> Vec<String> {
    if k == 1.0 {
        return vec![];
    }
    let off = |r2: i64| ((k * r2 as f64).round() / r2 as f64 / k - 1.0).abs();
    // over 49152 atempo, which may follow, would take steps twice as long as length_filters expects
    let r2 = (32_000..49_000).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(RATE as i64);
    vec![format!("asetrate={},aresample={r2}", ((k * r2 as f64).round() as i64).max(1))]
}

/// Faster or slower at the same pitch.
fn length_filters(mut k: f64) -> Vec<String> {
    let mut out = vec![];
    if (k - 1.0).abs() < 1e-9 {
        return out;
    }
    loop {
        let step = k.clamp(0.5, 2.0);
        // atempo is half a window ahead of itself, and swallows one at the end
        out.push(format!("adelay=1024S:all=1,apad=pad_len=2048,atempo={step}"));
        k /= step;
        if (k - 1.0).abs() < 1e-9 {
            return out;
        }
    }
}

fn map(file: &Path) -> Result<MmapRaw> {
    let f = File::options().read(true).write(true).create(true).truncate(false).open(file)?;
    f.set_len(PART as u64 * 4)?;
    Ok(MmapOptions::new().len(PART as usize * 4).map_raw(&f)?)
}

impl Sound for Pcm {
    fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool {
        let end = self.end.load(Acquire).min(PARTS as i64 * PART);
        let (mut i, mut missing) = (0, None);
        while i < out.len() {
            let (p, left) = (at.saturating_add(i as i64), (out.len() - i) as i64);
            if p < 0 || p >= end {
                let n = if p < 0 { left.min(p.saturating_neg()) } else { left } as usize;
                out[i..i + n].fill([0.0; 2]);
                i += n;
                continue;
            }
            let n = left.min(PART - p % PART).min(end - p) as usize;
            let (part, from) = (&self.parts[(p / PART) as usize], (p % PART) as usize);
            let ready = (part.filled.load(Acquire) as usize).saturating_sub(from).min(n);
            for (j, o) in out[i..i + n].iter_mut().enumerate() {
                *o = part.sample(from + j).filter(|_| j < ready).map_or([0.0; 2], |s| pair(s.load(Relaxed)));
            }
            if ready < n {
                missing.get_or_insert(p + ready as i64);
            }
            i += n;
        }
        if let Some(p) = missing {
            self.ask(p);
        }
        missing.is_none() || self.error.get().is_some()
    }

    fn wait(&self, to: i64) {
        self.wait_for(0, to);
    }

    fn wait_for(&self, from: i64, to: i64) {
        let mut lock = self.lock.lock();
        while let Some(p) =
            self.gap(from, to).filter(|_| self.error.get().is_none() && !self.stop.cancelled())
        {
            self.ask(p);
            self.changed.wait_for(&mut lock, Duration::from_millis(200));
        }
    }

    fn len(&self) -> Option<i64> {
        self.known.load(Acquire).then(|| self.end.load(Acquire))
    }

    fn error(&self) -> Option<String> {
        self.error.get().map(|(text, _)| text.clone())
    }
}

/// A sound read from its end.
struct Backwards(Arc<Pcm>);

impl Sound for Backwards {
    fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool {
        let Some(whole) = self.len() else {
            out.fill([0.0; 2]);
            return self.0.error.get().is_some();
        };
        let ready = self.0.read(whole.saturating_sub(at).saturating_sub(out.len() as i64), out);
        out.reverse();
        ready
    }
    fn wait(&self, to: i64) {
        self.wait_for(0, to);
    }
    fn wait_for(&self, from: i64, to: i64) {
        if self.len().is_none() {
            self.0.wait_for(0, 1);
        }
        if let Some(whole) = self.len() {
            self.0.wait_for(whole.saturating_sub(to), whole.saturating_sub(from));
        }
    }
    fn len(&self) -> Option<i64> {
        Some(self.0.whole.load(Acquire)).filter(|w| *w >= 0)
    }
    fn error(&self) -> Option<String> {
        self.0.error()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;

    fn key(path: &Path) -> PcmKey {
        let speed = 1f64.to_bits();
        PcmKey {
            path: path.into(),
            stream: 0,
            speed,
            keep_pitch: true,
            reversed: false,
            clean_voice: false,
            pitch: 0,
        }
    }
    fn all(s: &dyn Sound, len: usize) -> Vec<[f32; 2]> {
        s.wait(i64::MAX);
        let mut out = vec![[0.0; 2]; len];
        assert!(s.read(0, &mut out), "{:?}", s.error());
        out
    }
    /// When short beeps start, in seconds.
    fn beeps(sound: &[[f32; 2]]) -> Vec<f64> {
        let (mut out, mut quiet) = (vec![], 9999);
        for (i, s) in sound.iter().enumerate() {
            if s[0].abs() > 0.1 {
                if quiet > 4800 {
                    out.push(i as f64 / RATE as f64);
                }
                quiet = 0;
            }
            quiet += 1;
        }
        out
    }
    fn near(got: &[f64], want: &[f64], by: f64, what: &str) {
        let ok = got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() <= by);
        assert!(ok, "{what}: {got:.4?} instead of {want:.4?}");
    }
    const BEEPS: &str = "aevalsrc='0.8*between(mod(t,1),0.5,0.55)*sin(2*PI*2000*(mod(t,1)-0.5)+0.5)'";

    #[test]
    fn sound_is_in_step_with_the_picture() {
        let dir = tempfile::tempdir().unwrap();
        let store = PcmStore::at(dir.path().join("cache"));
        // name, codecs, sound later than the picture by, exact to (s)
        let files = [
            ("a.mp4", "-c:v libx264 -bf 3 -c:a aac", 0.0, 0.001),
            ("b.mkv", "-c:v libx264 -bf 3 -c:a libopus", 0.0, 0.002),
            ("c.mkv", "-c:v libx264 -c:a flac", 0.3, 0.0011),
            ("d.ts", "-c:v libx264 -bf 3 -c:a aac", 0.25, 0.001),
            ("e.mov", "-c:v prores_ks -c:a pcm_s16le", -0.02, 0.00003),
            ("f.webm", "-c:v libvpx-vp9 -deadline realtime -cpu-used 8 -c:a libopus", 0.1, 0.0015),
        ];
        thread::scope(|s| {
            for (name, codecs, later, by) in files {
                let (store, file) = (&store, dir.path().join(name));
                s.spawn(move || {
                    ff(&format!(
                        "-itsoffset 0.1 -f lavfi -i testsrc2=s=160x90:r=30:d=4 -itsoffset {} -f lavfi -i {BEEPS}:s=44100:d=4 \
                         {codecs} {}",
                        0.1 + later,
                        q(&file)
                    ));
                    let sound = all(&*store.get(&key(&file)), 5 * RATE as usize);
                    let want: Vec<f64> = (0..4).map(|n| n as f64 + 0.5 + later).collect();
                    near(&beeps(&sound), &want, by, name);
                });
            }
        });
        // one channel is as loud as it was, on both sides; songs start at their first sample
        for (name, by) in [("m.wav", 0.00003), ("m.mp3", 0.001), ("m.flac", 0.00003)] {
            let file = dir.path().join(name);
            ff(&format!("-f lavfi -i {BEEPS}:s=44100:d=3 {}", q(&file)));
            let sound = all(&*store.get(&key(&file)), 3 * RATE as usize);
            near(&beeps(&sound), &[0.5, 1.5, 2.5], by, name);
            let top = |c: usize| sound.iter().fold(0f32, |m, s| m.max(s[c].abs()));
            assert!((top(0) - 0.8).abs() < 0.05 && top(0) == top(1), "{name} {}", top(0));
        }
        let none = dir.path().join("mute.mp4");
        ff(&format!("-f lavfi -i testsrc2=s=160x90:d=1 {}", q(&none)));
        let s = store.get(&key(&none));
        s.wait(100);
        assert!(s.error().unwrap().contains("mute.mp4") && s.read(0, &mut [[0.0; 2]; 9]));
    }

    #[test]
    fn any_place_is_ready_soon_and_right() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("long.flac");
        ff(&format!("-f lavfi -i anoisesrc=d=200:seed=3:r=48000:a=0.4 -ac 2 -sample_fmt s16 {}", q(&file)));
        ff(&format!("-i {} -f s16le {}", q(&file), q(&dir.path().join("raw"))));
        let raw = fs::read(dir.path().join("raw")).unwrap();
        let want: Vec<[f32; 2]> =
            raw.as_chunks::<4>().0.iter().map(|v| pair(u32::from_le_bytes(*v))).collect();
        let n = want.len();
        assert_eq!(n, 200 * RATE as usize);
        let same = |got: &[[f32; 2]], want: &[[f32; 2]]| {
            got.iter().zip(want).all(|(a, b)| (a[0] - b[0]).abs() < 5e-5 && (a[1] - b[1]).abs() < 5e-5)
        };
        let cache = dir.path().join("cache");
        let store = PcmStore::at(cache.clone());
        let sound = store.get(&key(&file));
        let mut some = vec![[0.0; 2]; 4800];
        for at in [190, 95, 131] {
            let at = at * RATE as i64 + 77;
            sound.read(at, &mut some);
            sound.wait_for(at, at + 4800);
            assert!(sound.read(at, &mut some) && same(&some, &want[at as usize..]), "{at}");
        }
        assert!(same(&all(&*sound, n), &want));
        assert_eq!(sound.len(), Some(n as i64));
        // over the ends, and backwards
        assert!(sound.read(-100, &mut some) && some[99] == [0.0; 2] && same(&some[100..], &want));
        let back = store.get(&PcmKey { reversed: true, ..key(&file) });
        let turned: Vec<[f32; 2]> = want.iter().rev().copied().collect();
        assert!(same(&all(&*back, n), &turned) && back.len() == Some(n as i64));
        // the next session has it at once
        drop((sound, back, store));
        let store = PcmStore::at(cache);
        let sound = store.get(&key(&file));
        let t = std::time::Instant::now();
        assert!(same(&all(&*sound, n), &want));
        assert!(t.elapsed().as_millis() < 1000, "{:?}", t.elapsed());
        // clearing the cache doesn't hurt what is in use, complete or growing
        let clean = store.get(&PcmKey { clean_voice: true, ..key(&file) });
        clean.wait(100);
        crate::cache::limit_folder(dir.path(), 0, Duration::ZERO);
        clean.wait(i64::MAX);
        assert_eq!((clean.error(), clean.len()), (None, Some(n as i64)));
        assert!(same(&all(&*sound, n), &want));
        // taken and let go many times, it is still finished in the end
        let k = PcmKey { stream: 0, keep_pitch: false, ..key(&file) };
        for i in 0..400u32 {
            let s = store.get(&k);
            thread::sleep(Duration::from_micros((i % 40 * 50) as u64));
            drop(s);
        }
        assert!(same(&all(&*store.get(&k), n), &want));
    }

    #[test]
    fn speeds_keep_everything_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.wav");
        ff(&format!("-f lavfi -i {BEEPS}:s=48000:d=70 {}", q(&file)));
        let store = PcmStore::at(dir.path().join("cache"));
        for (speed, keep_pitch, pitch, by) in [
            (2.0, true, 0.0, 0.01),
            (0.4, true, 0.0, 0.025),
            (1.37, false, 0.0, 0.0002),
            (3.0, false, 0.0, 0.0002),
            (1.0, true, 5.0, 0.02),
            (0.85, false, -12.0, 0.02),
        ] {
            let k =
                PcmKey { speed: f64::to_bits(speed), keep_pitch, pitch: f64::to_bits(pitch), ..key(&file) };
            let s = store.get(&k);
            let last = (62.0 / speed * RATE as f64) as i64;
            s.wait_for(last, last + 1); // a jump: the seam must not be heard, nor move anything
            let len = (70.0 / speed * RATE as f64) as usize;
            let sound = all(&*s, len);
            let want: Vec<f64> = (0..70).map(|n| (n as f64 + 0.5) / speed).collect();
            near(&beeps(&sound), &want, by, &format!("{speed} {keep_pitch}"));
            assert!((s.len().unwrap() - len as i64).abs() < 9600, "{:?} {len}", s.len());
        }
        // higher and lower, by itself and with a speed
        let tone = dir.path().join("tone.wav");
        ff(&format!("-f lavfi -i sine=f=440:r=48000:d=6 {}", q(&tone)));
        for (speed, keep_pitch, pitch, hz) in [
            (1.0, true, 12.0, 880.0),
            (1.0, true, -7.0, 293.7),
            (2.0, true, 3.0, 523.3),
            (0.5, false, 12.0, 440.0),
        ] {
            let k =
                PcmKey { speed: f64::to_bits(speed), keep_pitch, pitch: f64::to_bits(pitch), ..key(&tone) };
            let sound = all(&*store.get(&k), 2 * RATE as usize);
            let ups = sound[RATE as usize..].windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
            assert!((ups as f64 - hz).abs() < 4.0, "{speed} {pitch}: {ups} instead of {hz}");
        }
        let clean = store.get(&PcmKey { clean_voice: true, ..key(&file) });
        let sound = all(&*clean, 70 * RATE as usize);
        near(&beeps(&sound), &(0..70).map(|n| n as f64 + 0.5).collect::<Vec<_>>(), 0.004, "clean");
    }
}
