//! How well playing and moving the playhead go, without a window and without sound:
//! `QEDIT_DEMO=<folder of the example demo_footage> cargo run --release -p qedit-engine --example bench [name]`
use qedit_audio::Output;
use qedit_core::*;
use qedit_engine::{Engine, Options, Quality};
use qedit_media::{Cancel, Program, ffmpeg, probe};
use qedit_render::Gpu;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

type Res<T> = anyhow::Result<T>;

fn add(p: &mut Project, file: &Path) -> Res<MediaId> {
    if let Some(m) = p.media.iter().find(|m| m.path == file) {
        return Ok(m.id);
    }
    let (kind, info) = probe(file)?;
    let id = MediaId(p.new_id());
    let name = file.to_string_lossy().into_owned();
    let (rel, bin, mark_in, mark_out, proxy) = (None, None, None, None, None);
    let (path, label, offline) = (file.into(), Label::None, false);
    p.media.push(Media {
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
    Ok(id)
}

/// Puts `dur` seconds of a file, from `from` on, on a video track.
fn put(p: &mut Project, track: usize, file: &Path, at: f64, from: f64, dur: f64) -> Res<ClipId> {
    let (m, id) = (add(p, file)?, ClipId(p.new_id()));
    let s = Time::from_secs;
    let (at, dur) = (p.seq().fps.round(s(at)), p.seq().fps.round(s(dur)));
    let clip = Clip { offset: s(from), ..Clip::new(id, Source::Media { id: m, stream: 0 }, at, dur) };
    p.seq_mut().video[track].clips.push(clip);
    Ok(id)
}

/// 4K at 60 frames, made once.
fn uhd(demo: &Path) -> Res<PathBuf> {
    let to = std::env::temp_dir().join("qedit-bench-4k.mp4");
    if !to.exists() {
        let mut c = ffmpeg(false)?;
        c.args(["-y", "-i"]).arg(demo.join("sunset_ocean.mp4"));
        c.args([
            "-t",
            "8",
            "-vf",
            "scale=3840:2160",
            "-an",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "20",
        ]);
        c.arg(&to);
        Program::start(c, &Cancel::new())?.output()?;
    }
    Ok(to)
}

fn main() -> Res<()> {
    let demo = PathBuf::from(std::env::var("QEDIT_DEMO").unwrap_or("demo".into()));
    let only = std::env::args().nth(1).unwrap_or_default();
    let gpu = Gpu::headless(None)?;
    println!("{} ({})", gpu.name, gpu.backend);
    let f = |n: &str| demo.join(n);
    let new = |fps| Project::new(1920, 1080, Fps::new(fps, 1), 5, 1);
    let run = |name: &str, p: Project, rates: &[f64]| {
        if name.contains(&only) { bench(&gpu, name, p, rates) } else { Ok(()) }
    };

    let mut p = new(60);
    put(&mut p, 0, &f("sunset_ocean.mp4"), 0.0, 0.0, 10.0)?;
    run("1080p60", p, &[1.0, 2.0, 4.0, 8.0, 0.25, -1.0, -2.0])?;

    if "4k60".contains(&only) {
        let mut p = new(60);
        put(&mut p, 0, &uhd(&demo)?, 0.0, 0.0, 8.0)?;
        run("4k60", p, &[1.0, 2.0, -1.0])?;
    }

    let mut p = new(30);
    let five = [
        "dawn_mountains.mp4",
        "city_night.mp4",
        "northern_lights.mp4",
        "above_clouds.mp4",
        "sunset_ocean.mp4",
    ];
    for (i, n) in five.iter().enumerate() {
        let id = put(&mut p, i, &f(n), 0.0, 0.0, 8.0)?;
        if let Some(c) = p.seq_mut().clip_mut(id).filter(|_| i > 0) {
            c.props.set(Prop::Opacity, Time::ZERO, 60.0);
        }
    }
    run("5 layers", p, &[1.0, 2.0])?;

    let mut p = new(30);
    for i in 0..20 {
        put(&mut p, 0, &f(five[i % 5]), i as f64 * 0.25, (i * 7 % 13) as f64 * 0.5, 0.25)?;
    }
    run("20 cuts in 5 s", p, &[1.0, 2.0])?;

    let mut p = new(30);
    let id = put(&mut p, 0, &f("forest_fog.mp4"), 0.0, 0.0, 10.0)?;
    if let Some(c) = p.seq_mut().clip_mut(id) {
        c.backdrop = Backdrop::Blur;
    }
    run("upright in a wide frame", p, &[1.0])
}

fn until(most: u64, f: impl Fn() -> bool) -> bool {
    let t = Instant::now();
    while !f() {
        if t.elapsed() > Duration::from_millis(most) {
            return false;
        }
        sleep(Duration::from_millis(1));
    }
    true
}

fn bench(gpu: &Gpu, name: &str, p: Project, rates: &[f64]) -> Res<()> {
    println!("\n{name}");
    let p = Arc::new(p);
    let (end, fps) = (p.seq().end(), p.seq().fps);
    for &rate in rates {
        let e = Engine::new(
            gpu,
            p.clone(),
            Output::silent()?,
            Options { cache: 1 << 30, ..Default::default() },
            || {},
        )?;
        e.set_view((1280, 720), None);
        let at = if rate > 0.0 { Time::ZERO } else { end - Time::from_secs(0.1) };
        e.seek(at);
        until(3000, || e.frame().is_some_and(|f| f.exact && f.time == fps.floor(at)));
        // as somebody would who looks at a picture and then plays
        sleep(Duration::from_millis(1000));
        e.play(rate, None);
        let (mut seen, mut off, mut n) = (0, 0.0f64, 0);
        let begin = Instant::now();
        while e.playing() && begin.elapsed().as_secs() < 12 {
            if let Some(f) = e.frame().filter(|f| f.number != n) {
                (n, seen) = (f.number, seen + 1);
                if begin.elapsed().as_millis() > 300 {
                    off = off.max(((e.position() - f.time).secs() / rate).abs());
                }
            }
            sleep(Duration::from_millis(1));
        }
        let s = e.stats();
        println!(
            "  x{rate:<5} started in {:3.0} ms, {seen:3} shown, {:3} dropped, at most {:3.0} ms behind; decoder {:3.0} ms to open, \
             {:.1} ms a picture; drawing {:.2} ms at {:?}, lowered {}, {} MB",
            s.start_ms,
            s.dropped,
            off * 1e3,
            s.open_ms,
            s.decode_ms,
            s.render_ms,
            s.size,
            s.lowered,
            s.cache.0 >> 20
        );
    }
    let o = Options { cache: 1 << 30, quality: Quality::Auto, ..Default::default() };
    let e = Engine::new(gpu, p.clone(), Output::silent()?, o, || {})?;
    e.set_view((1280, 720), None);
    let len = fps.frame(end);
    // frame, exact picture after ms, something after ms
    let go = |f: i64| {
        let t = fps.time(f.clamp(0, len - 1));
        e.seek(t);
        until(4000, || e.frame().is_some_and(|p| p.exact && p.time == t));
        let s = e.stats();
        (s.seek_ms, s.rough_ms)
    };
    let show = |what: &str, mut all: Vec<(f32, f32)>| {
        let mut part = |f: fn(&(f32, f32)) -> f32| {
            all.sort_by(|a, b| f(a).total_cmp(&f(b)));
            (f(&all[all.len() / 2]), f(&all[all.len() * 9 / 10]))
        };
        let (rough, exact) = (part(|v| v.1), part(|v| v.0));
        println!(
            "  {what:<22} something {:3.0} / {:3.0} ms, exact {:3.0} / {:3.0} ms (median / 90 %)",
            rough.0, rough.1, exact.0, exact.1
        );
    };
    show("jumps anywhere", (0..15).map(|i| go((i * 7919 + 131) % len)).collect());
    go(len / 2);
    sleep(Duration::from_millis(1800));
    show("jumps nearby", (0..12).map(|i| go(len / 2 + (i * 37) % 100 - 50)).collect());
    show("steps forward", (0..30).map(|i| go(len / 3 + i)).skip(1).collect());
    show("steps back", (0..30).map(|i| go(len * 2 / 3 - i)).skip(1).collect());
    // the playhead dragged over all of it in two seconds
    let (mut n, mut seen) = (0, 0);
    for i in 0..200 {
        e.seek(fps.time(len * i / 200));
        sleep(Duration::from_millis(10));
        if let Some(f) = e.frame().filter(|f| f.number != n) {
            (n, seen) = (f.number, seen + 1);
        }
    }
    println!("  dragged through in 2 s: {seen} pictures");
    Ok(())
}
