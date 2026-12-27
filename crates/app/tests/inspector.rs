//! The inspector and the effects library with real pointer events, and pictures of both.
use egui::{Modifiers, vec2};
use q_edit::panels::inspector::Tab;
use q_edit::testing::{self, Stage};
use q_edit::{App, Panel};
use qedit_core::{Between, ClipId, Effect, EffectKind, Prop, Source, Time, TrackKind, Transition, edit};

fn video_clips(app: &App, n: usize) -> Vec<ClipId> {
    app.ed.project().seq().video[0].clips.iter().take(n).map(|c| c.id).collect()
}

fn open(select: fn(&App) -> Vec<ClipId>) -> Stage {
    Stage::new(move |app| {
        app.set_project(testing::sample(), None);
        app.dock.show_panel(Panel::Inspector);
        let ids = select(app);
        app.sel.set_clips(ids);
        app.seek(Time::from_secs(2.0));
    })
}

fn prop(s: &mut Stage, clip: usize, p: Prop) -> (f64, bool) {
    let c = &s.app().ed.project().seq().video[0].clips[clip];
    (c.props.at(p, c.source_time(Time::from_secs(2.0))), c.props.animated(p))
}

#[test]
fn captions_open_with_their_text() {
    let mut s = open(|app| video_clips(app, 1));
    assert!(s.has("Anchor X") && !s.has("Text"), "a video has no text page");
    let id = s.app().ed.project().seq().video[2].clips[0].id;
    s.app().sel.set_clips([id]);
    s.run();
    assert!(!s.has("Anchor X"), "the text comes first");
    s.click("Video");
    assert!(s.has("Anchor X"));
    let next = s.app().ed.project().seq().video[2].clips[1].id;
    s.app().sel.set_clips([next]);
    s.run();
    assert!(s.has("Anchor X"), "who wants the place of captions keeps that page");
}

#[test]
fn reset_and_keyframe_go_to_all_selected_clips() {
    let mut s = open(|app| video_clips(app, 2));
    s.app().ed.edit("Zoom", |p| p.seq_mut().video[0].clips[1].props.set(Prop::Zoom, Time::ZERO, 150.0));
    s.run();
    s.click("Reset zoom");
    assert_eq!((prop(&mut s, 0, Prop::Zoom).0, prop(&mut s, 1, Prop::Zoom).0), (100.0, 100.0));
    s.click("Add zoom keyframe");
    assert!(prop(&mut s, 0, Prop::Zoom).1 && prop(&mut s, 1, Prop::Zoom).1);
    for n in ["Keyframe at 00:00:06:00", "Previous keyframe", "Next keyframe", "Remove zoom keyframe"] {
        assert!(s.has(n), "{n}");
    }
    s.click("Remove zoom keyframe");
    assert!(!prop(&mut s, 0, Prop::Zoom).1);
    s.key(Modifiers::CTRL, egui::Key::Z);
    assert!(prop(&mut s, 0, Prop::Zoom).1);
}

