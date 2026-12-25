//! The colour workspace with real pointer events.
use egui::{Modifiers, vec2};
use q_edit::App;
use q_edit::testing::{Stage, sample};
use qedit_core::{ClipId, Prop, Time};

fn setup(app: &mut App) {
    let mut p = sample();
    if let Ok(demo) = std::env::var("QEDIT_DEMO") {
        for m in &mut p.media {
            m.path = std::path::Path::new(&demo).join(m.path.file_name().expect("a file"));
        }
    }
    app.set_project(p, None);
    app.dock.show_workspace("Color");
    app.seek(Time::from_secs(2.0));
}

fn first(app: &mut App) -> ClipId {
    app.ed.project().seq().video[0].clips[0].id
}

fn value(s: &mut Stage, n: usize, p: Prop) -> f64 {
    let c = &s.app().ed.project().seq().video[0].clips[n];
    c.props.at(p, c.offset)
}

/// Frames for a while, so that frames of the files arrive.
fn settle(s: &mut Stage) {
    for _ in 0..40 {
        s.run();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn wheel_look_copy_and_reset() {
    let mut s = Stage::sized(vec2(1600.0, 960.0), 1.0, setup);
    s.run();
    let id = first(s.app());
    s.app().sel.clips.only(id);
    s.run();
    let at = s.find("Gain wheel");
    s.drag(at, (at.0 + 30.0, at.1));
    s.run();
    assert!(value(&mut s, 0, Prop::GainR) != 0.0, "dragging the wheel tints");
    s.app().run("color-to-next");
    s.run();
    assert_eq!(value(&mut s, 1, Prop::GainR), value(&mut s, 0, Prop::GainR));
    s.click("Looks");
    s.run();
    s.click("Noir");
    s.run();
    assert_eq!(value(&mut s, 1, Prop::Saturation), -100.0);
    s.app().run("color-reset");
    assert_eq!(value(&mut s, 1, Prop::Saturation), 0.0);
    s.key(Modifiers::SHIFT, egui::Key::D);
    s.run();
    assert!(s.app().ui.color.before);
}

#[test]
#[ignore = "writes pictures to look at"]
fn pictures() {
    for (name, size, scale) in
        [("color", vec2(1600.0, 960.0), 1.0), ("color-small", vec2(1280.0, 760.0), 1.5)]
    {
        let mut s = Stage::with_gpu(size, scale, setup);
        settle(&mut s);
        let id = first(s.app());
        s.app().sel.clips.only(id);
        settle(&mut s);
        s.picture(name);
        assert!(!s.app().ctx.has_requested_repaint(), "the workspace comes to rest");
        s.click("Looks");
        settle(&mut s);
        s.picture(&format!("{name}-looks"));
        if scale == 1.0 {
            s.click("Compare");
            s.app().run("color-auto");
            settle(&mut s);
            s.app().ui.scopes.count = 4;
            settle(&mut s);
            s.picture(&format!("{name}-compare"));
            s.app().dock.show_workspace("Edit");
            s.app().dock.show_panel(q_edit::panels::Panel::Effects);
            settle(&mut s);
            s.picture("color-tiles");
        }
    }
}
