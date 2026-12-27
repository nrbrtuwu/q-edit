//! The export page with real clicks, and `q-edit render` from project to file.
use q_edit::panels::{Panel, queue::Phase};
use q_edit::testing::{self, Stage};
use qedit_core::*;
use qedit_engine::export::{Format, Goal};
use std::path::Path;
use std::time::{Duration, Instant};

fn page(size: (f32, f32), scale: f32, p: Project) -> Stage {
    let mut s = Stage::sized(size.into(), scale, move |app| {
        app.set_project(p, None);
    });
    s.app().run("export");
    s.run();
    s
}

/// Lets threads finish: the pictures of the page, or exports.
fn wait(s: &mut Stage, done: impl Fn(&mut q_edit::App) -> bool) {
    let end = Instant::now() + Duration::from_secs(90);
    while !done(s.app()) {
        assert!(Instant::now() < end, "it takes too long");
        std::thread::sleep(Duration::from_millis(30));
        s.run();
    }
}

fn red(secs: f64) -> Project {
    let mut p = Project::new(640, 360, Fps::new(30, 1), 1, 1);
    let id = ClipId(p.new_id());
    let red = Source::Solid { color: Color::rgb(200, 30, 20) };
    p.seq_mut().video[0].clips.push(Clip::new(id, red, Time::ZERO, Time::from_secs(secs)));
    p
}

#[test]
fn from_a_preset_to_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = page((1500.0, 1100.0), 1.0, red(1.0));
    s.app().ui.export.folder = Some(dir.path().into());
    s.click("Small file");
    assert_eq!(s.app().ui.export.preset, "small");
    s.click("MP3");
    assert_eq!(s.app().ui.export.settings.format, Format::Mp3);
    s.click("GIF");
    let (x, y) = s.find("Animated WebP");
    s.hover(x, y);
    s.run();
    s.click("Also Animated WebP");
    assert!(s.has("Export 2 files"));
    s.click("Also Animated WebP");
    assert!(!s.has("Export 2 files"));
    s.click("Add to queue");
    s.run();
    assert!(matches!(s.app().ui.queue.list[0].phase, Phase::Waiting));
    s.click("Start exports");
    wait(&mut s, |app| matches!(app.ui.queue.list[0].phase, Phase::Done(_)));
    assert!(dir.path().join("Untitled.gif").exists());

    // the same name again asks first
    s.app().run("export-now");
    s.run();
    s.click("Keep both");
    wait(&mut s, |app| app.ui.queue.list.len() == 2 && app.ui.queue.running().is_none());
    assert!(dir.path().join("Untitled (2).gif").exists());
}

#[test]
fn the_crop_is_one_step_and_nothing_draws_without_need() {
    let mut s = page((1500.0, 900.0), 1.0, red(1.0));
    s.click("Shorts, TikTok, Reels");
    s.run();
    let (steps, x) = (s.app().ed.steps().1, 700.0);
    // from the middle of the picture to the left as far as it goes
    s.drag((x, 330.0), (x - 500.0, 330.0));
    let crop = s.app().ed.project().seq().crop.expect("a crop");
    assert_eq!((crop.x, crop.h), (0.0, 360.0));
    assert!((crop.w - 202.5).abs() < 0.01);
    assert_eq!(s.app().ed.steps().1, steps + 1);
    s.click("Whole frame");
    assert_eq!(s.app().ed.project().seq().crop, None);
    assert!(s.app().dock.is_visible(Panel::Export));

    s.app().ui.export.settings.goal = Goal::Megabytes(3.0);
    s.run();
    assert!(s.has("Megabytes"));
}

#[test]
fn render_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let at = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
    file::save(&red(2.0), Path::new(&at("p.qedit"))).unwrap();
    let run = |more: &[&str]| {
        let args: Vec<String> =
            [&[at("p.qedit")][..], &more.iter().map(|a| a.to_string()).collect::<Vec<_>>()].concat();
        q_edit::cli::render(&args)
    };
    let film = at("film.mp4");
    assert_eq!(run(&[&film, "--range", "0:00.5", "0:01.5", "--encoder", "libx264"]), 0);
    let (_, info) = qedit_media::probe(Path::new(&film)).unwrap();
    assert_eq!((info.width, info.height, info.dur), (640, 360, Time::SECOND));
    assert_eq!(run(&[&film]), 2); // it exists
    assert_eq!(run(&[&film, "--preset", "nothing", "--overwrite"]), 2);
    assert_eq!(run(&[&at("one.png"), "--at", "0:01"]), 0);
    assert!(Path::new(&at("one.png")).exists());
    assert_eq!(q_edit::cli::render(&[at("none.qedit"), at("x.mp4")]), 1);
}

