//! The engine with files whose pictures show their own number, so that every one can be told apart.
use qedit_audio::Output;
use qedit_core::*;
use qedit_engine::{Engine, Options, Picture, Quality};
use qedit_media::{Cancel, Program, ffmpeg, probe};
use qedit_render::{Gpu, read_rgba};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

const FPS: Fps = Fps::new(30, 1);

fn gpu() -> &'static Gpu {
    static ONE: OnceLock<Gpu> = OnceLock::new();
    ONE.get_or_init(|| Gpu::headless(None).unwrap())
}

/// One at a time: they measure times, and count FFmpeg's processes.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// 400 pictures with 4 x 4 fields that are the bits of `first` + their number.
fn video(dir: &Path, name: &str, rate: u32, first: u32) -> PathBuf {
    let file = dir.join(name);
    let look = format!(
        "nullsrc=s=64x64:r={rate},trim=end_frame=400,format=yuv420p,geq=lum='if(mod(floor((N+{first})/pow(2,floor(X/16)\
         +4*floor(Y/16))),2),235,16)':cb=128:cr=128,scale=640:360:flags=neighbor,setsar=1"
    );
    let mut c = ffmpeg(false).unwrap();
    c.args(["-y", "-f", "lavfi", "-i", &look, "-f", "lavfi", "-i", "sine=d=6", "-ac", "2"]);
    c.args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "100"]).arg(&file);
    Program::start(c, &Cancel::new()).unwrap().output().unwrap();
    file
}

struct Test {
    p: Project,
    dir: tempfile::TempDir,
}

impl Test {
    fn new() -> Test {
        Test { p: Project::new(640, 360, FPS, 2, 1), dir: tempfile::tempdir().unwrap() }
    }
    fn media(&mut self, name: &str, rate: u32, first: u32) -> MediaId {
        let path = video(self.dir.path(), name, rate, first);
        let (kind, info) = probe(&path).unwrap();
        let id = MediaId(self.p.new_id());
        let (rel, bin, mark_in, mark_out, proxy) = (None, None, None, None, None);
        let (label, name, offline) = (Label::None, name.into(), false);
        self.p.media.push(Media {
            id,
            path,
            rel,
            name,
            kind,
            info,
            bin,
            label,
            mark_in,
            mark_out,
            proxy,
            beats: None,
            offline,
        });
        id
    }
    /// `len` frames of a file on V1, from its picture at `from` seconds on.
    fn clip(&mut self, m: MediaId, at: i64, len: i64, from: f64) -> &mut Clip {
        let id = ClipId(self.p.new_id());
        let clip = Clip::new(id, Source::Media { id: m, stream: 0 }, FPS.time(at), FPS.time(len));
        let track = &mut self.p.seq_mut().video[0].clips;
        track.push(Clip { offset: Time::from_secs(from), ..clip });
        track.last_mut().unwrap()
    }
    fn engine(&self) -> (Engine, Arc<AtomicU32>) {
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        let o = Options { quality: Quality::Full, cache: 256 << 20, ..Default::default() };
        let sound = Output::silent().unwrap();
        (
            Engine::new(gpu(), Arc::new(self.p.clone()), sound, o, move || _ = c.fetch_add(1, Relaxed))
                .unwrap(),
            calls,
        )
    }
}

/// The number that is seen, -1 for black.
fn number(rgba: &[u8], w: usize, h: usize) -> i64 {
    let lit = |b: usize| rgba[(((b / 4) * 2 + 1) * h / 8 * w + (b % 4 * 2 + 1) * w / 8) * 4] > 125;
    (0..16).filter(|b| lit(*b)).map(|b| 1 << b).sum::<i64>().max(-1)
}
fn seen(p: &Picture) -> i64 {
    let t = &p.surface.texture;
    number(&read_rgba(gpu(), t).unwrap(), t.width() as usize, t.height() as usize)
}
fn wait(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "waited too long: {what}");
        sleep(Duration::from_millis(1));
    }
}
/// Goes to a frame and tells which picture is there.
fn at(e: &Engine, frame: i64) -> i64 {
    let t = FPS.time(frame);
    e.seek(t);
    wait("the exact picture", || e.frame().is_some_and(|p| p.exact && p.time == t));
    seen(&e.frame().unwrap())
}
/// All pictures shown until it stops: (frame, number).
fn watch(e: &Engine) -> Vec<(i64, i64)> {
    let (mut all, mut last) = (vec![], e.frame().map_or(0, |p| p.number));
    let t = Instant::now();
    while e.playing() && t.elapsed().as_secs() < 20 {
        if let Some(p) = e.frame().filter(|p| p.number != last) {
            last = p.number;
            all.push((FPS.frame(p.time), seen(&p)));
        }
        sleep(Duration::from_millis(1));
    }
    all
}

