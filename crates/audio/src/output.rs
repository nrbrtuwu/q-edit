//! The sound card. Its consumption of samples is the playback clock.
use crate::{Meters, Mixer, RATE, SCRUB_LEN};
use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use qedit_core::{Project, SeqId, Time};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Samples mixed ahead of the sound card.
const AHEAD: usize = RATE as usize / 10;
const STEP: usize = 480;
/// Fade when starting and stopping.
const FADE: usize = 240;

/// The names of the sound outputs.
pub fn devices() -> Vec<String> {
    let Ok(list) = cpal::default_host().output_devices() else { return vec![] };
    list.filter_map(|d| Some(d.description().ok()?.name().to_string())).collect()
}

/// What lies between the mixer and the sound card: the samples waiting to be played and the clock
/// that follows from how many were taken.
pub struct Feed {
    queue: VecDeque<[f32; 2]>,
    playing: bool,
    generation: u64,
    from: Time,
    rate: f64,
    /// Samples of this playback given to the device.
    taken: u64,
    /// When which sample of this playback is heard.
    anchor: Option<(Instant, u64)>,
    started: Option<Instant>,
    stopped_at: Time,
    /// Position between two samples of the queue, for devices with another rate.
    frac: f64,
    volume: f32,
    mute: bool,
    gain: f32,
}

impl Default for Feed {
    fn default() -> Feed {
        Feed {
            queue: VecDeque::with_capacity(AHEAD + SCRUB_LEN + STEP),
            playing: false,
            generation: 0,
            from: Time::ZERO,
            rate: 1.0,
            taken: 0,
            anchor: None,
            started: None,
            stopped_at: Time::ZERO,
            frac: 0.0,
            volume: 1.0,
            mute: false,
            gain: 1.0,
        }
    }
}

impl Feed {
    /// Starts the clock at `from`; it stands there until the first samples are taken.
    pub fn play(&mut self, from: Time, rate: f64) {
        self.queue.clear();
        (self.playing, self.from, self.rate, self.taken) = (true, from, rate, 0);
        (self.anchor, self.started, self.frac) = (None, None, 0.0);
        self.generation += 1;
    }
    pub fn stop(&mut self, now: Instant) {
        if self.playing {
            self.stopped_at = self.position(now);
            self.playing = false;
            // the last few milliseconds fade out instead of breaking off
            self.queue.truncate(FADE);
            let n = self.queue.len();
            for (i, x) in self.queue.iter_mut().enumerate() {
                *x = x.map(|s| s * (n - i) as f32 / n as f32);
            }
            self.generation += 1;
        }
    }
    pub fn push(&mut self, samples: &[[f32; 2]]) {
        let first = self.taken == 0 && self.queue.is_empty();
        let ramp = |i: usize| if first { ((i + 1) as f32 / FADE as f32).min(1.0) } else { 1.0 };
        self.queue.extend(samples.iter().enumerate().map(|(i, x)| x.map(|s| s * ramp(i))));
    }
    /// Samples of this playback heard by `now`.
    fn heard(&self, now: Instant) -> f64 {
        let Some((when, sample)) = self.anchor else { return 0.0 };
        let past = if now >= when { (now - when).as_secs_f64() } else { -(when - now).as_secs_f64() };
        (sample as f64 + past * RATE as f64).clamp(0.0, self.taken as f64)
    }
    /// What is heard at `now`, as a time on the timeline.
    pub fn position(&self, now: Instant) -> Time {
        if !self.playing {
            return self.stopped_at;
        }
        (self.from + Time::from_secs(self.heard(now) / RATE as f64 * self.rate)).max(Time::ZERO)
    }
    /// The device's callback: fills `out` (at `device_rate`), which is heard `latency` after `now`.
    pub fn fill(&mut self, out: &mut [[f32; 2]], device_rate: u32, latency: Duration, now: Instant) {
        let step = RATE as f64 / device_rate as f64;
        let target = if self.mute { 0.0 } else { self.volume };
        let (before, mut used) = (self.taken, 0u64);
        for o in out.iter_mut() {
            self.gain += (target - self.gain).clamp(-0.005, 0.005);
            *o = [0.0; 2];
            let Some(&a) = self.queue.front() else { continue };
            let b = self.queue.get(1).copied().unwrap_or(a);
            let f = self.frac as f32;
            *o = [(a[0] + (b[0] - a[0]) * f) * self.gain, (a[1] + (b[1] - a[1]) * f) * self.gain];
            self.frac += step;
            while self.frac >= 1.0 && self.queue.pop_front().is_some() {
                self.frac -= 1.0;
                used += 1;
            }
        }
        if self.playing && used > 0 {
            self.anchor = Some((now + latency, before));
            self.started.get_or_insert(now + latency);
            self.taken += used;
        }
    }
}

type Readings = (VecDeque<(u64, u64, Meters)>, Meters);

