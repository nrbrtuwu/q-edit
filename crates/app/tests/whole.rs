//! A whole video from the first click to the finished file, the way somebody would make it: with the demo footage of
//! the example `demo_footage` (QEDIT_DEMO), offscreen and silent. Without the footage there is nothing to do.
use egui::{Key, Modifiers, vec2};
use image::RgbaImage;
use q_edit::App;
use q_edit::panels::Panel;
use q_edit::panels::queue::Phase;
use q_edit::testing::Stage;
use qedit_core::*;
use qedit_media::{FrameSpec, Tools, probe, whisper};
use std::path::Path;
use std::time::{Duration, Instant};

const NONE: Modifiers = Modifiers::NONE;

fn wait(s: &mut Stage, secs: u64, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(s.app()) {
        assert!(t.elapsed() < Duration::from_secs(secs), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(5));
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
fn pick(app: &mut App, names: &[&str]) {
    let p = app.ed.project().clone();
    let id = |n: &&str| {
        p.media.iter().find(|m| m.path.file_stem().unwrap() == *n).unwrap_or_else(|| panic!("{n}")).id
    };
    app.sel.media.set(names.iter().map(id).collect::<Vec<_>>());
}
/// Everything about the clips that has to come back after undo, save and open.
fn say(p: &Project) -> serde_json::Value {
    let mut v = serde_json::to_value(p).unwrap();
    v["last_id"] = 0.into();
    for m in v["media"].as_array_mut().unwrap() {
        m["rel"] = serde_json::Value::Null;
    }
    v
}
/// Mean difference of the colours, 0 to 255.
fn differ(a: &RgbaImage, b: &RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: u64 = a
        .pixels()
        .zip(b.pixels())
        .map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i]) as u64).sum::<u64>())
        .sum();
    sum as f64 / (a.width() * a.height() * 3) as f64
}
fn frame_of(path: &Path, t: Time, w: u32, h: u32) -> RgbaImage {
    let (_, info) = probe(path).unwrap();
    let spec = FrameSpec {
        path: path.into(),
        kind: MediaKind::Video,
        fps: info.fps.unwrap(),
        info,
        start: t,
        speed: 1.0,
        warp: None,
        reversed: false,
        width: w,
        height: h,
        hw: false,
        background: false,
        keys: false,
    };
    RgbaImage::from_raw(w, h, qedit_media::still(&spec).unwrap().rgba()).unwrap()
}

