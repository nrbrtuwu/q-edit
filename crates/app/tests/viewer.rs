//! The viewer with real pointer events, and pictures of it.
use egui::{Event, Key, Modifiers, PointerButton, pos2, vec2};
use q_edit::testing::{self, Stage};
use q_edit::{App, Panel};
use qedit_core::{Clip, ClipId, Color, Fps, HideStyle, Project, Prop, Source, Time};
use std::time::{Duration, Instant};

fn sample(app: &mut App) {
    app.set_project(testing::sample(), None);
    app.dock.show_panel(Panel::Viewer);
}
/// At 25 s with the logo (V2) at half its size and the title "Wander" (V3) in the middle.
fn logo(app: &mut App) {
    sample(app);
    let id = app.ed.project().seq().video[1].clips[1].id;
    app.ed.live(|p| {
        let c = p.seq_mut().clip_mut(id).unwrap();
        c.props.set(Prop::Zoom, Time::ZERO, 40.0);
        c.props.set(Prop::PosX, Time::ZERO, -500.0);
    });
    app.seek(Time::from_secs(24.5));
}
fn clip(app: &App, track: usize, i: usize) -> ClipId {
    app.ed.project().seq().video[track].clips[i].id
}
fn get(s: &mut Stage, id: ClipId, p: Prop) -> f64 {
    s.app().ed.project().seq().clip(id).unwrap().props.at(p, Time::ZERO)
}
/// A point of the frame on the screen.
fn at(s: &mut Stage, x: f64, y: f64) -> (f32, f32) {
    let p = s.app().ui.viewer.view().unwrap().to_screen((x, y));
    (p.x, p.y)
}
fn click(s: &mut Stage, x: f64, y: f64) {
    let p = at(s, x, y);
    s.hover(p.0, p.1);
    s.button(p, true);
    s.button(p, false);
    s.run();
}
/// Until all pictures are there.
fn settle(s: &mut Stage) {
    let end = Instant::now() + Duration::from_secs(20);
    s.run();
    while (s.app().ui.viewer.busy() || !s.app().jobs.list().is_empty()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
        s.run();
    }
    s.run();
}

#[test]
fn clicking_selects_and_dragging_moves_in_one_step() {
    let mut s = Stage::new(logo);
    let id = clip(s.app(), 1, 1);
    click(&mut s, 460.0, 540.0);
    assert_eq!(s.app().sel.clips.lead(), Some(id));
    let steps = s.app().ed.steps().1;
    let (a, b) = (at(&mut s, 460.0, 540.0), at(&mut s, 700.0, 400.0));
    s.drag(a, b);
    let (x, y) = (get(&mut s, id, Prop::PosX), get(&mut s, id, Prop::PosY));
    assert!((x + 260.0).abs() < 4.0 && (y - 140.0).abs() < 4.0, "{x} {y}");
    assert_eq!(
        (s.app().ed.steps().1, s.app().ed.steps().0.last().copied()),
        (steps + 1, Some("Move picture"))
    );
    // the corner at the lower right, away from the middle
    let c = (700.0 + 216.0, 400.0 + 216.0);
    let (a, b) = (at(&mut s, c.0, c.1), at(&mut s, c.0 + 108.0, c.1 + 108.0));
    s.drag(a, b);
    assert!((get(&mut s, id, Prop::Zoom) - 60.0).abs() < 1.0);
    s.key(Modifiers::CTRL, Key::Z);
    s.key(Modifiers::CTRL, Key::Z);
    assert_eq!((get(&mut s, id, Prop::Zoom), get(&mut s, id, Prop::PosX)), (40.0, -500.0));
    // the arrows move it as long as the picture has the keyboard
    let head = s.app().playhead;
    click(&mut s, 460.0, 540.0);
    s.key(Modifiers::NONE, Key::ArrowRight);
    s.key(Modifiers::SHIFT, Key::ArrowUp);
    assert_eq!((get(&mut s, id, Prop::PosX), get(&mut s, id, Prop::PosY)), (-499.0, 10.0));
    assert_eq!(s.app().playhead, head);
    // beside the frame: nothing is selected, and the arrows move the playhead again
    click(&mut s, -10.0, -10.0);
    assert!(s.app().sel.clips.is_empty());
    s.key(Modifiers::NONE, Key::ArrowRight);
    assert_ne!(s.app().playhead, head);
}

