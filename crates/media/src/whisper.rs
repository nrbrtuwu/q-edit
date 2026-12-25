//! Speech to timed words with whisper.cpp (whisper-cli), and the speech models it needs.
//! The numbers in here were tuned against speech with known word times; don't change them lightly.
use crate::{Tools, command};
use anyhow::{Context, Result, anyhow, bail};
use qedit_core::{Time, Word, paths};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::Duration;
use std::{env, fs, thread};

/// A speech model that can be downloaded.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    /// "Fast" or "Accurate".
    pub name: &'static str,
    pub file: &'static str,
    /// Size of the file.
    pub bytes: u64,
    sha256: &'static str,
    /// whisper-cli's preset for DTW word times.
    dtw: &'static str,
}

pub static MODELS: [Model; 2] = [
    Model {
        name: "Fast",
        file: "ggml-small-q5_1.bin",
        bytes: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        dtw: "small",
    },
    Model {
        name: "Accurate",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        dtw: "large.v3.turbo",
    },
];

const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";

/// The models q-edit offers; `installed` says which are there.
pub fn models() -> &'static [Model] {
    &MODELS
}

impl Model {
    /// In `paths::models_dir()`, or in the folder in QEDIT_MODELS.
    pub fn path(&self) -> PathBuf {
        env::var_os("QEDIT_MODELS").map_or_else(paths::models_dir, PathBuf::from).join(self.file)
    }
    pub fn installed(&self) -> bool {
        fs::metadata(self.path()).is_ok_and(|m| m.len() == self.bytes)
    }
    pub fn url(&self) -> String {
        format!("{MODEL_URL}{}", self.file)
    }
}

/// Languages captions can be made in: (name, code). With English or Hungarian picked, sentences in
/// another language are left out.
pub const LANGUAGES: [(&str, &str); 25] = [
    ("English", "en"),
    ("Hungarian", "hu"),
    ("Detect automatically", "auto"),
    ("Croatian", "hr"),
    ("Czech", "cs"),
    ("Danish", "da"),
    ("Dutch", "nl"),
    ("Finnish", "fi"),
    ("French", "fr"),
    ("German", "de"),
    ("Greek", "el"),
    ("Indonesian", "id"),
    ("Italian", "it"),
    ("Norwegian", "no"),
    ("Polish", "pl"),
    ("Portuguese", "pt"),
    ("Romanian", "ro"),
    ("Russian", "ru"),
    ("Serbian", "sr"),
    ("Slovak", "sk"),
    ("Slovenian", "sl"),
    ("Spanish", "es"),
    ("Swedish", "sv"),
    ("Turkish", "tr"),
    ("Ukrainian", "uk"),
];

fn cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        bail!("Cancelled");
    }
    Ok(())
}

/// Runs a program to its end, handing over every line it prints (both outputs), and ends it when
/// cancelled. True if it succeeded.
fn run(mut c: Command, cancel: &AtomicBool, mut line: impl FnMut(&str)) -> Result<bool> {
    let program = c.get_program().to_string_lossy().into_owned();
    let mut child = c
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Could not start {program}"))?;
    let (send, lines) = crossbeam_channel::unbounded::<String>();
    let pipes: [Box<dyn Read + Send>; 2] =
        [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    for pipe in pipes {
        let send = send.clone();
        thread::spawn(move || {
            let mut pipe = BufReader::new(pipe);
            let mut buf = Vec::new();
            while pipe.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                let _ = send.send(String::from_utf8_lossy(&buf).trim_end().to_string());
                buf.clear();
            }
        });
    }
    drop(send);
    loop {
        if let Err(e) = cancelled(cancel) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(l) => line(&l),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return Ok(child.wait()?.success()),
        }
    }
}

