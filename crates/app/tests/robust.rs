//! Big projects and long files.
use egui::vec2;
use q_edit::App;
use q_edit::testing::Stage;
use qedit_core::*;
use std::time::{Duration, Instant};

fn wait(s: &mut Stage, secs: u64, what: &str, f: impl Fn(&App) -> bool) -> f64 {
    let t = Instant::now();
    while !f(s.app()) {
        assert!(t.elapsed() < Duration::from_secs(secs), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(3));
        s.harness().step();
    }
    t.elapsed().as_secs_f64()
}

fn ms(what: &str, n: u32, f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    println!("{what}: {ms:.2} ms");
    ms
}

#[test]
fn a_thousand_clips() {
    let mut p = Project::new(1280, 720, Fps::new(30, 1), 4, 1);
    let half = Time::from_secs(0.5);
    for i in 0..1000i64 {
        let id = ClipId(p.new_id());
        let start = Time(half.0 * (i / 4));
        let source = if i % 4 == 3 {
            Source::Text(Box::new(Text { text: format!("Caption {i}"), caption: true, ..Default::default() }))
        } else {
            Source::Solid { color: Color::rgb(i as u8, 90, 120) }
        };
        let clip = Clip::new(id, source, start, half);
        p.seq_mut().video[(i % 4) as usize].clips.push(clip);
    }
    let mut s = Stage::with_gpu(vec2(1600.0, 950.0), 1.0, |app| app.set_project(p, None));
    s.app().run("zoom-fit");
    s.run();
    let frame = ms("a frame with everything in view", 20, || (0..20).for_each(|_| s.harness().step()));
    let app = s.app();
    let split = ms("split", 10, || {
        for i in 0..10 {
            app.seek(Time::from_secs(10.25 + i as f64));
            assert!(app.run("split-all"));
        }
    });
    let all = ms("select and move all", 1, || {
        app.run("select-all");
        app.run("nudge-right");
    });
    let undo = ms("undo", 11, || (0..11).for_each(|_| assert!(app.run("undo"))));
    assert_eq!(app.ed.project().seq().clips().count(), 1000);
    // tests aren't optimised: the real program is several times quicker
    assert!(frame < 60.0 && split < 60.0 && all < 500.0 && undo < 60.0);
}

/// Three hours: `cargo test -p q-edit --test robust long -- --ignored --nocapture`.
#[test]
#[ignore]
fn a_long_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("three hours.mp4");
    let mut c = std::process::Command::new("ffmpeg");
    c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc=s=320x180:r=10:d=10800", "-f", "lavfi", "-i"]);
    c.args([
        "sine=440:d=10800:r=48000",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-g",
        "100",
        "-c:a",
        "aac",
        "-shortest",
    ]);
    assert!(c.arg(&file).status().unwrap().success());
    let mut s = Stage::with_gpu(vec2(1600.0, 950.0), 1.0, |app| {
        app.set_project(Project::new(320, 180, Fps::new(10, 1), 1, 1), None)
    });
    s.app().incoming.push(file);
    println!(
        "import {:.2} s",
        wait(&mut s, 60, "import", |app| app.ed.project().media.len() == 1 && app.jobs.list().is_empty())
    );
    let id = s.app().ed.project().media[0].id;
    s.app().sel.media.only(id);
    assert!(s.app().run("media-append"));
    let end = s.app().ed.project().seq().end();
    assert!((end.secs() - 10800.0).abs() < 0.2, "{end:?}");
    for t in [10790.0, 5000.0, 9000.5] {
        s.app().seek(Time::from_secs(t));
        let took = wait(&mut s, 20, "the picture", |app| {
            app.engine().and_then(|e| e.frame()).is_some_and(|f| f.exact && f.time == Time::from_secs(t))
        });
        println!("picture at {t}: {took:.2} s");
        assert!(took < 5.0);
    }
    assert!(s.app().run("play"));
    let took = wait(&mut s, 20, "playing", |app| app.playhead > Time::from_secs(9001.5));
    println!("a second played in {took:.2} s");
    s.app().pause();
    assert!(took < 4.0);
}