#[test]
fn escape_calls_a_drag_off() {
    let mut s = Stage::new(logo);
    let id = clip(s.app(), 1, 1);
    let (a, b) = (at(&mut s, 460.0, 540.0), at(&mut s, 900.0, 300.0));
    s.hover(a.0, a.1);
    s.button(a, true);
    s.hover((a.0 + b.0) / 2.0, b.1);
    s.hover(b.0, b.1);
    assert_ne!(get(&mut s, id, Prop::PosX), -500.0);
    s.key(Modifiers::NONE, Key::Escape);
    s.hover(b.0 + 20.0, b.1);
    s.button(b, false);
    s.run();
    assert_eq!((get(&mut s, id, Prop::PosX), s.app().ed.editing()), (-500.0, false));
}

#[test]
fn cropping_a_clip_and_the_frame() {
    let mut s = Stage::new(logo);
    let id = clip(s.app(), 1, 1);
    click(&mut s, 460.0, 540.0);
    s.key(Modifiers::NONE, Key::C);
    assert!(s.has("Whole picture") && s.has("Done"));
    // its left edge is at 460 - 216
    let (a, b) = (at(&mut s, 244.0, 540.0), at(&mut s, 244.0 + 86.4, 600.0));
    s.drag(a, b);
    let left = get(&mut s, id, Prop::CropL);
    assert!((left - 20.0).abs() < 1.0, "{left}");
    s.key(Modifiers::NONE, Key::Enter);
    assert!(!s.has("Done") && s.app().sel.clips.contains(id));
    s.app().run("crop-frame");
    s.run();
    s.click("9:16");
    let c = s.app().ed.project().seq().crop.unwrap();
    assert_eq!((c.x, c.y, c.w, c.h), (656.0, 0.0, 608.0, 1080.0));
    let (a, b) = (at(&mut s, 960.0, 540.0), at(&mut s, 700.0, 540.0));
    s.drag(a, b);
    let c = s.app().ed.project().seq().crop.unwrap();
    assert!((c.x - 396.0).abs() < 6.0 && c.w == 608.0, "{c:?}");
    s.click("Whole frame");
    assert_eq!(s.app().ed.project().seq().crop, None);
}

#[test]
fn a_double_click_edits_the_text_in_place() {
    let mut s = Stage::new(logo);
    s.app().seek(Time::from_secs(27.0));
    s.run();
    let id = clip(s.app(), 2, 5);
    let p = at(&mut s, 960.0, 540.0);
    s.hover(p.0, p.1);
    // frames are a quarter of a second long here
    s.app().ctx.options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    for pressed in [true, false, true, false] {
        s.button(p, pressed);
    }
    s.run();
    s.type_text("Away");
    s.key(Modifiers::NONE, Key::Enter);
    s.type_text("we go");
    let text = |s: &mut Stage| s.app().ed.project().seq().clip(id).unwrap().text().unwrap().text.clone();
    assert_eq!(text(&mut s), "Away\nwe go");
    // letters are no shortcuts meanwhile
    assert!(!s.app().transport.playing());
    s.picture("viewer-typing");
    s.key(Modifiers::NONE, Key::Escape);
    s.key(Modifiers::CTRL, Key::Z);
    assert_eq!(text(&mut s), "Wander");
}

#[test]
fn zoom_pan_and_the_time_field() {
    let mut s = Stage::new(logo);
    let before = s.app().ui.viewer.view().unwrap();
    s.key(Modifiers::CTRL, Key::Num1);
    let v = s.app().ui.viewer.view().unwrap();
    assert_eq!((v.zoom(), v.mid().0.round()), (1.0, 960.0));
    let p = pos2(v.area.center().x, v.area.center().y);
    let middle = |pressed| Event::PointerButton {
        pos: p,
        button: PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    };
    s.hover(p.x, p.y);
    s.harness().event(middle(true));
    s.harness().step();
    for i in 1..=6 {
        s.hover(p.x - 10.0 * i as f32, p.y);
    }
    s.harness().event(middle(false));
    s.run();
    assert!((s.app().ui.viewer.view().unwrap().mid().0 - 1020.0).abs() < 8.0);
    s.key(Modifiers::CTRL, Key::Num0);
    assert_eq!(s.app().ui.viewer.view().unwrap(), before);
    s.app().seek(Time::ZERO);
    s.run();
    s.click("Playhead");
    s.type_text("1:02");
    s.key(Modifiers::NONE, Key::Enter);
    assert_eq!(s.app().playhead, Time::from_secs(62.0));
    s.click("Playhead");
    s.type_text("-2s");
    s.key(Modifiers::NONE, Key::Enter);
    assert_eq!(s.app().playhead, Time::from_secs(60.0));
}