/// `cargo test -p q-edit --test export -- --ignored` with QEDIT_DEMO and QEDIT_PICTURES.
#[test]
#[ignore]
fn pictures_of_the_page() {
    let ready = |s: &mut Stage| {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
            s.run();
        }
    };
    let dir = tempfile::tempdir().unwrap();
    let mut s = page((1600.0, 950.0), 1.0, testing::sample());
    s.app().ui.export.folder = Some(dir.path().into());
    s.click("Shorts, TikTok, Reels");
    s.app().ui.export.also = vec!["gif".into()];
    s.app().ui.export.more = true;
    s.app().run("export-now");
    s.app().ui.export.choose("discord");
    s.app().run("export-queue");
    let end = Instant::now() + Duration::from_secs(60);
    while s.app().ui.queue.running().is_none_or(|e| e.control.progress() < 0.3) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        s.run();
    }
    s.app().ui.export.choose("vertical");
    s.app().ui.export.settings.goal = Goal::Quality(60);
    ready(&mut s);
    s.picture("export");
    s.app().ui.queue.list.iter().for_each(|e| e.control.cancel());
    let mut s = page((1100.0, 720.0), 1.5, testing::sample());
    ready(&mut s);
    s.picture("export-small");
}

/// The whole sample project from the command line, checked with ffprobe. Needs QEDIT_DEMO.
#[test]
#[ignore]
fn the_demo_project() {
    let dir = tempfile::tempdir().unwrap();
    let (project, film) = (dir.path().join("demo.qedit"), dir.path().join("demo.mp4"));
    let p = testing::sample();
    file::save(&p, &project).unwrap();
    let args = [&project, &film].map(|f| f.to_string_lossy().into_owned());
    assert_eq!(q_edit::cli::render(&args), 0);
    let mut c = std::process::Command::new(&qedit_media::Tools::get().unwrap().ffprobe);
    c.args([
        "-v",
        "error",
        "-show_entries",
        "stream=codec_name,nb_frames,duration,start_time",
        "-of",
        "csv=p=0",
    ]);
    let out = String::from_utf8(c.arg(&film).output().unwrap().stdout).unwrap();
    println!("{out}");
    let (from, to) = p.seq().range();
    let (frames, secs) = (p.seq().fps.frame(to - from), (to - from).secs());
    let lines: Vec<Vec<&str>> = out.lines().map(|l| l.trim().split(',').collect()).collect();
    assert_eq!((lines[0][0], lines[0][3]), ("h264", &*frames.to_string()));
    for l in &lines[..2] {
        assert_eq!(l[1].parse::<f64>().unwrap(), 0.0, "{l:?}");
        assert!((l[2].parse::<f64>().unwrap() - secs).abs() < 0.03, "{l:?}");
    }
}

