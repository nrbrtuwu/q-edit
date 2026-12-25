//! Recording a microphone into a 48 kHz mono WAV file.
use crate::RATE;
use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use crossbeam_channel::Sender;
use qedit_core::Time;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The names of the inputs.
pub fn inputs() -> Vec<String> {
    let Ok(list) = cpal::default_host().input_devices() else { return vec![] };
    list.filter_map(|d| Some(d.description().ok()?.name().to_string())).collect()
}

enum Msg {
    /// Mono samples at the input's rate, and when the first of them reached the microphone.
    Sound(Vec<f32>, Instant),
    Error(String),
    End,
}

/// Where an input delivers what it hears.
#[derive(Clone)]
pub struct Sink(Sender<Msg>);

impl Sink {
    /// Mono samples; `captured` is when the first of them was heard by the microphone.
    pub fn sound(&self, mono: Vec<f32>, captured: Instant) {
        let _ = self.0.send(Msg::Sound(mono, captured));
    }
    pub fn error(&self, what: String) {
        let _ = self.0.send(Msg::Error(what));
    }
}

/// A recording device; the tests make one up instead of opening a microphone.
pub trait Input {
    /// Starts delivering to the sink. Returns the sample rate and a guard: dropping it ends it.
    fn start(&mut self, sink: Sink) -> Result<(u32, Box<dyn std::any::Any>)>;
}

struct Microphone(Option<String>);

impl Input for Microphone {
    fn start(&mut self, sink: Sink) -> Result<(u32, Box<dyn std::any::Any>)> {
        let host = cpal::default_host();
        let device = match &self.0 {
            Some(n) => host.input_devices()?.find(|d| d.description().is_ok_and(|x| x.name() == n)),
            None => host.default_input_device(),
        };
        let device = device.context("The microphone wasn't found. Check that it is plugged in")?;
        let config = device.default_input_config()?;
        let stream = match config.sample_format() {
            SampleFormat::F32 => listen::<f32>(&device, config.config(), sink),
            SampleFormat::I16 => listen::<i16>(&device, config.config(), sink),
            SampleFormat::I32 => listen::<i32>(&device, config.config(), sink),
            SampleFormat::U16 => listen::<u16>(&device, config.config(), sink),
            f => anyhow::bail!("unsupported sample format {f}"),
        }
        .context("The microphone couldn't be used. See Windows Settings > Privacy & security > Microphone")?;
        stream.play()?;
        Ok((config.sample_rate(), Box::new(stream)))
    }
}

fn listen<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    sink: Sink,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    let errors = sink.clone();
    Ok(device.build_input_stream(
        config,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            let t = info.timestamp();
            let age = t.callback.duration_since(t.capture);
            let mono = data
                .chunks(channels)
                .map(|f| f.iter().map(|&s| f32::from_sample(s)).sum::<f32>() / channels as f32);
            let now = Instant::now();
            sink.sound(mono.collect(), now.checked_sub(age).unwrap_or(now));
        },
        move |e: cpal::Error| {
            log::warn!("microphone: {e}");
            if matches!(e.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated) {
                errors.error("The microphone stopped working".into());
            }
        },
        None,
    )?)
}

#[derive(Default)]
struct State {
    /// f32 bits
    level: AtomicU32,
    samples: AtomicU64,
    first: parking_lot::Mutex<Option<Instant>>,
    error: parking_lot::Mutex<Option<String>>,
}

/// A finished recording.
#[derive(Debug)]
pub struct Recording {
    pub path: PathBuf,
    pub dur: Time,
    /// When the first sample was heard by the microphone. With Output::started_at() this tells how
    /// much of the start to cut off: what was recorded before the picture moved.
    pub first_sample: Option<Instant>,
}

/// A running recording; finish it with stop().
pub struct Recorder {
    guard: Option<Box<dyn std::any::Any>>,
    sink: Sink,
    state: Arc<State>,
    writer: Option<std::thread::JoinHandle<Result<()>>>,
    path: PathBuf,
}

impl Recorder {
    /// Records the named input (None: the default one) into `path`.
    pub fn start(device: Option<&str>, path: &Path) -> Result<Recorder> {
        Recorder::with(&mut Microphone(device.map(str::to_string)), path)
    }