#[test]
fn seeking_finds_the_exact_picture() {
    let _one = alone();
    let mut t = Test::new();
    let m = t.media("a.mp4", 60, 0);
    t.clip(m, 10, 80, 1.0);
    t.clip(m, 90, 60, 0.0).speed = 2.0;
    let c = t.clip(m, 150, 30, 2.0);
    c.reversed = true;
    let (e, calls) = t.engine();
    // 60 pictures a second on 30 frames
    for f in [10, 11, 12, 60, 40, 39, 38, 89] {
        assert_eq!(at(&e, f), 60 + (f - 10) * 2, "frame {f}");
    }
    for f in [90, 100, 149] {
        assert_eq!(at(&e, f), (f - 90) * 4, "frame {f}");
    }
    // the last picture of the part comes first
    for f in [150, 165, 179] {
        assert_eq!(at(&e, f), 120 + 58 - (f - 150) * 2, "frame {f}");
    }
    assert_eq!(at(&e, 0), 0); // nothing there: black
    assert_eq!(at(&e, 500), 0);
    assert!(calls.load(Relaxed) > 10);

    // a change shows at once, from what is decoded
    at(&e, 50);
    let mut p = t.p.clone();
    p.seq_mut().video[0].clips[0].offset = Time::from_secs(1.5);
    e.set_project(Arc::new(p));
    wait("the changed picture", || seen(&e.frame().unwrap()) == 90 + 80);
    // a file that is broken isn't waited for
    let mut p = t.p.clone();
    p.media[0].path = "missing.mp4".into();
    e.set_project(Arc::new(p));
    let before = e.frame().unwrap().number;
    e.seek(FPS.time(20));
    wait("any picture", || e.frame().unwrap().number > before && e.frame().unwrap().time == FPS.time(20));
}

#[test]
fn playing_shows_every_picture_at_its_time() {
    let _one = alone();
    let mut t = Test::new();
    let (a, b) = (t.media("a.mp4", 30, 0), t.media("b.mp4", 30, 1000));
    // ten cuts, each to somewhere else
    for i in 0..10 {
        t.clip(if i % 2 == 0 { a } else { b }, i * 9, 9, (i * 7 % 10) as f64);
    }
    let right = |f: i64| f % 9 + (f / 9 * 7 % 10) * 30 + if f / 9 % 2 == 0 { 0 } else { 1000 };
    let (e, _) = t.engine();
    at(&e, 0);
    let begin = Instant::now();
    e.play(1.0, None);
    let all = watch(&e);
    for (f, n) in all.iter().filter(|x| x.0 < 90) {
        assert_eq!(*n, right(*f), "frame {f}");
    }
    // without a graphics card pictures are left out, but it keeps its pace
    let s = e.stats();
    if gpu().software {
        // reading the pictures back takes so long there that only some of them are looked at
        assert!(all.len() >= 6 && s.shown >= 20, "{} pictures, {s:?}", all.len());
    } else {
        assert!(all.len() >= 80 && s.dropped < 8, "{} pictures, {s:?}", all.len());
    }
    assert!(begin.elapsed() < Duration::from_secs(4), "{:?}", begin.elapsed());
    assert_eq!(e.position(), FPS.time(90));

    // it starts soon, goes backwards, and stops where it is told to
    at(&e, 60);
    e.play(-1.0, None);
    let all = watch(&e);
    assert!(all.iter().all(|(f, n)| *n == right(*f)) && all.windows(2).all(|w| w[1].0 < w[0].0), "{all:?}");
    assert!(all.len() > if gpu().software { 4 } else { 30 }, "{}", all.len());
    assert_eq!(e.position(), Time::ZERO);
    e.play(2.0, Some(FPS.time(40)));
    watch(&e);
    assert_eq!(e.position(), FPS.time(40));

    // round and round
    e.loop_range(Some((FPS.time(20), FPS.time(35))));
    at(&e, 20);
    e.play(1.0, None);
    let begin = Instant::now();
    let mut frames = vec![];
    while begin.elapsed() < Duration::from_millis(1700) {
        let f = FPS.frame(e.frame().unwrap().time);
        if frames.last() != Some(&f) {
            frames.push(f);
        }
        sleep(Duration::from_millis(1));
    }
    assert!(frames.windows(2).filter(|w| w[1] < w[0]).count() >= 2, "{frames:?}");
    assert!(frames.iter().all(|f| (20..35).contains(f)), "{frames:?}");
    e.pause();
    let stop = e.position();
    sleep(Duration::from_millis(60));
    assert!(!e.playing() && e.position() == stop && FPS.floor(stop) == stop);
}