/// Fetches a model with the curl.exe that comes with Windows. A download that was cancelled or cut
/// off goes on where it stopped next time. `progress` gets (bytes so far, bytes in total).
pub fn download(model: &Model, mut progress: impl FnMut(u64, u64), cancel: &AtomicBool) -> Result<()> {
    if model.installed() {
        return Ok(());
    }
    fetch(&model.url(), &model.path(), model.bytes, model.sha256, &mut progress, cancel)
}

fn system32(exe: &str) -> PathBuf {
    let windows = env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&windows).join("System32").join(exe)
}

fn fetch(
    url: &str,
    path: &Path,
    bytes: u64,
    sha256: &str,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<()> {
    let dir = path.parent().context("no folder for the model")?;
    fs::create_dir_all(dir)?;
    let part = path.with_extension("part");
    let size = || fs::metadata(&part).map_or(0, |m| m.len());
    if size() > bytes {
        fs::remove_file(&part)?;
    }
    if size() < bytes {
        let mut c = command(&system32("curl.exe"), true);
        c.args(["-L", "-f", "-sS", "--retry", "3", "--connect-timeout", "30"])
            // give up when nothing arrives for a minute
            .args(["--speed-limit", "1", "--speed-time", "60", "-C", "-", "-o"])
            .arg(&part)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = c.spawn().context("Could not start curl.exe to download the model")?;
        while child.try_wait()?.is_none() {
            if let Err(e) = cancelled(cancel) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            progress(size(), bytes);
            thread::sleep(Duration::from_millis(200));
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!(
                "The download failed. Check the internet connection and try again. ({})",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
    }
    cancelled(cancel)?;
    progress(size(), bytes);
    if size() != bytes || hash(&part)? != sha256 {
        let _ = fs::remove_file(&part);
        bail!("The downloaded model is damaged. Please download it again.");
    }
    fs::rename(&part, path)?;
    Ok(())
}

/// SHA-256 by Windows' certutil.
fn hash(path: &Path) -> Result<String> {
    let out = command(&system32("certutil.exe"), true)
        .arg("-hashfile")
        .arg(path)
        .arg("SHA256")
        .stdin(Stdio::null())
        .output()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.replace(' ', "").trim().to_lowercase())
        .find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("Could not check the downloaded file")
}

/// The sound to listen to: a time range of one audio stream of a file.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    /// Number among the file's audio streams.
    pub stream: u32,
    pub from: Time,
    pub to: Time,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub model: &'static Model,
    /// A code from `LANGUAGES`.
    pub language: &'static str,
}

/// What `transcribe` is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// Reading the file's sound.
    Reading,
    /// whisper is listening; `device` is "CPU" or "GPU (name of the card)".
    Listening { device: String, done: f32 },
    /// The processor takes over, as the graphics card failed.
    GpuFailed,
    /// Checking which language this many doubtful sentences are in.
    Checking { sentences: usize },
}

/// A sentence with its words; all times are in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Sentence {
    pub start: Time,
    pub end: Time,
    pub text: String,
    pub words: Vec<Word>,
}

const UNTRIED: u8 = 0;
const USE_GPU: u8 = 1;
const USE_CPU: u8 = 2;
/// Whether the graphics card worked, for as long as the program runs.
static GPU: AtomicU8 = AtomicU8::new(UNTRIED);