/// An edit to a song as people make them, upright, with every tool for it at once, from finding the beat to the file.
/// Each picture of the file has to look like the preview. Needs QEDIT_DEMO; QEDIT_PICTURES keeps the file.
#[test]
#[ignore]
fn an_edit_to_a_song() {
    let mut s = Stage::sized(egui::vec2(1600.0, 950.0), 1.0, |app| {
        let mut p = testing::sample();
        let song = p.seq().audio.iter().flat_map(|t| &t.clips).max_by_key(|c| c.dur).unwrap().clone();
        let q = p.seq_mut();
        (q.width, q.height) = (1080, 1920);
        q.markers.clear();
        q.video.iter_mut().chain(&mut q.audio).for_each(|t| t.clips.clear());
        q.audio[0].clips.push(Clip { start: Time::ZERO, dur: Time::from_secs(15.0), link: None, ..song });
        app.set_project(p, None);
    });
    let idle = |s: &mut Stage| wait(s, |app| app.jobs.list().is_empty());
    s.app().run("beats-find");
    s.run();
    idle(&mut s);
    s.app().sel.clear();
    s.app().run("cut-to-beat");
    s.run();
    idle(&mut s);
    s.click("Cut");
    s.run();
    idle(&mut s);
    let clips = |s: &mut Stage| -> Vec<ClipId> {
        let q = s.app().ed.project().seq();
        let mut all: Vec<_> = q.video.iter().flat_map(|t| &t.clips).map(|c| (c.start, c.id)).collect();
        all.sort();
        all.into_iter().map(|c| c.1).collect()
    };
    let all = clips(&mut s);
    println!("{} clips", all.len());
    assert!(all.len() >= 6);
    s.app().sel.set_clips(all.iter().copied());
    s.app().run("hits-on-beat");
    s.run();
    s.click("Add hits");
    s.app().ed.edit("Dress up", |p| {
        let frame = (1080, 1920);
        let ways = [Between::Motion, Between::Blend, Between::Nearest];
        for (i, id) in all.iter().enumerate() {
            let look = &edit_looks()[i % edit_looks().len()].0;
            let c = p.seq_mut().clip_mut(*id).unwrap();
            look.put(c, frame);
            c.between = ways[i % 3];
            c.props.set(Prop::MotionBlur, Time::ZERO, 100.0);
            let kind = [EffectKind::MotionTile, EffectKind::FewerPictures, EffectKind::SpeedLines][i % 3];
            c.effects.push(Effect::new(kind));
            if i % 4 == 1 {
                let mut m = Mask::new(MaskId(9000 + i as u64), MaskShape::Ellipse);
                m.props.set(Prop::MaskFeather, Time::ZERO, 60.0);
                c.masks.push(m);
                c.mask_effects = i % 8 == 1;
            }
            c.backdrop = Backdrop::Blur;
            let long = c.dur;
            let shape = [edit::RampShape::Bullet, edit::RampShape::Hero, edit::RampShape::SlowMiddle][i % 3];
            c.ramp = shape.for_clip(c);
            c.dur = long; // as on the beat
            let kinds = [
                TransitionKind::WhipLeft,
                TransitionKind::ThroughIn,
                TransitionKind::Whirl,
                TransitionKind::Ink,
            ];
            let dur = Time::from_secs(0.2);
            c.trans_in = (i > 0).then_some(Transition { kind: kinds[i % 4], dur, ease: Ease::InOut });
        }
        let song = &mut p.seq_mut().audio[0].clips[0];
        [(Prop::Muffle, 30.0), (Prop::Reverb, 30.0)]
            .iter()
            .for_each(|v| song.props.set(v.0, Time::ZERO, v.1));
        edit::check(p);
    });
    s.run();
    let p = s.app().ed.project().clone();
    let dir = tempfile::tempdir().unwrap();
    let (project, film) = (dir.path().join("edit.qedit"), dir.path().join("edit.mp4"));
    file::save(&p, &project).unwrap();
    let p = file::load(&project).unwrap().0;
    let args = [&project, &film].map(|f| f.to_string_lossy().into_owned());
    let begin = Instant::now();
    assert_eq!(q_edit::cli::render(&args), 0);
    let (from, to) = p.seq().range();
    let count = p.seq().fps.frame(to - from);
    println!("{count} pictures in {:?}", begin.elapsed());
    if let Some(keep) = std::env::var_os("QEDIT_PICTURES") {
        std::fs::copy(&film, Path::new(&keep).join("edit.mp4")).unwrap();
        std::fs::copy(&project, Path::new(&keep).join("edit.qedit")).unwrap();
    }
    let (kind, info) = qedit_media::probe(&film).unwrap();
    assert_eq!((info.width, info.height), (1080, 1920));
    let mut out = p.media[0].clone();
    (out.path, out.kind, out.info) = (film, kind, info);
    let mut worst = (99.0, 0);
    for n in (0..count).step_by((count as usize / 40).max(1)) {
        let t = from + p.seq().fps.time(n);
        let frame = qedit_engine::export::Settings::default().frame(p.seq(), to - from);
        let want = qedit_engine::export::still(&p, p.active, t, &frame, false).unwrap().rgba;
        let spec = qedit_media::FrameSpec::of(&out, false, p.seq().fps.time(n), p.seq().fps, (1080, 1920));
        let got = qedit_media::still(&spec).unwrap().rgba();
        let sum: f64 = got.iter().zip(&want).map(|(a, b)| (a.abs_diff(*b) as f64).powi(2)).sum();
        let psnr = 10.0 * (255.0f64.powi(2) * want.len() as f64 / sum.max(1.0)).log10();
        println!("{n}: {psnr:.1} dB");
        if psnr < worst.0 {
            worst = (psnr, n);
        }
    }
    assert!(worst.0 > 27.0, "{worst:?}");
}