struct Shared {
    feed: Mutex<Feed>,
    /// Readings with playback number and sample, and the one heard last.
    meters: Mutex<Readings>,
    device: Mutex<Option<String>>,
    lost: AtomicBool,
}

enum Cmd {
    Mixer(Box<Mixer>),
    Set(Arc<Project>, SeqId),
    Scrub(Time),
    Wake,
    Quit,
}

/// Plays a Mixer on a sound card, or keeps time silently when there is none. A thread of its own
/// mixes ahead; nothing here blocks the caller.
pub struct Output {
    shared: Arc<Shared>,
    tx: Sender<Cmd>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Output {
    /// Opens the named output, else the default one, else runs on a silent clock. With QEDIT_SILENT set nothing is ever
    /// heard: for trying things out next to somebody who sleeps.
    pub fn open(device: Option<&str>) -> Result<Output> {
        if std::env::var_os("QEDIT_SILENT").is_some() {
            return Output::silent();
        }
        Output::start(Some(device.map(str::to_string)))
    }
    /// No sound card: only the clock.
    pub fn silent() -> Result<Output> {
        Output::start(None)
    }
    fn start(device: Option<Option<String>>) -> Result<Output> {
        let shared = Arc::new(Shared {
            feed: Mutex::default(),
            meters: Mutex::default(),
            device: Mutex::default(),
            lost: AtomicBool::new(false),
        });
        let (tx, rx) = crossbeam_channel::unbounded();
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("sound".into());
        let thread = thread.spawn(move || run(s, rx, device)).context("Sound couldn't be started")?;
        Ok(Output { shared, tx, thread: Some(thread) })
    }
    fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
    /// What is played; without one there is silence.
    pub fn set_mixer(&self, mixer: Mixer) {
        self.send(Cmd::Mixer(Box::new(mixer)));
    }
    /// Mixer::set on the mixer in use.
    pub fn set(&self, project: Arc<Project>, sequence: SeqId) {
        self.send(Cmd::Set(project, sequence));
    }
    /// Starts (or restarts) at `from`; rate 1 is normal, negative is backwards.
    pub fn play(&self, from: Time, rate: f64) {
        self.shared.feed.lock().play(from, rate);
        self.send(Cmd::Wake);
    }
    pub fn stop(&self) {
        self.shared.feed.lock().stop(Instant::now());
        self.send(Cmd::Wake);
    }
    /// A short snippet at `at`, while not playing.
    pub fn scrub(&self, at: Time) {
        self.send(Cmd::Scrub(at));
    }
    pub fn playing(&self) -> bool {
        self.shared.feed.lock().playing
    }
    /// What is heard right now.
    pub fn position(&self) -> Time {
        self.shared.feed.lock().position(Instant::now())
    }
    /// When the first sample of this playback was (or will be) heard; lines a recording up.
    pub fn started_at(&self) -> Option<Instant> {
        self.shared.feed.lock().started
    }
    /// 0..1 and more; linear.
    pub fn set_volume(&self, volume: f32) {
        self.shared.feed.lock().volume = volume.clamp(0.0, 4.0);
    }
    pub fn set_mute(&self, mute: bool) {
        self.shared.feed.lock().mute = mute;
    }
    /// The output in use; None while the clock is silent.
    pub fn device(&self) -> Option<String> {
        self.shared.device.lock().clone()
    }
    /// Levels of what is heard right now; empty while not playing.
    pub fn meters(&self) -> Meters {
        let (heard, generation) = {
            let f = self.shared.feed.lock();
            if !f.playing {
                return Meters::default();
            }
            (f.heard(Instant::now()) as u64, f.generation)
        };
        let mut m = self.shared.meters.lock();
        while m.0.front().is_some_and(|x| x.0 != generation || x.1 <= heard) {
            let (g, _, meters) = m.0.pop_front().unwrap_or_default();
            if g == generation {
                m.1 = meters;
            }
        }
        m.1.clone()
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// `device`: None = silent, Some(None) = the default output.
fn run(shared: Arc<Shared>, rx: Receiver<Cmd>, mut device: Option<Option<String>>) {
    let mut mixer: Option<Mixer> = None;
    let mut stream: Option<cpal::Stream> = None;
    let mut tried: Option<Instant> = None;
    let mut clock = Instant::now();
    let mut silent = vec![[0.0f32; 2]; 4800];
    let mut chunk = vec![[0.0f32; 2]; STEP.max(SCRUB_LEN)];
    let mut meters = Meters::default();
    // the playback being mixed, and how many samples of it
    let (mut generation, mut made) = (0, 0u64);
    loop {
        if shared.lost.swap(false, Ordering::Relaxed) {
            // the device is gone: go on with the default one
            (stream, tried) = (None, None);
            device = device.map(|_| None);
            *shared.device.lock() = None;
        }
        if let Some(name) = &device
            && stream.is_none()
            && tried.is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            tried = Some(Instant::now());
            match open(name.as_deref(), &shared) {
                Ok((s, name)) => {
                    stream = Some(s);
                    *shared.device.lock() = Some(name);
                }
                Err(e) => log::warn!("no sound output: {e:#}"),
            }
        }
        let playing = shared.feed.lock().playing;
        let wait = Duration::from_millis(if playing || stream.is_none() { 5 } else { 100 });
        match rx.recv_timeout(wait) {
            Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Cmd::Mixer(m)) => mixer = Some(*m),
            Ok(Cmd::Set(p, s)) => {
                if let Some(m) = &mut mixer {
                    m.set(p, s);
                }
            }
            Ok(Cmd::Scrub(at)) => {
                if let Some(m) = &mut mixer {
                    m.scrub(at.samples(RATE), &mut chunk[..SCRUB_LEN]);
                    let mut feed = shared.feed.lock();
                    if !feed.playing {
                        feed.queue.clear();
                        feed.queue.extend(&chunk[..SCRUB_LEN]);
                    }
                }
            }
            Ok(Cmd::Wake) | Err(RecvTimeoutError::Timeout) => {}
        }
        loop {
            let (from, rate) = {
                let f = shared.feed.lock();
                if !f.playing || f.queue.len() >= AHEAD {
                    break;
                }
                if f.generation != generation {
                    (generation, made) = (f.generation, 0);
                    meters = Meters::default();
                    shared.meters.lock().0.clear();
                }
                (f.from, f.rate)
            };
            let block = &mut chunk[..STEP];
            block.fill([0.0; 2]);
            if let Some(m) = &mut mixer {
                let at = from.samples(RATE) + (made as f64 * rate).round() as i64;
                if rate == 1.0 {
                    m.mix(at, block, Some(&mut meters));
                } else {
                    m.mix_rate(at, rate, block, Some(&mut meters));
                }
            }
            made += STEP as u64;
            let mut feed = shared.feed.lock();
            if feed.generation != generation {
                break;
            }
            feed.push(block);
            drop(feed);
            let mut queue = shared.meters.lock();
            queue.0.push_back((generation, made, meters.clone()));
            if queue.0.len() > 100 {
                queue.0.pop_front();
            }
        }
        // without a sound card the samples are taken at the pace of the computer's clock
        let now = Instant::now();
        let due = (now - clock).as_secs_f64() * RATE as f64;
        if stream.is_some() || due > silent.len() as f64 {
            clock = now;
        } else if due >= 1.0 {
            let n = due as usize;
            shared.feed.lock().fill(&mut silent[..n], RATE, Duration::ZERO, now);
            clock += Duration::from_secs_f64(n as f64 / RATE as f64);
        }
    }
}

fn open(name: Option<&str>, shared: &Arc<Shared>) -> Result<(cpal::Stream, String)> {
    let host = cpal::default_host();
    let named =
        name.and_then(|n| host.output_devices().ok()?.find(|d| d.description().is_ok_and(|x| x.name() == n)));
    let device = named.or_else(|| host.default_output_device()).context("there is no output device")?;
    let name = device.description()?.name().to_string();
    let config = device.default_output_config()?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, config.config(), shared),
        SampleFormat::I16 => stream::<i16>(&device, config.config(), shared),
        SampleFormat::I32 => stream::<i32>(&device, config.config(), shared),
        SampleFormat::U16 => stream::<u16>(&device, config.config(), shared),
        f => anyhow::bail!("unsupported sample format {f}"),
    }?;
    stream.play()?;
    Ok((stream, name))
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream> {
    let (channels, rate) = (config.channels.max(1) as usize, config.sample_rate);
    let (data, errors) = (shared.clone(), shared.clone());
    let mut buf = vec![[0.0f32; 2]; 16384];
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
            let t = info.timestamp();
            let latency = t.playback.duration_since(t.callback);
            for (i, part) in out.chunks_mut(buf.len() * channels).enumerate() {
                let n = part.len() / channels;
                let later = latency + Duration::from_secs_f64((i * buf.len()) as f64 / rate as f64);
                data.feed.lock().fill(&mut buf[..n], rate, later, Instant::now());
                for (frame, s) in part.chunks_mut(channels).zip(&buf) {
                    for (ch, o) in frame.iter_mut().enumerate() {
                        let v = match (channels, ch) {
                            (1, _) => (s[0] + s[1]) / 2.0,
                            (_, 0 | 1) => s[ch],
                            _ => 0.0,
                        };
                        *o = T::from_sample(v.clamp(-1.0, 1.0));
                    }
                }
            }
        },
        move |e: cpal::Error| {
            log::warn!("sound output: {e}");
            if matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated) {
                errors.lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )?;
    Ok(stream)
}