/// A folder of its own for one run, removed afterwards.
struct Work(PathBuf);
impl Work {
    fn new() -> Result<Work> {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = paths::cache_dir().join("speech").join(format!("{}-{n}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Work(dir))
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `to` as seen from the folder `from`; unchanged when they are on different drives.
/// whisper-cli can't read paths with letters like ő or é (in a user name), so it works in its own
/// folder and gets relative names.
fn relative(to: &Path, from: &Path) -> PathBuf {
    let (a, b): (Vec<_>, Vec<_>) = (to.components().collect(), from.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if same == 0 {
        return to.into();
    }
    let up = b[same..].iter().map(|_| Component::ParentDir);
    up.chain(a[same..].iter().copied()).collect()
}

/// Listens to a source and returns its sentences with the time of every word. Takes a while, so it
/// belongs in a background thread; the model must be installed.
pub fn transcribe(
    source: &Source,
    options: &Options,
    mut progress: impl FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<Vec<Sentence>> {
    let tools = Tools::get().context("FFmpeg was not found")?;
    let whisper = tools.whisper.as_ref().context("The speech recognizer (whisper-cli) was not found")?;
    let model = options.model;
    if !model.installed() {
        bail!("The speech model \"{}\" is not downloaded yet", model.name);
    }
    let work = Work::new()?;
    let wav = work.0.join("sound.wav");

    progress(Progress::Reading);
    let mut c = command(&tools.ffmpeg, true);
    c.args(["-nostdin", "-y", "-v", "error", "-ss"])
        .arg(format!("{:.6}", source.from.secs()))
        .arg("-t")
        .arg(format!("{:.6}", (source.to - source.from).secs()))
        .arg("-i")
        .arg(&source.path)
        .args(["-map", &format!("0:a:{}", source.stream), "-ac", "1"])
        .args(["-af", "aresample=16000:async=1:first_pts=0", "-c:a", "pcm_s16le"])
        .arg(&wav);
    let mut said = String::new();
    if !run(c, cancel, |l| said = l.to_string())? {
        bail!("The sound could not be read: {said}");
    }
    let samples = read_wav(&wav)?;

    let model_path = relative(&model.path(), &work.0);
    let threads = thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).max(2);
    let tries: &[bool] = if GPU.load(Ordering::Relaxed) == USE_CPU { &[false] } else { &[true, false] };
    let (mut ok, mut tail) = (false, Vec::new());
    for &gpu in tries {
        let mut c = command(whisper, true);
        c.current_dir(&work.0)
            .arg("-m")
            .arg(&model_path)
            .args(["-f", "sound.wav", "-l", options.language, "-ojf", "-of", "out"])
            // DTW word times need flash attention off
            .args(["-dtw", model.dtw, "-nfa", "-sns", "-pp", "-t", &threads.to_string()]);
        if !gpu {
            c.arg("-ng");
        }
        let (mut card, mut device) = (String::new(), if gpu { "GPU" } else { "CPU" }.to_string());
        tail.clear();
        progress(Progress::Listening { device: device.clone(), done: 0.0 });
        ok = run(c, cancel, |line| {
            if let Some((_, name)) = line.split_once("ggml_vulkan: 0 = ") {
                card =
                    name.split(" (").next().unwrap_or(name).split(" |").next().unwrap_or(name).trim().into();
            }
            if gpu && !card.is_empty() && line.contains("whisper_backend_init_gpu: using") {
                device = format!("GPU ({card})");
            }
            let percent = line
                .split_once("progress =")
                .and_then(|(_, p)| p.trim().strip_suffix('%')?.trim().parse::<f32>().ok());
            if let Some(p) = percent {
                progress(Progress::Listening { device: device.clone(), done: p / 100.0 });
            } else if !line.trim().is_empty() {
                tail.push(line.trim().to_string());
                if tail.len() > 4 {
                    tail.remove(0);
                }
            }
        })?;
        if ok {
            GPU.store(if gpu { USE_GPU } else { USE_CPU }, Ordering::Relaxed);
            break;
        }
        if gpu {
            log::warn!("whisper failed on the GPU: {}", tail.join(" "));
            progress(Progress::GpuFailed);
        }
    }
    if !ok {
        bail!("Speech recognition failed: {}", tail.join(" "));
    }

    let json = fs::read(work.0.join("out.json")).context("Speech recognition gave no result")?;
    let heard = sentences(&json, &envelope(&samples))?;
    let keep =
        check(&heard, options.language, &samples, whisper, &model_path, &work.0, &mut progress, cancel)?;
    let at = |s: f64| source.from + Time::from_secs(s);
    Ok(heard
        .into_iter()
        .zip(keep)
        .filter(|(_, keep)| *keep)
        .filter_map(|(s, _)| {
            let words: Vec<Word> = s
                .words
                .into_iter()
                .filter(|(_, _, w)| !is_noise(w))
                .map(|(a, b, text)| Word { start: at(a), end: at(b), text })
                .collect();
            (!words.is_empty()).then(|| Sentence { start: at(s.start), end: at(s.end), text: s.text, words })
        })
        .collect())
}

/// [BLANK_AUDIO], (music), notes: not something anyone said.
fn is_noise(word: &str) -> bool {
    word.starts_with(['[', '(']) && word.ends_with([']', ')'])
        || word.chars().all(|c| c == '♪' || c == '♫' || c.is_whitespace())
}

/// The samples of the 16 bit mono WAV that FFmpeg wrote.
fn read_wav(path: &Path) -> Result<Vec<i16>> {
    let data = fs::read(path)?;
    let mut at = 12;
    while let Some(head) = data.get(at..at + 8) {
        let size = u32::from_le_bytes(head[4..].try_into()?) as usize;
        if &head[..4] == b"data" {
            let body = &data[at + 8..data.len().min((at + 8).saturating_add(size))];
            return Ok(body.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect());
        }
        at += 8 + size + (size & 1);
    }
    Err(anyhow!("The sound could not be read"))
}

fn write_wav(path: &Path, samples: &[i16]) -> Result<()> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([16000u32, 32000].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(samples.iter().flat_map(|v| v.to_le_bytes()));
    fs::write(path, out)?;
    Ok(())
}

/// Loudness in dB of 16 kHz sound, per 10 ms.
fn envelope(samples: &[i16]) -> Vec<f64> {
    samples
        .as_chunks::<160>()
        .0
        .iter()
        .map(|c| {
            let power: f64 = c.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / 160.0;
            10.0 * (power + 1.0).log10()
        })
        .collect()
}

/// Moves each word start to the strongest rise in loudness near it (where the word's sound begins),
/// never past its neighbours; a start with no clear rise nearby stays.
fn snap_onsets(starts: &[f64], env: &[f64]) -> Vec<f64> {
    const BACK: f64 = 0.25;
    const FWD: f64 = 0.12;
    const RISE_DB: f64 = 12.0;
    let mut out: Vec<f64> = Vec::with_capacity(starts.len());
    for (i, &t) in starts.iter().enumerate() {
        let mut lo = ((t - BACK) * 100.0) as i64;
        let mut hi = ((t + FWD) * 100.0) as i64;
        if let Some(&last) = out.last() {
            lo = lo.max((last * 100.0) as i64 + 5);
        }
        if let Some(&next) = starts.get(i + 1) {
            hi = hi.min((next * 100.0) as i64 - 3);
        }
        let (lo, hi) = (lo.max(3), hi.min(env.len() as i64 - 1));
        let (mut best, mut at) = (0.0, t);
        for k in lo..=hi {
            let k = k as usize;
            let rise = env[k] - env[k - 3..k].iter().copied().fold(f64::MAX, f64::min);
            if rise > best {
                (best, at) = (rise, k as f64 / 100.0);
            }
        }
        out.push(if best >= RISE_DB { at } else { t });
    }
    out
}

/// whisper's DTW word times come out this late.
const DTW_SHIFT: f64 = 0.17;

/// A sentence as whisper heard it, in seconds of the WAV.
struct Heard {
    start: f64,
    end: f64,
    text: String,
    words: Vec<(f64, f64, String)>,
    /// Its sound rises above the quiet level; else it was made up over silence.
    loud: bool,
}

/// whisper-cli's -ojf output, read byte for byte: a token can end in the middle of a letter, so
/// every byte becomes one char until the tokens of a word are put together again.
fn parse_json(bytes: &[u8]) -> Result<Value> {
    let chars: String = bytes.iter().map(|&b| char::from(b)).collect();
    serde_json::from_str(&chars).context("Speech recognition gave a result that can't be read")
}

fn text_of(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    for c in v.as_str().unwrap_or_default().chars() {
        match u8::try_from(c) {
            Ok(b) => out.push(b),
            Err(_) => out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

/// whisper-cli -ojf -dtw output to sentences. Word starts: DTW token times, DTW_SHIFT earlier,
/// snapped to the onset of the sound; a word ends where the next one starts, or earlier at a
/// silence.
fn sentences(json: &[u8], env: &[f64]) -> Result<Vec<Heard>> {
    let data = parse_json(json)?;
    struct Raw {
        text: String,
        starts: Vec<f64>,
        words: Vec<Vec<u8>>,
    }
    let mut raw = Vec::new();
    for segment in data["transcription"].as_array().into_iter().flatten() {
        let mut s = Raw { text: decode(&text_of(&segment["text"])), starts: vec![], words: vec![] };
        for token in segment["tokens"].as_array().into_iter().flatten() {
            let text = text_of(&token["text"]);
            if text.starts_with(b"[_") || text.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let at = match token["t_dtw"].as_f64() {
                Some(t) if t >= 0.0 => t / 100.0,
                _ => token["offsets"]["from"].as_f64().unwrap_or(0.0) / 1000.0,
            };
            match s.words.last_mut() {
                // the rest of a word split into several tokens
                Some(word) if !text.starts_with(b" ") => word.extend(text),
                _ => {
                    s.starts.push((at - DTW_SHIFT).max(0.0));
                    s.words.push(text);
                }
            }
        }
        if !s.words.is_empty() {
            raw.push(s);
        }
    }
    let flat: Vec<f64> = raw.iter().flat_map(|s| s.starts.iter().copied()).collect();
    let starts = snap_onsets(&flat, env);
    let mut sorted = env.to_vec();
    sorted.sort_by(f64::total_cmp);
    let quiet = if sorted.is_empty() {
        0.0
    } else {
        let (low, high) = (sorted[sorted.len() / 10], sorted[sorted.len() * 9 / 10]);
        low + 6f64.max((high - low) * 0.25)
    };
    let mut i = 0;
    Ok(raw
        .into_iter()
        .map(|s| {
            let words: Vec<(f64, f64, String)> = s
                .words
                .iter()
                .map(|word| {
                    let a = starts[i];
                    let next = starts.get(i + 1).copied().unwrap_or(a + 1.0);
                    i += 1;
                    let (mut end, mut run) = (next, 0);
                    let from = ((a + 0.12) * 100.0) as usize;
                    // 0.25 s of quiet ends the word
                    for (k, &level) in env.iter().enumerate().take((next * 100.0) as usize).skip(from) {
                        run = if level < quiet { run + 1 } else { 0 };
                        if run >= 25 {
                            end = (k - 24) as f64 / 100.0;
                            break;
                        }
                    }
                    (a, end.max(a + 0.05), decode(word))
                })
                .collect();
            let (start, end) = (words[0].0, words[words.len() - 1].1);
            let to = (((end * 100.0) as usize) + 1).min(env.len());
            let loud = env.get((start * 100.0) as usize..to).unwrap_or_default();
            Heard { start, end, text: s.text, loud: loud.iter().any(|&v| v > quiet), words }
        })
        .collect())
}

/// A few of the most common words, to tell English and Hungarian sentences apart.
const EN_WORDS: &str = "the a an and or but of to in on at for with is are was were be been it this that \
    these those you your i we they he she my our me us not no do does did have has had will would can \
    could just so what if there here all about from up out get got like know";
const HU_WORDS: &str = "a az és hogy nem is egy de ez az meg van volt lesz csak már még mert ha mint vagy \
    itt ott én te ő mi ti ők nekem neked engem téged ezt azt sem pedig akkor most nagyon kell lehet \
    igen jó mit miért hol hogyan vagyok vagy vagyunk szia sziasztok köszönöm";

fn has_hungarian_letters(text: &str) -> bool {
    text.to_lowercase().chars().any(|c| "áéíóöőúüű".contains(c))
}

/// "en" or "hu" when the words clearly say so.
fn text_language(text: &str) -> Option<&'static str> {
    let (mut en, mut hu) = (0, 0);
    for w in text.to_lowercase().split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()) {
        en += usize::from(EN_WORDS.split_whitespace().any(|x| x == w));
        hu += usize::from(HU_WORDS.split_whitespace().any(|x| x == w));
        hu += 2 * usize::from(has_hungarian_letters(w));
    }
    if en >= 2 && en > hu {
        Some("en")
    } else if hu >= 2 && hu > en {
        Some("hu")
    } else {
        None
    }
}

/// Whether a sentence asked for in `lang` is dropped, given whisper's own guess from its sound.
fn other_language(lang: &str, code: &str, p: f64, text: &str) -> bool {
    code != lang
        && p >= if lang == "en" { 0.7 } else { 0.6 }
        && !(lang == "hu" && has_hungarian_letters(text))
}

/// "auto-detected language: hu (p = 0.98)"
fn detected(line: &str) -> Option<(String, f64)> {
    let (_, rest) = line.split_once("auto-detected language: ")?;
    let (code, p) = rest.split_once(" (p = ")?;
    Some((code.to_string(), p.split(')').next()?.trim().parse().ok()?))
}

/// Which sentences to keep: not the ones made up over silence, and with English or Hungarian
/// picked, only that language. Each doubtful sentence's own sound goes through whisper's language
/// detection (all in one run), besides what its words look like.
#[allow(clippy::too_many_arguments)]
fn check(
    heard: &[Heard],
    lang: &str,
    samples: &[i16],
    whisper: &Path,
    model: &Path,
    work: &Path,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<Vec<bool>> {
    let mut keep: Vec<bool> = heard.iter().map(|s| s.loud).collect();
    if lang != "en" && lang != "hu" {
        return Ok(keep);
    }
    let other = if lang == "en" { "hu" } else { "en" };
    let gpu = GPU.load(Ordering::Relaxed) == USE_GPU;
    let mut doubt = Vec::new();
    for (i, s) in heard.iter().enumerate().filter(|(_, s)| s.loud) {
        let said = text_language(&s.text);
        if said == Some(other) {
            keep[i] = false;
        } else if s.end - s.start >= 0.8 && s.words.len() >= 2 && (gpu || said.is_none() || lang == "en") {
            // on the CPU only the ones the words don't settle
            doubt.push(i);
        }
    }
    if doubt.is_empty() {
        return Ok(keep);
    }
    progress(Progress::Checking { sentences: doubt.len() });
    // in batches, to stay within the length of a Windows command line
    for batch in doubt.chunks(500) {
        let mut c = command(whisper, true);
        c.current_dir(work).arg("-m").arg(model).args(["-l", "auto", "-dl"]);
        for (n, &i) in batch.iter().enumerate() {
            let at = |s: f64| ((s * 16000.0) as usize).min(samples.len());
            let name = format!("s{n}.wav");
            write_wav(&work.join(&name), &samples[at(heard[i].start)..at(heard[i].end)])?;
            c.args(["-f", &name]);
        }
        if !gpu {
            c.arg("-ng");
        }
        let mut found = Vec::new();
        run(c, cancel, |line| found.extend(detected(line)))?;
        for (&i, (code, p)) in batch.iter().zip(found) {
            if other_language(lang, &code, p, &heard[i].text) {
                keep[i] = false;
            }
        }
    }
    Ok(keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 kHz sound with a tone in the given stretches (seconds).
    fn tones(total: f64, loud: &[(f64, f64)]) -> Vec<i16> {
        (0..(total * 16000.0) as usize)
            .map(|i| {
                let t = i as f64 / 16000.0;
                let on = loud.iter().any(|&(a, b)| t >= a && t < b);
                if on { ((i as f64 * 0.3).sin() * 8000.0) as i16 } else { (i % 3) as i16 }
            })
            .collect()
    }

    #[test]
    fn json_becomes_words_on_the_sound() {
        // "tő" comes in two tokens that split the letter ő (bytes C5 91) in half
        let mut json = br#"{"transcription":[{"offsets":{"from":0,"to":2000},"text":" Hello t"#.to_vec();
        json.extend("ő.".bytes());
        json.extend(
            br#"","tokens":[{"text":"[_BEG_]","t_dtw":-1},
            {"text":" Hel","t_dtw":72,"offsets":{"from":0}},{"text":"lo","t_dtw":90},
            {"text":" t"#,
        );
        json.push(0xC5);
        json.extend(br#"","t_dtw":-1,"offsets":{"from":1650}},{"text":""#);
        json.push(0x91);
        json.extend(
            br#"."}]},{"offsets":{"from":2500,"to":3000},"text":" Thanks.",
            "tokens":[{"text":" Thanks.","t_dtw":300}]}]}"#,
        );
        // the sound of the words starts at 0.50 and 1.40 s; nothing is heard near 3 s
        let env = envelope(&tones(4.0, &[(0.5, 0.9), (1.4, 1.9)]));
        let s = sentences(&json, &env).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].text, "Hello tő.");
        let want = [(0.5, 0.9, "Hello"), (1.4, 1.9, "tő.")];
        assert_eq!(s[0].words.len(), want.len());
        for (w, (a, b, text)) in s[0].words.iter().zip(want) {
            assert!((w.0 - a).abs() < 0.03 && (w.1 - b).abs() < 0.03 && w.2 == text, "{w:?}");
        }
        assert!(s[0].loud && !s[1].loud);
    }

    #[test]
    fn onsets_never_pass_neighbours() {
        let env = envelope(&tones(2.0, &[(1.0, 1.5)]));
        assert!((snap_onsets(&[1.05], &env)[0] - 1.0).abs() < 0.03);
        // no rise nearby
        assert_eq!(snap_onsets(&[0.4], &env), [0.4]);
        // the next word starts too close for this one to move there
        assert_eq!(snap_onsets(&[0.95, 0.98], &env)[0], 0.95);
    }

    #[test]
    fn languages_are_told_apart() {
        assert_eq!(text_language("This is what we have."), Some("en"));
        assert_eq!(text_language("Szia, ez nagyon jó!"), Some("hu"));
        assert_eq!(text_language("Minecraft speedrun"), None);
        let line = "whisper_full: auto-detected language: de (p = 0.650000)";
        assert_eq!(detected(line), Some(("de".into(), 0.65)));
        assert!(other_language("hu", "de", 0.65, "ja"));
        assert!(!other_language("en", "de", 0.65, "ja"));
        assert!(!other_language("hu", "en", 0.9, "jó"));
        assert!(is_noise("[BLANK_AUDIO]") && is_noise("♪♪") && !is_noise("(well"));
    }

    #[test]
    fn model_paths_are_given_relative_to_the_work_folder() {
        let r = relative(Path::new(r"C:\u\é\models\m.bin"), Path::new(r"C:\u\é\cache\v3\speech\1-0"));
        assert_eq!(r, Path::new(r"..\..\..\..\models\m.bin"));
        assert_eq!(relative(Path::new(r"D:\m.bin"), Path::new(r"C:\x")), Path::new(r"D:\m.bin"));
    }

    #[test]
    fn downloads_go_on_and_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let from = dir.path().join("server.bin");
        fs::write(&from, &data).unwrap();
        let url = format!("file:///{}", from.display().to_string().replace('\\', "/"));
        let sum = hash(&from).unwrap();
        let (to, no) = (dir.path().join("models").join("m.bin"), AtomicBool::new(false));
        // half of it is already there
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(to.with_extension("part"), &data[..100_000]).unwrap();
        let mut last = 0;
        fetch(&url, &to, data.len() as u64, &sum, &mut |got, _| last = got, &no).unwrap();
        assert_eq!((fs::read(&to).unwrap() == data, last), (true, 200_000));
        // damaged: nothing is left behind
        fs::remove_file(&to).unwrap();
        let wrong = "0".repeat(64);
        assert!(fetch(&url, &to, data.len() as u64, &wrong, &mut |_, _| {}, &no).is_err());
        assert!(!to.exists() && !to.with_extension("part").exists());
    }

    /// Needs whisper-cli (QEDIT_WHISPER) and the models (QEDIT_MODELS). Windows' own voice speaks
    /// into a file (nothing is played) and says when each word starts.
    #[test]
    #[ignore]
    fn real_speech_has_the_right_word_times() {
        let dir = tempfile::tempdir().unwrap();
        let script = r#"
            Add-Type -AssemblyName System.Speech
            $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
            $s.SelectVoiceByHints('NotSet', 'NotSet', 0, [Globalization.CultureInfo]'en-US')
            $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, 'Sixteen', 'Mono')
            $s.SetOutputToWaveFile("$PWD\say.wav", $f)
            Register-ObjectEvent $s SpeakProgress -SourceIdentifier w | Out-Null
            Register-ObjectEvent $s SpeakCompleted -SourceIdentifier d | Out-Null
            $null = $s.SpeakAsync('Hello everyone, welcome back to the channel. Today we are going to build a small wooden table. First you need four strong legs and a flat board. Then we sand every surface until it feels smooth.')
            $null = Wait-Event -SourceIdentifier d -Timeout 60
            $s.Dispose()
            Get-Event -SourceIdentifier w | ForEach-Object {
                "{0} {1}" -f [int]$_.SourceEventArgs.AudioPosition.TotalMilliseconds, $_.SourceEventArgs.Text }
        "#;
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .current_dir(dir.path())
            .output()
            .unwrap();
        let truth: Vec<(f64, String)> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(ms, w)| (ms.parse::<f64>().unwrap() / 1000.0, plain(w)))
            .collect();
        assert!(truth.len() > 30, "{}", String::from_utf8_lossy(&out.stderr));
        let source = Source {
            path: dir.path().join("say.wav"),
            stream: 0,
            from: Time::ZERO,
            to: Time::from_secs(60.0),
        };
        for model in models().iter().filter(|m| m.installed()) {
            let options = Options { model, language: "en" };
            let mut device = String::new();
            let started = std::time::Instant::now();
            let found = transcribe(
                &source,
                &options,
                |p| {
                    if let Progress::Listening { device: d, .. } = p {
                        device = d;
                    }
                },
                &AtomicBool::new(false),
            )
            .unwrap();
            let words: Vec<&Word> = found.iter().flat_map(|s| &s.words).collect();
            // pair words in order, by their text
            let mut next = 0;
            let mut off: Vec<f64> = words
                .iter()
                .filter_map(|w| {
                    let k = (next..truth.len().min(next + 4)).find(|&k| truth[k].1 == plain(&w.text))?;
                    next = k + 1;
                    Some((w.start.secs() - truth[k].0).abs())
                })
                .collect();
            off.sort_by(f64::total_cmp);
            let late = off.iter().filter(|&&d| d > 0.3).count();
            println!(
                "{} on {device}: {:.1} s, {} of {} words matched, median {:.3} s, worst {:.3} s, {late} over 0.3 s",
                model.name,
                started.elapsed().as_secs_f64(),
                off.len(),
                truth.len(),
                off[off.len() / 2],
                off[off.len() - 1],
            );
            assert!(off.len() * 10 >= truth.len() * 8 && off[off.len() / 2] < 0.15 && late <= 2);
        }
    }

    fn plain(word: &str) -> String {
        word.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
    }
}