#[test]
fn quality_and_proxies_are_in_one_menu() {
    let mut s = Stage::new(sample);
    s.click("Automatic");
    s.click("Half");
    assert_eq!(s.app().settings.playback.quality, q_edit::settings::Quality::Half);
    let proxies = s.app().settings.playback.use_proxies;
    s.click("Half");
    s.click("Use proxies");
    assert_eq!(s.app().settings.playback.use_proxies, !proxies);
}

/// Nothing is drawn anew while nothing moves.
#[test]
fn it_rests_when_nothing_happens() {
    let mut s = Stage::new(logo);
    settle(&mut s);
    s.harness().step();
    let ctx = s.app().ctx.clone();
    assert!(!ctx.has_requested_repaint(), "{:?}", ctx.repaint_causes());
}

fn with_source(app: &mut App) {
    sample(app);
    let id = app.ed.project().media.iter().find(|m| m.name.contains("dawn")).unwrap().id;
    q_edit::panels::source::open(app, id, None);
}

#[test]
fn marks_in_the_source_say_what_goes_onto_the_timeline() {
    let mut s = Stage::new(with_source);
    let media =
        |s: &mut Stage| s.app().ed.project().media.iter().find(|m| m.name.contains("dawn")).unwrap().clone();
    let head = s.app().playhead;
    s.key(Modifiers::SHIFT, Key::ArrowRight);
    s.key(Modifiers::NONE, Key::ArrowRight);
    let at = q_edit::panels::source::playhead(s.app()).unwrap();
    assert_eq!((s.app().fps().frame(at), s.app().playhead), (31, head));
    s.key(Modifiers::NONE, Key::I);
    s.key(Modifiers::SHIFT, Key::ArrowRight);
    s.key(Modifiers::NONE, Key::O);
    let m = media(&mut s);
    assert_eq!((m.mark_in, m.mark_out), (Some(s.app().fps().time(31)), Some(s.app().fps().time(62))));
    assert_eq!(s.app().ed.project().seq().mark_in, None);
    // comma inserts it at the timeline's playhead
    let len = s.app().ed.project().seq().video[0].end();
    s.key(Modifiers::NONE, Key::Comma);
    let seq = s.app().ed.project().seq().clone();
    assert_eq!(seq.video[0].end() - len, seq.fps.time(31));
    let new = seq.video[0].clips.iter().find(|c| c.offset == m.mark_in.unwrap()).unwrap();
    assert_eq!((new.start, new.dur), (head, seq.fps.time(31)));
    s.key(Modifiers::CTRL, Key::Z);
    // on top nothing is covered
    let before = s.app().ed.project().seq().clips().count();
    s.app().run("source-on-top");
    assert!(s.app().ed.project().seq().clips().count() > before);
    // in the timeline the same keys mean the timeline again
    s.app().focus = Panel::Timeline;
    s.app().seek(Time::from_secs(3.0));
    s.key(Modifiers::NONE, Key::I);
    assert_eq!(s.app().ed.project().seq().mark_in, Some(Time::from_secs(3.0)));
}

/// Full screen and the picture on another screen, which is a window inside this one here.
#[test]
fn the_picture_on_whole_screens() {
    let mut s = Stage::new(logo);
    s.key(Modifiers::NONE, Key::F11);
    assert!(s.has("Picture in full screen") && !s.has("Picture"));
    let head = s.app().playhead;
    s.key(Modifiers::NONE, Key::Period);
    assert!(s.app().playhead > head);
    s.key(Modifiers::NONE, Key::Escape);
    assert!(s.has("Picture") && !s.app().ui.viewer.cinema.on);
    s.app().ui.viewer.second.on = true;
    s.run();
    assert!(s.app().ui.viewer.second.size().is_some());
    s.app().ui.viewer.second.on = false;
    s.run();
    assert!(s.app().ui.viewer.second.size().is_none() && s.has("Picture"));
}