#[test]
fn a_video_from_start_to_finish() {
    let demo = q_edit::testing::demo();
    if !demo.join("dawn_mountains.mp4").exists() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut s = Stage::with_gpu(vec2(1600.0, 950.0), 1.0, |_| {});

    // a new project, through its window
    s.key(Modifiers::CTRL, Key::N);
    s.click("Create");
    assert!(s.app().has_project());
    let first = say(s.app().ed.project());

    // a whole folder of files
    s.app().incoming.push(demo);
    wait(&mut s, 60, "the import", |app| app.ed.project().media.len() >= 10 && app.jobs.list().is_empty());

    // six videos in a row, five seconds each
    let films =
        ["dawn_mountains", "sunset_ocean", "forest_fog", "city_night", "northern_lights", "above_clouds"];
    pick(s.app(), &films);
    run(&mut s, "media-append");
    for i in 0..films.len() {
        let app = s.app();
        app.sel.clear();
        app.seek(sec(5.0 * (i + 1) as f64));
        run(&mut s, "trim-end");
    }
    {
        let seq = s.app().ed.project().seq().clone();
        assert_eq!((seq.video[0].clips.len(), seq.audio[0].clips.len()), (6, 6));
        assert_eq!(seq.end(), sec(30.0));
        assert!(
            seq.video[0]
                .clips
                .iter()
                .zip(&seq.audio[0].clips)
                .all(|(v, a)| v.link == a.link && v.dur == a.dur)
        );
    }
    // transitions at all cuts
    let all: Vec<ClipId> = s.app().ed.project().seq().video[0].clips[1..].iter().map(|c| c.id).collect();
    s.app().sel.set_clips(all);
    run(&mut s, "transition-add");
    let seq = s.app().ed.project().seq().clone();
    assert!(seq.video[0].clips[1..].iter().all(|c| c.trans_in.is_some()), "a transition at every cut");

    // a title, typed right away
    s.app().sel.clear();
    s.app().seek(sec(0.5));
    s.key(NONE, Key::T);
    for _ in 0..4 {
        s.run();
    }
    s.type_text("Wander");
    let p = s.app().ed.project().clone();
    let title = p.seq().clips().find(|(_, c)| c.text().is_some()).expect("a title");
    assert_eq!(title.1.text().unwrap().text, "Wander");
    let title = title.1.id;
    s.key(NONE, Key::Escape);

    // the voice and the music: on tracks of their own, nothing is overwritten
    s.app().sel.clear();
    s.app().seek(sec(5.0));
    pick(s.app(), &["voice_travel"]);
    run(&mut s, "media-add");
    let voice = s.app().sel.clips.lead().unwrap();
    s.app().seek(Time::ZERO);
    pick(s.app(), &["music"]);
    run(&mut s, "media-add");
    let music = s.app().sel.clips.lead().unwrap();
    let seq = s.app().ed.project().seq().clone();
    assert_eq!(seq.audio[0].clips.len(), 6, "the sound of the videos is still there");
    let (voice_at, music_at) = (seq.find(voice).unwrap().0, seq.find(music).unwrap().0);
    assert_ne!(voice_at, music_at);
    s.app().sel.track = Some(music_at);
    run(&mut s, "track-music");
    assert!(s.app().ed.project().seq().track(music_at).unwrap().duck);

    // loudness of the voice
    s.app().sel.set_clips([voice]);
    run(&mut s, "match-loudness");
    wait(&mut s, 30, "the loudness", |app| app.jobs.list().is_empty());

    // captions from the voice
    let speech = Tools::get().is_some_and(|t| t.whisper.is_some()) && whisper::models()[0].installed();
    if speech {
        s.app().settings.captions.model = q_edit::settings::SpeechModel::Fast;
        s.app().settings.captions.language = "en".into();
        s.app().sel.set_clips([voice]);
        run(&mut s, "captions-create");
        s.click("Create");
        wait(&mut s, 120, "the captions", |app| {
            app.jobs.list().is_empty() && app.ed.project().seq().clips().any(|(_, c)| c.is_caption())
        });
        let seq = s.app().ed.project().seq().clone();
        let made: Vec<&Clip> = seq.clips().map(|x| x.1).filter(|c| c.is_caption()).collect();
        assert!(made.len() > 8, "{}", made.len());
        assert!(made.iter().any(|c| c.text().unwrap().text.to_lowercase().contains("journey")));
        assert!(made.iter().all(|c| c.start >= sec(5.0) && c.end() <= sec(27.0)));
    }

    // colours, a blur box, movement
    let clip = s.app().ed.project().seq().video[0].clips[2].id;
    s.app().sel.set_clips([clip]);
    s.app().seek(sec(11.0));
    s.app().ed.edit("Change colours", |p| {
        let c = p.seq_mut().clip_mut(clip).unwrap();
        c.props.set(Prop::Saturation, Time::ZERO, 40.0);
        c.props.set(Prop::Temperature, Time::ZERO, 25.0);
        c.backdrop = Backdrop::Blur;
    });
    run(&mut s, "blur-box");
    let p = s.app().ed.project().clone();
    let hide =
        p.seq().clips().find(|(_, c)| matches!(c.source, Source::Hide { .. })).expect("a blur box").1.id;
    s.app().sel.set_clips([title]);
    s.app().seek(sec(1.0));
    run(&mut s, "keyframe-add");
    s.app().seek(sec(3.0));
    s.app().ed.edit("Change zoom", |p| {
        let c = p.seq_mut().clip_mut(title).unwrap();
        let t = c.source_time(sec(3.0));
        c.props.param_mut(Prop::Zoom).set_key(t, 180.0);
    });
    let zoom =
        |s: &mut Stage, t: f64| s.app().ed.project().seq().clip(title).unwrap().get(Prop::Zoom, sec(t));
    assert_eq!((zoom(&mut s, 1.0), zoom(&mut s, 3.0)), (100.0, 180.0));
    assert!(zoom(&mut s, 2.0) > 110.0 && zoom(&mut s, 2.0) < 170.0);

    // a cut in the middle and a part that goes, with everything after it
    s.app().sel.clear();
    s.app().seek(sec(28.0));
    run(&mut s, "split");
    let last = s.app().ed.project().seq().video[0].clips.last().unwrap().id;
    let pair = edit::linked(s.app().ed.project().seq(), &[last]);
    s.app().sel.set_clips(pair);
    run(&mut s, "delete");
    wait(&mut s, 30, "the thumbnails", |app| app.jobs.list().is_empty());
    s.app().seek(sec(12.0));
    s.run();
    s.picture("whole");

    // saved, closed, opened again: the same project
    let file = dir.path().join("Whole film.qedit");
    s.app().file = Some(file.clone());
    run(&mut s, "save");
    assert!(!s.app().ed.dirty());
    let made = say(s.app().ed.project());

    // everything undone and done again
    let n = s.app().ed.steps().0.len();
    assert!(n > 15, "{n} steps");
    while s.app().ed.steps().1 > 0 {
        run(&mut s, "undo");
    }
    assert_eq!(say(s.app().ed.project()), first, "back to the empty project");
    while s.app().ed.steps().1 < s.app().ed.steps().0.len() {
        run(&mut s, "redo");
    }
    assert_eq!(say(s.app().ed.project()), made, "everything is back");
    run(&mut s, "close");
    assert!(!s.app().has_project());
    s.app().open_files(vec![file.clone()]);
    wait(&mut s, 30, "the project", |app| app.has_project());
    assert_eq!(say(s.app().ed.project()), made, "the file has everything");
    assert!(s.app().ed.project().seq().clip(hide).is_some());

    // the export, from its page
    run(&mut s, "export");
    s.app().ui.export.folder = Some(dir.path().to_owned());
    s.app().ui.export.name = "film".into();
    s.app().ui.export.settings.size = qedit_engine::export::Size::Short(720);
    s.app().dock.show_panel(Panel::Queue);
    run(&mut s, "export-now");
    wait(&mut s, 280, "the export", |app| {
        app.ui.queue.list.first().is_some_and(|e| !matches!(e.phase, Phase::Waiting | Phase::Running))
    });
    let done = match &s.app().ui.queue.list[0].phase {
        Phase::Done(d) => d.clone(),
        other => panic!("{other:?}"),
    };
    println!("exported {} frames with {:?} in {:?}", done.frames, done.encoder, done.took);
    let (_, info) = probe(&done.path).unwrap();
    let end = s.app().ed.project().seq().end();
    assert_eq!((info.width, info.height, info.audio.len()), (1280, 720, 1));
    assert!((info.dur.secs() - end.secs()).abs() < 0.05, "{:?} {:?}", info.dur, end);
    let left = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|f| f.path().to_string_lossy().contains("exporting"));
    assert_eq!(left.count(), 0);
    for t in [0.0, 1.5, 3.0, 5.0, 8.0, 11.0, 14.5, 20.0, 25.1, 27.5] {
        let want = s.app().engine().unwrap().snapshot(sec(t), 1280, 720).unwrap();
        let got = frame_of(&done.path, sec(t), 1280, 720);
        let d = differ(&want, &got);
        if d > 3.0 {
            want.save(dir.path().join("want.png")).unwrap();
        }
        assert!(d < 3.0, "at {t} s the file differs from the preview by {d:.2}");
    }
}
