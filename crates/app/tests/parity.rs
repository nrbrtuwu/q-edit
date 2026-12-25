//! What version 2 could do, with real files (QEDIT_DEMO), offscreen and silent. Without the footage there is nothing
//! to do.
use egui::{Key, Modifiers, vec2};
use image::RgbaImage;
use q_edit::App;
use q_edit::panels::viewer::Mode;
use q_edit::testing::{self, Stage};
use qedit_core::*;
use std::time::{Duration, Instant};

fn wait(s: &mut Stage, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(s.app()) {
        assert!(t.elapsed() < Duration::from_secs(40), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(4));
        s.harness().step();
    }
    s.run();
}
fn sec(s: f64) -> Time {
    Time::from_secs(s)
}
fn run(s: &mut Stage, id: &str) {
    assert!(s.app().run(id), "{id} isn't possible now");
    s.run();
}
/// A project with these files in the media pool; None without the footage.
fn stage(files: &[&str]) -> Option<Stage> {
    let demo = testing::demo();
    let files: Vec<_> = files.iter().map(|f| demo.join(f)).collect();
    if !files[0].exists() {
        return None;
    }
    let n = files.len();
    let mut s = Stage::with_gpu(vec2(1500.0, 900.0), 1.0, move |app| {
        app.set_project(Project::new(1280, 720, Fps::new(30, 1), 2, 2), None);
        app.incoming.extend(files);
    });
    wait(&mut s, "the import", |app| app.ed.project().media.len() == n && app.jobs.list().is_empty());
    s.app().sel = Default::default();
    Some(s)
}
fn add(s: &mut Stage, media: usize, at: f64) -> ClipId {
    let id = s.app().ed.project().media[media].id;
    s.app().sel.clear();
    s.app().sel.track = None;
    s.app().sel.media.only(id);
    s.app().seek(sec(at));
    run(s, "media-add");
    s.app().sel.clips.lead().expect("a new clip")
}
fn picture(s: &mut Stage, t: f64) -> RgbaImage {
    s.app().seek(sec(t));
    wait(s, "the engine", |app| app.engine().is_some());
    s.app().engine().unwrap().snapshot(sec(t), 640, 360).unwrap()
}
fn differ(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let sum: u64 = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    sum as f64 / a.as_raw().len() as f64
}

#[test]
fn a_frozen_frame_looks_like_the_video() {
    let Some(mut s) = stage(&["city_night.mp4"]) else { return };
    add(&mut s, 0, 0.0);
    let before = picture(&mut s, 4.0);
    let after = picture(&mut s, 4.5);
    s.app().seek(sec(4.0));
    run(&mut s, "freeze-frame");
    wait(&mut s, "the frame", |app| app.jobs.list().is_empty());
    let seq = s.app().ed.project().seq().clone();
    assert_eq!((seq.video[0].clips.len(), seq.end()), (3, sec(11.0)));
    for (t, want) in [(4.0, &before), (5.9, &before), (6.5, &after)] {
        let d = differ(&picture(&mut s, t), want);
        assert!(d < 1.0, "{d:.2} at {t}");
    }
    // the sound stops there and goes on with the picture
    assert!(seq.audio[0].at(sec(5.0)).is_none() && seq.audio[0].at(sec(6.5)).is_some());
}

#[test]
fn pauses_are_cut_out() {
    let Some(mut s) = stage(&["voice_travel.wav"]) else { return };
    let voice = add(&mut s, 0, 0.0);
    let before = s.app().ed.project().seq().end();
    s.app().sel.set_clips([voice]);
    run(&mut s, "cut-pauses");
    for _ in 0..400 {
        if s.has("Cut") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        s.run();
    }
    s.key(Modifiers::NONE, Key::Enter);
    let seq = s.app().ed.project().seq().clone();
    assert!(seq.audio[0].clips.len() > 3 && seq.end() < before - sec(1.0), "{:?} {before:?}", seq.end());
    assert!(seq.audio[0].clips.windows(2).all(|c| c[0].end() == c[1].start), "no gaps");
}