#[test]
fn text_and_effects() {
    let mut s = open(|app| {
        let text = app.ed.project().seq().video[2].clips.iter();
        text.filter(|c| matches!(c.source, Source::Text(_))).take(1).map(|c| c.id).collect()
    });
    s.click("Text");
    s.click("Boxed");
    let id = s.app().sel.clips.lead().unwrap();
    assert_eq!(s.app().ed.project().seq().clip(id).unwrap().text().unwrap().box_opacity, 75.0);
    s.app().dock.show_panel(Panel::Effects);
    s.run();
    s.click("Looks");
    let at = s.find("Black and white punch");
    s.hover(at.0, at.1);
    let (pos, button) = (egui::pos2(at.0, at.1), egui::PointerButton::Secondary);
    for pressed in [true, false] {
        s.harness().event(egui::Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
        s.harness().step();
    }
    s.run();
    s.click("Add to the selected clips");
    let c = s.app().ed.project().seq().clip(id).unwrap().clone();
    assert_eq!(c.props.at(Prop::Saturation, Time::ZERO), -100.0);
    assert_eq!(s.app().ed.project().seq().find(id).unwrap().0.kind, TrackKind::Video);
}

#[test]
fn speed_curves_keep_picture_and_sound_together() {
    let mut s = Stage::sized(vec2(1400.0, 1800.0), 1.0, |app| {
        app.set_project(testing::sample(), None);
        app.dock.show_panel(Panel::Inspector);
        let first = video_clips(app, 1);
        let both = qedit_core::edit::linked(app.ed.project().seq(), &first);
        app.sel.set_clips(both);
        app.seek(Time::from_secs(2.0));
    });
    let both = |s: &mut Stage| {
        let q = s.app().ed.project().seq().clone();
        (q.video[0].clips[0].clone(), q.audio[0].clips[0].clone())
    };
    let was = both(&mut s).0;
    s.click("Transform"); // folded, so that the graph is in view
    s.click("Speed curve");
    s.click("Bullet time");
    let known = q_edit::panels::inspector::ramp::ready_made(&both(&mut s).0);
    assert_eq!(known, Some(4), "the ready-made curve is recognised");
    if std::env::var_os("QEDIT_PICTURES").is_some() {
        s.picture("speed-curve");
    }
    let (v, a) = both(&mut s);
    assert_eq!((v.ramp.len(), &v.ramp, v.dur), (6, &a.ramp, a.dur));
    assert!(v.dur < was.dur && v.link == a.link);
    // faster in the graph, and to the side
    let at = s.find("Speed point 3");
    s.drag(at, (at.0 + 1.0, at.1 - 20.0));
    let (up, sound) = both(&mut s);
    assert!(up.ramp[2].speed > v.ramp[2].speed && up.ramp[2].at == v.ramp[2].at && up.ramp == sound.ramp);
    let at = s.find("Speed point 3");
    s.drag(at, (at.0 + 10.0, at.1));
    let side = both(&mut s).0;
    assert!(side.ramp[2].at > up.ramp[2].at && side.ramp[2].speed == up.ramp[2].speed);
    s.click("Jump");
    assert_eq!(both(&mut s).0.ramp[2].to, qedit_core::Glide::Hold);
    s.click("Remove speed point");
    assert_eq!(both(&mut s).1.ramp.len(), 5);
    s.click("Reset speed");
    let (v, a) = both(&mut s);
    assert!(v.ramp.is_empty() && a.ramp.is_empty() && v.dur == a.dur);
    // each change rounds to a whole frame of the timeline, which is several of the file where it is fast
    assert!((v.dur - was.dur).abs().secs() < 0.2, "{:?} instead of {:?}", v.dur, was.dur);
}

#[test]
fn keyframes_drag_and_open_in_the_curve_editor() {
    let mut s = open(|app| video_clips(app, 1));
    s.app().ed.edit("Keys", |p| {
        let zoom = p.seq_mut().video[0].clips[0].props.param_mut(Prop::Zoom);
        zoom.set_key(Time::from_secs(1.0), 100.0);
        zoom.set_key(Time::from_secs(4.0), 140.0);
    });
    s.run();
    let (from, to) = (s.find("Keyframe at 00:00:01:00"), s.find("Keyframe at 00:00:04:00"));
    s.drag(from, ((from.0 + to.0) / 2.0, from.1));
    let key = |s: &mut Stage| s.app().ed.project().seq().video[0].clips[0].props.param(Prop::Zoom).keys[0].t;
    assert!((key(&mut s).secs() - 2.5).abs() < 0.1, "{}", key(&mut s).secs());
    s.key(Modifiers::CTRL, egui::Key::Z);
    assert_eq!(key(&mut s), Time::from_secs(1.0));
    let at = s.find("Keyframe at 00:00:01:00");
    s.hover(at.0, at.1);
    let (pos, button) = (egui::pos2(at.0, at.1), egui::PointerButton::Secondary);
    for pressed in [true, false] {
        s.harness().event(egui::Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
        s.harness().step();
    }
    s.run();
    s.click("Curve editor…");
    assert!(s.has("Done"));
    if std::env::var_os("QEDIT_PICTURES").is_some() {
        s.picture("curve-editor");
    }
}

#[test]
fn transitions_get_another_speed() {
    let mut s = Stage::sized(vec2(1400.0, 1100.0), 1.0, |app| {
        app.set_project(testing::sample(), None);
        app.dock.show_panel(Panel::Inspector);
        let p = app.ed.project();
        let c = p.seq().video[0].clips.iter().find(|c| c.trans_in.is_some()).unwrap();
        let edge = q_edit::selection::Edge { clip: c.id, start: true };
        app.sel.transition = Some(edge);
    });
    let all = |s: &mut Stage| -> Vec<(f64, Transition)> {
        let clips = s.app().ed.project().seq().clone();
        let clips = clips.video[0].clips.iter().filter_map(|c| c.trans_in);
        clips.map(|t| ((t.dur.secs() * 100.0).round() / 100.0, t)).collect()
    };
    let before = all(&mut s);
    assert!(before.len() > 1);
    s.click("Speed");
    s.key(Modifiers::NONE, egui::Key::Home);
    if std::env::var_os("QEDIT_PICTURES").is_some() {
        s.picture("transition-speed");
    }
    s.key(Modifiers::NONE, egui::Key::Escape);
    s.app().sel.transition.unwrap();
    s.app().ed.edit("x", |p| {
        qedit_core::edit::change_transitions(p, None, |t| t.dur = Time::from_secs(0.5));
    });
    s.run();
    s.click("Same transition");
    let now = all(&mut s);
    assert!(now.iter().all(|t| t.1.kind == now[0].1.kind && t.0 == 0.5), "{now:?}");

    // the dialog for all of them
    s.app().sel.clear();
    s.app().run("transition-speed");
    s.run();
    assert!(s.has("All transitions"));
    if std::env::var_os("QEDIT_PICTURES").is_some() {
        s.picture("transition-dialog");
    }
    s.key(Modifiers::NONE, egui::Key::Enter);
    s.run();
}

fn dressed(app: &App) -> Vec<ClipId> {
    video_clips(app, 1)
}

/// Pictures to look at: `cargo test -p q-edit --test inspector -- --ignored`
#[test]
#[ignore]
fn pictures() {
    for (scale, tag) in [(1.0, "1x"), (1.5, "15x")] {
        let mut s = Stage::sized(vec2(1400.0, 1800.0), scale, |app| {
            app.set_project(testing::sample(), None);
            app.ed.edit("Dress", |p| {
                let c = &mut p.seq_mut().video[0].clips[0];
                c.effects = vec![Effect::new(EffectKind::Glow), Effect::new(EffectKind::DropShadow)];
                c.props.param_mut(Prop::Zoom).set_key(Time::from_secs(1.0), 100.0);
                c.props.param_mut(Prop::Zoom).set_key(Time::from_secs(4.0), 140.0);
                c.props.set(Prop::EqLow, Time::ZERO, 6.0);
                c.props.set(Prop::Opacity, Time::ZERO, 80.0);
            });
            app.dock.show_panel(Panel::Effects);
            app.dock.show_panel(Panel::Inspector);
            let ids = dressed(app);
            app.sel.set_clips(ids);
            app.seek(Time::from_secs(2.0));
        });
        s.picture(&format!("inspector-video-{tag}"));
        s.app().ui.inspector.tab = Tab::Effects;
        s.run();
        s.picture(&format!("inspector-effects-{tag}"));
        let title = s.app().ed.project().seq().video[2].clips.last().unwrap().id;
        s.app().sel.set_clips([title]);
        s.run();
        s.click("Text");
        // the font list is read in the background
        for _ in 0..100 {
            if s.has("Font") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            s.run();
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
        s.run();
        s.picture(&format!("inspector-text-{tag}"));
        let sound = s.app().ed.project().seq().audio[0].clips[0].id;
        s.app().sel.set_clips([sound]);
        s.run();
        s.picture(&format!("inspector-audio-{tag}"));
    }
}

#[test]
fn slow_motion_is_made_smooth() {
    let mut s = Stage::sized(vec2(1400.0, 2400.0), 1.0, |app| {
        app.set_project(testing::sample(), None);
        app.dock.show_panel(Panel::Inspector);
        let ids = video_clips(app, 2);
        app.sel.set_clips(ids);
        app.seek(Time::from_secs(2.0));
    });
    let ways = |s: &mut Stage| -> Vec<Between> {
        s.app().ed.project().seq().video[0].clips.iter().take(2).map(|c| c.between).collect()
    };
    // what the preferences say, for clips that become slow
    let ids = s.app().sel.clips.iter().collect::<Vec<_>>();
    s.app().ed.edit("Speed", |p| {
        edit::smooth_when_slowed(p, &ids, Between::Blend, |p| edit::set_speed(p, &ids, 0.5, true, true));
    });
    s.run();
    assert_eq!(ways(&mut s), [Between::Blend; 2]);
    s.click("Optical flow");
    if std::env::var_os("QEDIT_PICTURES").is_some() {
        s.picture("smooth");
    }
    assert_eq!(ways(&mut s), [Between::Motion; 2]);
    s.key(Modifiers::CTRL, egui::Key::Z);
    assert_eq!(ways(&mut s), [Between::Blend; 2]);
    s.click("Add motion blur keyframe");
    assert!(prop(&mut s, 0, Prop::MotionBlur).1);
}