#[test]
fn a_changing_speed_plays_the_right_pictures() {
    let _one = alone();
    let mut t = Test::new();
    let m = t.media("a.mp4", 60, 0);
    let point = |at: f64, speed| SpeedPoint::new(Time::from_secs(at), speed);
    t.clip(m, 0, 90, 0.5).ramp = vec![point(0.5, 1.0), point(2.0, 2.5), point(3.5, 0.3), point(5.0, 1.0)];
    let c = t.clip(m, 90, 60, 1.0);
    (c.reversed, c.ramp) = (true, vec![point(1.0, 0.5), point(4.0, 2.0)]);
    let clips = t.p.seq().video[0].clips.clone();
    let want = |f: i64| {
        let c = &clips[usize::from(f >= 90)];
        Fps::new(60, 1).frame(c.source_time(FPS.time(f + i64::from(c.reversed))) + Time(TICKS / 1000))
    };
    let (e, _) = t.engine();
    for f in [0, 1, 45, 44, 89, 90, 91, 149, 20] {
        assert_eq!(at(&e, f), want(f), "frame {f}");
    }
    e.seek(Time::ZERO);
    wait("the start", || e.frame().is_some_and(|p| p.exact && p.time == Time::ZERO));
    e.play(1.0, None);
    let all = watch(&e);
    let wrong: Vec<_> = all.iter().filter(|(f, n)| *f < 150 && *n != want(*f)).collect();
    let least = if gpu().software { 4 } else { 60 };
    assert!(
        wrong.is_empty() && all.len() > least,
        "{} pictures, wrong: {wrong:?}, {:?}",
        all.len(),
        e.stats()
    );
    assert!(e.stats().decoders < 8, "{:?}", e.stats());
}

#[test]
fn a_changed_project_plays_on() {
    let _one = alone();
    let mut t = Test::new();
    let m = t.media("a.mp4", 30, 0);
    t.clip(m, 0, 200, 0.0);
    let (e, _) = t.engine();
    at(&e, 0);
    e.play(1.0, None);
    sleep(Duration::from_millis(400));
    let mut p = t.p.clone();
    p.seq_mut().video[0].clips[0].offset = Time::from_secs(5.0);
    e.set_project(Arc::new(p));
    let slow = if gpu().software { 4 } else { 1 };
    let new = |p: &Picture| seen(p) == FPS.frame(p.time) + 150;
    let begin = Instant::now();
    // each picture is read once: reading takes a software renderer's time away
    let last = AtomicU64::new(e.frame().unwrap().number);
    wait("a picture of the changed project", || {
        let p = e.frame().unwrap();
        last.swap(p.number, Relaxed) != p.number && new(&p)
    });
    assert!(e.playing() && begin.elapsed() < Duration::from_millis(800) * slow, "{:?}", begin.elapsed());
    // going somewhere else while it plays
    e.seek(FPS.time(150));
    let begin = Instant::now();
    wait("pictures from the new place on", || FPS.frame(e.frame().unwrap().time) > 155);
    assert!(e.playing() && begin.elapsed() < Duration::from_millis(900) * slow, "{:?}", begin.elapsed());
    assert!(new(&e.frame().unwrap()));
}

#[test]
fn snapshots_are_of_the_asked_size() {
    let _one = alone();
    let mut t = Test::new();
    let m = t.media("a.mp4", 30, 0);
    t.clip(m, 0, 100, 0.0);
    let (e, _) = t.engine();
    let i = e.snapshot(FPS.time(77), 320, 180).unwrap();
    assert_eq!((i.width(), i.height(), number(i.as_raw(), 320, 180)), (320, 180, 77));
    let i = e.snapshot(FPS.time(300), 1280, 720).unwrap();
    assert_eq!((i.width(), number(i.as_raw(), 1280, 720)), (1280, 0));
}