#[test]
fn a_template_grows_with_the_video() {
    let Some(mut s) = stage(&["city_night.mp4", "logo.png"]) else { return };
    add(&mut s, 0, 0.0);
    let id = add(&mut s, 1, 0.0);
    let seq = s.app().ed.project().seq().clone();
    assert_eq!(
        (seq.find(id).unwrap().0, seq.video[0].clips.len()),
        (TrackRef::video(1), 1),
        "it lies over the video"
    );
    s.app().ed.edit("Smaller", |p| {
        let c = p.seq_mut().clip_mut(id).unwrap();
        c.props.set(Prop::Zoom, Time::ZERO, 30.0);
        c.props.set(Prop::PosX, Time::ZERO, 400.0);
    });
    // transparent corners show what is under them
    let shot = picture(&mut s, 1.0);
    if let Some(dir) = std::env::var_os("QEDIT_PICTURES") {
        shot.save(std::path::PathBuf::from(dir).join("parity_logo.png")).unwrap();
    }
    let corner = shot.get_pixel(320 + 200 - 52, 180 - 52);
    assert!(
        corner[0] as u32 + corner[1] as u32 + corner[2] as u32 > 20,
        "the logo has black corners: {corner:?}"
    );

    s.app().sel.clear();
    run(&mut s, "template-save");
    s.click("Name of the template");
    s.key(Modifiers { ctrl: true, command: true, ..Modifiers::NONE }, Key::A);
    s.type_text("Parity test");
    s.click("Save");
    wait(&mut s, "the template", |app| app.jobs.list().is_empty());
    let t = templates::list().into_iter().find(|t| t.name == "Parity test").expect("a template");
    let preview = t.preview.clone().expect("a picture of it");
    assert!(image::open(preview).unwrap().width() > 100);
    let file = std::fs::read_dir(&t.dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|f| f.extension().is_some_and(|e| e == "qedit"));
    s.app().ed.mark_saved();
    s.app().open_project(&file.unwrap());
    wait(&mut s, "the new project", |app| app.ed.project().media.len() == 1);
    assert!(s.app().file.is_none(), "it has no file yet");
    s.app().incoming.push(testing::demo().join("above_clouds.mp4"));
    wait(&mut s, "the import", |app| app.ed.project().media.len() == 2 && app.jobs.list().is_empty());
    s.app().sel.track = None;
    let video = s.app().ed.project().media.iter().find(|m| m.kind == MediaKind::Video).unwrap().id;
    s.app().sel.media.only(video);
    run(&mut s, "media-append");
    let seq = s.app().ed.project().seq().clone();
    assert_eq!(seq.video[0].clips[0].start, Time::ZERO, "the video starts at the beginning");
    assert_eq!(
        (seq.end(), seq.video[1].clips[0].end()),
        (sec(8.0), sec(8.0)),
        "the logo is as long as the video"
    );
    templates::delete(&t).unwrap();
}

#[test]
fn the_first_video_sets_the_frame_rate() {
    let Some(mut s) = stage(&["sunset_ocean.mp4"]) else { return };
    add(&mut s, 0, 0.0);
    assert_eq!(s.app().ed.project().seq().fps, Fps::new(60, 1));
}

#[test]
fn a_blur_box_hides_what_is_under_it() {
    let Some(mut s) = stage(&["city_night.mp4"]) else { return };
    add(&mut s, 0, 0.0);
    let sharp = picture(&mut s, 3.0);
    s.key(Modifiers::SHIFT, Key::B);
    let seq = s.app().ed.project().seq().clone();
    let (track, hide) =
        seq.clips().find(|(_, c)| matches!(c.source, Source::Hide { .. })).expect("a blur box");
    assert_eq!((track, hide.start, hide.end()), (TrackRef::video(1), sec(3.0), sec(9.0)));
    let blurred = picture(&mut s, 3.0);
    let part = |i: &RgbaImage, x, y| image::imageops::crop_imm(i, x, y, 100, 50).to_image();
    assert!(differ(&part(&sharp, 270, 170), &part(&blurred, 270, 170)) > 3.0, "it is still to be seen");
    assert!(differ(&part(&sharp, 0, 0), &part(&blurred, 0, 0)) < 0.5, "only the box");
}

#[test]
fn files_dropped_on_the_start_screen_are_a_project() {
    let demo = testing::demo();
    if !demo.join("forest_fog.mp4").exists() {
        return;
    }
    let mut s = Stage::with_gpu(vec2(1500.0, 900.0), 1.0, |_| {});
    assert!(!s.app().has_project() && s.has("Start from your files…"));
    s.app().open_files(["forest_fog.mp4", "dunes.png", "music.wav"].map(|f| demo.join(f)).to_vec());
    wait(&mut s, "the import", |app| app.ed.project().media.len() == 3 && app.jobs.list().is_empty());
    let seq = s.app().ed.project().seq().clone();
    assert_eq!((seq.width, seq.height, seq.fps), (1080, 1920, Fps::new(30, 1)));
    assert_eq!((seq.video[0].clips.len(), seq.audio[1].clips.len()), (2, 1));
    assert_eq!(seq.audio[1].clips[0].start, Time::ZERO);
    // media that comes later only goes into the pool
    s.app().open_files(vec![demo.join("logo.png")]);
    wait(&mut s, "the import", |app| app.ed.project().media.len() == 4);
    assert_eq!(s.app().ed.project().seq().clips().count(), 4);
}

#[test]
fn escape_ends_cropping() {
    let mut s = Stage::new(|app| app.set_project(testing::sample(), None));
    let mode = |s: &mut Stage| s.app().ui.viewer.mode;
    s.key(Modifiers::SHIFT, Key::C);
    assert_eq!(mode(&mut s), Mode::CropFrame);
    s.key(Modifiers::NONE, Key::Escape);
    assert_eq!(mode(&mut s), Mode::Move);
}
