//! Playing with the real engine, drawn by Windows' software renderer, without a sound.
use egui::{Key, Modifiers, vec2};
use q_edit::testing::Stage;
use qedit_core::*;
use std::time::{Duration, Instant};

/// Half a second of red, half a second of green.
fn project() -> Project {
    let mut p = Project::new(320, 180, Fps::new(30, 1), 1, 1);
    for (i, color) in [Color::rgb(220, 40, 40), Color::rgb(40, 200, 60)].into_iter().enumerate() {
        let (id, half) = (ClipId(p.new_id()), Time::from_secs(0.5));
        let at = Time::from_secs(i as f64 * 0.5);
        p.seq_mut().video[0].clips.push(Clip::new(id, Source::Solid { color }, at, half));
    }
    p
}

fn until(s: &mut Stage, what: &str, f: impl Fn(&mut q_edit::App) -> bool) {
    let t = Instant::now();
    while !f(s.app()) {
        assert!(t.elapsed() < Duration::from_secs(30), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(3));
        s.harness().step();
    }
}

#[test]
fn space_plays_to_the_end_and_the_picture_follows() {
    let mut s = Stage::with_gpu(vec2(1200.0, 700.0), 1.0, |app| app.set_project(project(), None));
    let shows = |at: f64| {
        let at = Time::from_secs(at);
        move |app: &mut q_edit::App| {
            app.engine().and_then(|e| e.frame()).is_some_and(|f| f.exact && f.time == at)
        }
    };
    until(&mut s, "the first picture", shows(0.0));
    assert!(s.app().engine().unwrap().sound_device().is_none(), "tests are silent");
    s.app().run("play");
    until(&mut s, "moving", |app| app.playhead > Time::from_secs(0.1) && app.transport.playing());
    until(&mut s, "the end", |app| !app.transport.playing());
    assert_eq!(s.app().playhead, Time::from_secs(1.0));
    s.key(Modifiers::NONE, Key::Home);
    assert_eq!(s.app().playhead, Time::ZERO);
    s.app().seek(Time::from_secs(0.7));
    until(&mut s, "the place it was moved to", shows(0.7));
    // a change of the project is seen without moving
    let before = s.app().engine().unwrap().frame().unwrap().number;
    s.app().ed.edit("Change colour", |p| p.seq_mut().background = Color::rgb(1, 2, 3));
    until(&mut s, "a new picture", move |app| app.engine().unwrap().frame().unwrap().number > before);
}