/// Until the source has its picture; engines work in the background.
fn wait(s: &mut Stage, secs: f64) {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(15));
        s.harness().step();
    }
}

/// The colours a quarter and three quarters across the picture that is shown, once it is the exact one.
fn colors(s: &mut Stage) -> [[u8; 3]; 2] {
    wait(s, 0.2);
    settle(s);
    let gpu = s.app().engine().unwrap().gpu().clone();
    let p = s.app().shown_picture().unwrap().1.clone();
    assert!(p.exact);
    let data = qedit_render::read_rgba(&gpu, &p.surface.texture).unwrap();
    let (w, h) = (p.surface.texture.width() as usize, p.surface.texture.height() as usize);
    [w / 4, w * 3 / 4].map(|x| {
        let i = (h / 2 * w + x) * 4;
        [data[i], data[i + 1], data[i + 2]]
    })
}

#[test]
fn before_and_after_come_from_the_engine() {
    let mut s = Stage::with_gpu(vec2(1200.0, 700.0), 1.0, |app| {
        let mut p = Project::new(320, 180, Fps::new(30, 1), 1, 1);
        let red = Source::Solid { color: Color::rgb(220, 40, 40) };
        let mut c = Clip::new(ClipId(p.new_id()), red, Time::ZERO, Time::from_secs(2.0));
        c.props.set(Prop::Saturation, Time::ZERO, -100.0);
        p.seq_mut().video[0].clips.push(c);
        app.set_project(p, None);
        app.dock.show_panel(Panel::Viewer);
    });
    let red = |c: [u8; 3]| c[0] > 200 && c[1] < 60;
    let grey = |c: [u8; 3]| c[0].abs_diff(c[1]) < 4 && c[1].abs_diff(c[2]) < 4;
    let c = colors(&mut s);
    assert!(grey(c[0]) && grey(c[1]), "{c:?}");
    // the scopes measure this very picture
    let shown = s.app().shown_picture().unwrap().1.surface.texture.clone();
    assert_eq!(q_edit::panels::color::viewer_picture(s.app()), Some(shown));
    s.app().run("compare");
    let c = colors(&mut s);
    assert!(red(c[0]) && grey(c[1]), "{c:?}");
    s.app().run("compare");
    s.app().ui.color.before = true;
    let c = colors(&mut s);
    assert!(red(c[0]) && red(c[1]), "{c:?}");
    s.app().ui.color.before = false;
    // far into the picture only what is in view is drawn, a pixel for each of its own
    for _ in 0..12 {
        s.app().run("picture-closer");
    }
    colors(&mut s);
    let p = s.app().shown_picture().unwrap().1.clone();
    assert_eq!(s.app().ui.viewer.view().unwrap().zoom(), 8.0);
    assert!(p.part.w < 320.0 && p.surface.texture.width() as f64 == p.part.w, "{:?}", p.part);
    // the project itself was never touched
    assert_eq!((s.app().ed.steps().1, s.app().ed.project().sequences.len()), (0, 1));
}

/// The engine's picture gets on the screen, and an edit changes it.
#[test]
#[ignore]
fn the_engine_shows_what_is_edited() {
    let mut s = Stage::with_gpu(vec2(1600.0, 950.0), 1.0, logo);
    settle(&mut s);
    let first = s.app().shown_picture().map(|p| (p.1.number, p.1.exact)).expect("a picture");
    assert!(first.1);
    let id = clip(s.app(), 1, 1);
    s.app().ed.edit("Move", |p| p.seq_mut().clip_mut(id).unwrap().props.set(Prop::PosX, Time::ZERO, 200.0));
    wait(&mut s, 0.5);
    settle(&mut s);
    let next = s.app().shown_picture().map(|p| p.1.number).unwrap();
    assert!(next > first.0);
    // playing moves on, and at the end everything is quiet
    s.app().play();
    let begin = Instant::now();
    while s.app().playhead < Time::from_secs(24.9) {
        assert!(begin.elapsed() < Duration::from_secs(20), "{:?}", s.app().engine().map(|e| e.stats()));
        wait(&mut s, 0.02);
    }
    s.app().pause();
    settle(&mut s);
    wait(&mut s, 0.5);
    let ctx = s.app().ctx.clone();
    s.harness().step();
    assert!(!ctx.has_requested_repaint(), "{:?}", ctx.repaint_causes());
}