#[test]
fn small_copies_are_only_for_the_preview() {
    let _one = alone();
    let mut t = Test::new();
    let m = t.media("a.mp4", 30, 0);
    let copy = video(t.dir.path(), "copy.mp4", 30, 2000);
    t.p.media_mut(m).unwrap().proxy = Some(copy);
    t.clip(m, 0, 100, 0.0);
    let (e, _) = t.engine();
    assert_eq!(at(&e, 40), 2040);
    let o = Options { quality: Quality::Full, cache: 256 << 20, proxies: false, ..Default::default() };
    e.set_options(o);
    assert_eq!(at(&e, 95), 95);
    let i = e.snapshot(FPS.time(41), 640, 360).unwrap();
    assert_eq!(number(i.as_raw(), 640, 360), 41);
}

/// How many FFmpegs this program has started that still run.
fn running() -> usize {
    let what = format!("ParentProcessId={} and Name='ffmpeg.exe'", std::process::id());
    let script = format!("@(Get-CimInstance Win32_Process -Filter \"{what}\").Count");
    let out =
        std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[test]
fn no_decoder_is_left_behind() {
    let _one = alone();
    let mut t = Test::new();
    let m = t.media("a.mp4", 30, 0);
    for i in 0..6 {
        t.clip(m, i * 20, 20, (i * 7 % 5) as f64);
    }
    let (e, _) = t.engine();
    at(&e, 0);
    e.play(1.0, None);
    sleep(Duration::from_millis(500));
    for i in 0..40 {
        e.seek(FPS.time(i * 37 % 120));
        sleep(Duration::from_millis(8));
    }
    // another project: only its own decoders are left
    e.open_project(Arc::new(Project::new(640, 360, FPS, 1, 1)));
    wait("a black picture", || e.frame().is_some_and(|p| p.time == Time::ZERO && seen(&p) == 0));
    sleep(Duration::from_millis(300));
    assert_eq!(running(), 0);
    e.open_project(Arc::new(t.p.clone()));
    at(&e, 30);
    e.play(-2.0, None);
    sleep(Duration::from_millis(100));
    let begin = Instant::now();
    drop(e);
    assert!(begin.elapsed() < Duration::from_millis(400), "{:?}", begin.elapsed());
    sleep(Duration::from_millis(300));
    assert_eq!(running(), 0);
}

/// Slow motion with pictures in between needs two pictures at a time, forwards, backwards and very slow.
#[test]
fn slow_motion_plays_with_the_right_pictures() {
    let _one = alone();
    let mut t = Test::new();
    let a = t.media("a.mp4", 30, 0);
    let c = t.clip(a, 0, 40, 1.0);
    (c.speed, c.between) = (0.5, Between::Blend);
    let c = t.clip(a, 40, 40, 2.0);
    (c.speed, c.between, c.reversed) = (0.5, Between::Blend, true);
    let c = t.clip(a, 80, 40, 3.0);
    (c.speed, c.between) = (0.1, Between::Blend);
    let real = |f: i64| match f {
        0..40 if f % 2 == 0 => Some(30 + f / 2),
        40..80 if f % 2 == 1 => Some(60 + (79 - f) / 2),
        80..120 if f % 10 == 0 => Some(90 + (f - 80) / 10),
        _ => None,
    };
    let (e, _) = t.engine();
    for f in [100, 41, 10, 0] {
        if let Some(n) = real(f) {
            assert_eq!(at(&e, f), n, "frame {f}");
        }
    }
    e.play(1.0, None);
    let all = watch(&e);
    let checked = all.iter().filter_map(|(f, n)| Some((f, n, real(*f)?)));
    // without a graphics card few pictures are shown, and not all of them are real ones
    assert!(checked.clone().count() > if gpu().software { 0 } else { 30 }, "{}", all.len());
    for (f, n, want) in checked {
        assert_eq!(*n, want, "frame {f}");
    }
    // one decoder for each clip, or a second one where it had to go back
    assert!(e.stats().dropped < 10 || gpu().software);
}
