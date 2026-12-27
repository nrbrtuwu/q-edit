//! Masks drawn and changed on the picture with real pointer events, and pictures of that.
use egui::{Key, Modifiers, vec2};
use q_edit::testing::{self, Stage};
use q_edit::{App, Panel};
use qedit_core::{ClipId, Mask, MaskShape, Prop, Source, Time};

/// The first video at 2 s, selected.
fn film(app: &mut App) {
    app.set_project(testing::sample(), None);
    app.dock.show_panel(Panel::Viewer);
    app.dock.show_panel(Panel::Inspector);
    app.seek(Time::from_secs(2.0));
    let id = app.ed.project().seq().video[0].clips[0].id;
    app.sel.set_clips([id]);
}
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
fn drag(s: &mut Stage, a: (f64, f64), b: (f64, f64)) {
    let (a, b) = (at(s, a.0, a.1), at(s, b.0, b.1));
    s.drag(a, b);
}
fn mask(s: &mut Stage) -> Mask {
    let app = s.app();
    app.sel.lead(app.ed.project()).unwrap().masks.last().unwrap().clone()
}
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} should be {b}");
}

#[test]
fn a_shape_is_added_moved_resized_and_softened() {
    let mut s = Stage::sized(vec2(1600.0, 1700.0), 1.0, film);
    s.run();
    s.app().run("mask-rectangle");
    s.run();
    let m = mask(&mut s);
    assert_eq!((m.shape.clone(), m.props.at(Prop::MaskW, Time::ZERO)), (MaskShape::Rectangle, 50.0));
    let get = |s: &mut Stage, p: Prop| mask(s).props.at(p, Time::ZERO);
    drag(&mut s, (960.0, 540.0), (1152.0, 432.0));
    near(get(&mut s, Prop::MaskX), 10.0, 0.3);
    near(get(&mut s, Prop::MaskY), 10.0, 0.4);
    // the corner at the lower right; the one opposite stays
    drag(&mut s, (1152.0 + 480.0, 432.0 + 270.0), (1152.0 + 672.0, 432.0 + 378.0));
    near(get(&mut s, Prop::MaskW), 60.0, 0.4);
    near(get(&mut s, Prop::MaskX), 15.0, 0.4);
    s.key(Modifiers::CTRL, Key::Z);
    near(get(&mut s, Prop::MaskW), 50.0, 0.01);
    // the numbers beside it
    s.click("Invert");
    assert!(mask(&mut s).invert);
    s.click("Add feather keyframe");
    assert!(mask(&mut s).props.animated(Prop::MaskFeather));
    // Esc leaves the mask, not the clip; Del takes away what is worked on
    s.key(Modifiers::NONE, Key::Escape);
    assert!(s.app().ui.viewer.masks.sel.is_none() && s.app().sel.clips.len() == 1);
    click(&mut s, 672.0, 300.0);
    assert!(s.app().ui.viewer.masks.sel.is_some(), "a click on its line selects it");
    s.key(Modifiers::NONE, Key::Delete);
    assert!(s.app().ed.project().seq().video[0].clips[0].masks.is_empty());
}

#[test]
fn a_path_is_drawn_bent_and_a_text_goes_behind_it() {
    let mut s = Stage::sized(vec2(1600.0, 1700.0), 1.0, film);
    s.run();
    let tracks = s.app().ed.project().seq().video.len();
    s.app().run("mask-text-behind");
    s.run();
    click(&mut s, 700.0, 300.0);
    drag(&mut s, (1200.0, 300.0), (1300.0, 400.0));
    click(&mut s, 1200.0, 800.0);
    click(&mut s, 700.0, 800.0);
    click(&mut s, 700.0, 300.0);
    let p = s.app().ed.project().clone();
    let cut: Vec<_> = p.seq().clips().filter(|(_, c)| !c.masks.is_empty()).map(|(_, c)| c.clone()).collect();
    assert_eq!(cut.len(), 1, "only the copy in front is cut out");
    let points = cut[0].masks[0].outline().unwrap().at(Time::ZERO);
    assert_eq!((points.len(), points[1].smooth(), points[0].smooth()), (4, true, false));
    let text = p.seq().clip(s.app().sel.clips.lead().unwrap()).unwrap().clone();
    assert!(matches!(text.source, Source::Text(_)));
    let track = |id: ClipId| p.seq().find(id).unwrap().0.index;
    assert!(track(text.id) < track(cut[0].id) && p.seq().video.len() > tracks);
    // a point moves
    s.app().sel.set_clips([cut[0].id]);
    let id = (cut[0].id, cut[0].masks[0].id);
    q_edit::masks::select(s.app(), id.0, id.1);
    s.run();
    drag(&mut s, (700.0, 800.0), (600.0, 800.0));
    let moved = mask(&mut s).outline().unwrap().at(Time::ZERO);
    near(moved[3].at.0 - points[3].at.0, -100.0 / 1920.0, 0.003);
}

/// Pictures for looking at: `cargo test -p q-edit --test masks -- --ignored`, with QEDIT_PICTURES and QEDIT_DEMO.
#[test]
#[ignore = "for looking at"]
fn pictures() {
    for (name, scale, command) in [("mask-ellipse", 1.0, "mask-ellipse"), ("mask-path-150", 1.5, "")] {
        let mut s = Stage::with_gpu(vec2(1400.0, 860.0), scale, film);
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.run();
        }
        if command.is_empty() {
            s.app().run("mask-pen");
            s.run();
            click(&mut s, 700.0, 250.0);
            drag(&mut s, (1200.0, 250.0), (1350.0, 400.0));
            click(&mut s, 1200.0, 800.0);
            click(&mut s, 700.0, 800.0);
            click(&mut s, 700.0, 250.0);
            click(&mut s, 1200.0, 250.0);
        } else {
            s.app().run(command);
            s.run();
            let (clip, id) = s.app().ui.viewer.masks.sel.unwrap();
            q_edit::masks::change(s.app(), (clip, id), "Feather", |m| {
                m.props.set(Prop::MaskFeather, Time::ZERO, 80.0)
            });
            s.app().run("mask-follow");
            for _ in 0..1500 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                s.run();
                if s.app().ui.viewer.masks.job.is_none() {
                    break;
                }
            }
            println!("keyframes: {:?}", s.app().toasts.texts());
            assert!(mask(&mut s).key_times().count() > 1);
        }
        for _ in 0..60 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.run();
        }
        s.picture(name);
    }
}