/// Pictures to look at; they need the demo footage: QEDIT_DEMO.
#[test]
#[ignore]
fn pictures() {
    let mut s = Stage::with_gpu(vec2(1600.0, 950.0), 1.0, logo);
    let id = clip(s.app(), 1, 1);
    s.app().ed.live(|p| {
        let c = p.seq_mut().clip_mut(id).unwrap();
        let from = c.offset;
        c.props.param_mut(Prop::PosX).set_key(from, -500.0);
        c.props.param_mut(Prop::PosX).set_key(from + Time::from_secs(3.0), 420.0);
        c.props.param_mut(Prop::PosY).set_key(from, 0.0);
        c.props.param_mut(Prop::PosY).set_key(from + Time::from_secs(1.5), 260.0);
        c.props.param_mut(Prop::PosY).set_key(from + Time::from_secs(3.0), -100.0);
    });
    s.app().sel.set_clips([id]);
    settle(&mut s);
    let p = at(&mut s, 470.0, 500.0);
    s.hover(p.0, p.1);
    s.picture("viewer");
    s.app().run("guide-thirds");
    s.app().run("compare");
    s.app().ed.live(|p| p.seq_mut().video[0].clips[4].props.set(Prop::Saturation, Time::ZERO, -90.0));
    s.app().ed.live(|p| {
        let id = ClipId(p.new_id());
        let hide = Source::Hide { style: HideStyle::Blur, ellipse: false, color: Color::BLACK };
        let c = Clip::new(id, hide, Time::from_secs(20.0), Time::from_secs(3.0));
        p.seq_mut().video[1].clips.insert(1, c);
    });
    let id = clip(s.app(), 1, 1);
    s.app().seek(Time::from_secs(21.5));
    s.app().sel.set_clips([id]);
    s.app().dock.maximize(Some(Panel::Viewer));
    settle(&mut s);
    s.picture("viewer-compare");
    let mut s = Stage::with_gpu(vec2(1100.0, 700.0), 1.5, logo);
    s.app().seek(Time::from_secs(9.0));
    s.run();
    s.app().run("crop");
    settle(&mut s);
    s.click("4:5");
    let (a, b) = (at(&mut s, 960.0, 540.0), at(&mut s, 800.0, 540.0));
    s.hover(a.0, a.1);
    s.button(a, true);
    s.hover((a.0 + b.0) / 2.0, a.1);
    s.hover(b.0, b.1);
    settle(&mut s);
    s.picture("viewer-crop");
    let mut s = Stage::with_gpu(vec2(1100.0, 700.0), 1.5, logo);
    s.app().seek(Time::from_secs(28.9));
    s.app().dock.maximize(Some(Panel::Viewer));
    settle(&mut s);
    s.app().ctx.options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    let p = at(&mut s, 960.0, 540.0);
    s.hover(p.0, p.1);
    for pressed in [true, false, true, false] {
        s.button(p, pressed);
    }
    s.run();
    s.type_text("Wander far");
    s.key(Modifiers::NONE, Key::Enter);
    s.type_text("and away");
    for _ in 0..4 {
        s.key(Modifiers::SHIFT, Key::ArrowLeft);
    }
    wait(&mut s, 2.0); // Windows' software renderer is slow
    s.picture("viewer-text");
    let mut s = Stage::with_gpu(vec2(1600.0, 950.0), 1.0, with_source);
    for (key, m) in [(Key::ArrowRight, Modifiers::SHIFT), (Key::I, Modifiers::NONE)] {
        s.key(m, key);
    }
    for _ in 0..4 {
        s.key(Modifiers::SHIFT, Key::ArrowRight);
    }
    s.key(Modifiers::NONE, Key::O);
    wait(&mut s, 2.5);
    s.picture("source");
    s.app().focus = Panel::Viewer;
    s.app().dock.show_panel(Panel::Viewer);
    s.app().run("full-screen");
    s.hover(800.0, 600.0);
    settle(&mut s);
    s.hover(810.0, 900.0);
    s.picture("viewer-full");
}