    /// The same with any input.
    pub fn with(input: &mut dyn Input, path: &Path) -> Result<Recorder> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = BufWriter::new(File::create(path).context("The recording couldn't be written")?);
        header(&mut file, 0)?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let sink = Sink(tx);
        let (rate, guard) = input.start(sink.clone())?;
        let state = Arc::new(State::default());
        let s = state.clone();
        let writer = std::thread::spawn(move || {
            let result = (|| {
                // linear resampling to 48 kHz: `at` is the next output's place after `last`
                let (step, mut at, mut last) = (rate as f64 / RATE as f64, 1.0, 0.0f32);
                let (mut written, mut saved) = (0u64, 0u64);
                for msg in rx {
                    let (data, captured) = match msg {
                        Msg::Sound(d, c) => (d, c),
                        Msg::Error(e) => {
                            *s.error.lock() = Some(e);
                            break;
                        }
                        Msg::End => break,
                    };
                    s.first.lock().get_or_insert(captured);
                    let level = data.iter().fold(0f32, |m, x| m.max(x.abs()));
                    s.level.store(level.to_bits(), Ordering::Relaxed);
                    while at <= data.len() as f64 {
                        let i = at as usize;
                        let a = if i == 0 { last } else { data[i - 1] };
                        let b = data.get(i).copied().unwrap_or(a);
                        let v = a + (b - a) * at.fract() as f32;
                        file.write_all(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())?;
                        written += 1;
                        at += step;
                    }
                    at -= data.len() as f64;
                    last = data.last().copied().unwrap_or(last);
                    s.samples.store(written, Ordering::Relaxed);
                    // keep the header right, so the file survives a crash
                    if written - saved >= RATE as u64 {
                        header(&mut file, written)?;
                        saved = written;
                    }
                }
                header(&mut file, written)?;
                file.flush()?;
                anyhow::Ok(())
            })();
            if let Err(e) = &result {
                *s.error.lock() = Some(format!("The recording couldn't be written: {e}"));
            }
            result
        });
        Ok(Recorder { guard: Some(guard), sink, state, writer: Some(writer), path: path.into() })
    }

    /// Loudest sample of the last moment, 0..1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.state.level.load(Ordering::Relaxed))
    }
    pub fn duration(&self) -> Time {
        Time::from_samples(self.state.samples.load(Ordering::Relaxed) as i64, RATE)
    }
    /// None until the microphone delivers.
    pub fn first_sample(&self) -> Option<Instant> {
        *self.state.first.lock()
    }
    pub fn error(&self) -> Option<String> {
        self.state.error.lock().clone()
    }

    /// Ends the recording, keeping everything that was heard until now.
    pub fn stop(mut self) -> Result<Recording> {
        self.finish()?;
        Ok(Recording { path: self.path.clone(), dur: self.duration(), first_sample: self.first_sample() })
    }

    fn finish(&mut self) -> Result<()> {
        // closing the input first lets its last samples arrive
        std::thread::sleep(Duration::from_millis(if self.guard.is_some() { 30 } else { 0 }));
        self.guard = None;
        let _ = self.sink.0.send(Msg::End);
        match self.writer.take() {
            Some(w) => w.join().map_err(|_| anyhow::anyhow!("The recording failed"))?,
            None => Ok(()),
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// (Re)writes the WAV header for `samples` mono samples and goes back to the end.
fn header(file: &mut BufWriter<File>, samples: u64) -> Result<()> {
    let data = (samples * 2).min(u32::MAX as u64 - 36) as u32;
    let mut h = Vec::with_capacity(44);
    h.extend(b"RIFF");
    h.extend((36 + data).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend([16u32.to_le_bytes(), 0x0001_0001u32.to_le_bytes(), RATE.to_le_bytes()].concat());
    h.extend([(RATE * 2).to_le_bytes(), 0x0010_0002u32.to_le_bytes()].concat());
    h.extend(b"data");
    h.extend(data.to_le_bytes());
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&h)?;
    file.seek(SeekFrom::End(0))?;
    Ok(())
}
