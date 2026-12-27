//! Every slider and number field follows the mouse for as long as the button is held, whatever appears or goes away
//! around it meanwhile. egui itself doesn't notice when one stops: what counts is the number it shows.
use egui::accesskit::Role;
use egui::{Rect, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use q_edit::panels::inspector::Tab;
use q_edit::testing::{self, Stage};
use q_edit::{App, Panel};
use qedit_core::{ClipId, Effect, EffectKind, Project, Prop, TrackKind};

/// Tall enough that nothing has to be scrolled.
fn open(panel: Panel, kind: TrackKind, track: usize) -> Stage {
    let mut s = Stage::sized(vec2(1600.0, 3600.0), 1.0, move |app| {
        app.set_project(testing::sample(), None);
        app.dock.show_panel(panel);
        let id = first(app, kind, track);
        app.sel.set_clips([id]);
    });
    s.run();
    s
}

fn first(app: &App, kind: TrackKind, track: usize) -> ClipId {
    let q = app.ed.project().seq();
    let t = if kind == TrackKind::Video { &q.video[track] } else { &q.audio[track] };
    t.clips[0].id
}

type Control = (String, Rect);

/// Everything with a number that a straight line changes: no ruler (it has no number) and no dials.
fn sliders(s: &mut Stage) -> Vec<Control> {
    let all = s.harness().query_all_by_role(Role::Slider);
    let all = all.map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()));
    let ours = |(n, r): &Control| !["Ruler", "Angle"].contains(&&**n) && r.width() > 8.0 && r.height() > 8.0;
    let mut all: Vec<_> = all.filter(ours).collect();
    all.sort_by_key(|(_, r)| (r.top() as i32, r.left() as i32));
    all
}

/// The number a control shows.
fn value(s: &mut Stage, (name, at): &Control) -> Option<f64> {
    let all = s.harness().query_all_by_role(Role::Slider);
    let mut it = all.filter(|n| {
        n.accesskit_node().label().as_deref() == Some(name)
            && (n.rect().center() - at.center()).length() < 12.0
    });
    it.next().and_then(|n| n.accesskit_node().numeric_value())
}

/// Drags each from its middle to one end, to the other one, and both once more, in small steps. Its number has to be
/// another one at each end.
fn check(what: &str, s: &mut Stage, all: &[Control], upright: bool, least: usize) {
    let before = Project::clone(s.app().ed.project());
    let mut lost = vec![];
    for one in all {
        let r = one.1;
        let long = if upright { r.height() } else { r.width() };
        let half = long.max(120.0) / 2.0 - 8.0;
        let at = |by: f32| {
            let c = r.center();
            if upright { (c.x, c.y - by) } else { (c.x + by, c.y) }
        };
        let mut by = 0.0_f32;
        s.hover(at(by).0, at(by).1);
        s.button(at(by), true);
        let mut values = vec![];
        for to in [half, -half, half, -half] {
            while (to - by).abs() > 0.5 {
                by += (to - by).clamp(-6.0, 6.0);
                s.hover(at(by).0, at(by).1);
            }
            s.hover(at(by).0, at(by).1);
            values.push(value(s, one));
        }
        s.button(at(by), false);
        if values.windows(2).any(|w| w[0] == w[1]) {
            lost.push(format!("{}, {:.0} x {:.0}: {values:?}", one.0, r.width(), r.height()));
        }
        assert!(!s.app().ed.editing(), "{what}: {} left its step open", one.0);
        // afresh for the next one, so that all begin at their defaults
        let p = before.clone();
        s.app().ed.edit("Back", |now| *now = p);
        s.run();
    }
    println!("{what}: {} controls, {} lost", all.len(), lost.len());
    assert!(lost.is_empty(), "{what}, {} of {}: {lost:#?}", lost.len(), all.len());
    assert!(all.len() >= least, "{what}: only {}", all.len());
}

fn check_all(what: &str, s: &mut Stage, least: usize) {
    let all = sliders(s);
    check(what, s, &all, false, least);
}

#[test]
fn of_a_video() {
    check_all("video", &mut open(Panel::Inspector, TrackKind::Video, 0), 20);
}

#[test]
fn of_a_sound() {
    check_all("sound", &mut open(Panel::Inspector, TrackKind::Audio, 0), 10);
}

#[test]
fn of_a_text() {
    check_all("text", &mut open(Panel::Inspector, TrackKind::Video, 2), 10);
}

#[test]
fn of_effects() {
    let mut s = open(Panel::Inspector, TrackKind::Video, 0);
    s.app().ed.edit("Effects", |p| {
        // two of the same kind: each keeps its own sliders
        let kinds = [EffectKind::Blur, EffectKind::Shake, EffectKind::Vhs, EffectKind::Blur];
        p.seq_mut().video[0].clips[0].effects = kinds.map(Effect::new).into();
    });
    s.app().ui.inspector.tab = Tab::Effects;
    s.run();
    check_all("effects", &mut s, 25);
}

/// Width and height of their own go away when both are at 100 % again, but not under the mouse.
#[test]
fn of_a_stretched_clip() {
    let mut s = open(Panel::Inspector, TrackKind::Video, 0);
    s.app().ed.edit("Stretch", |p| {
        p.seq_mut().video[0].clips[0].props.param_mut(Prop::ScaleX).value = 130.0;
    });
    s.run();
    check_all("stretched", &mut s, 25);
}

#[test]
fn of_colour_and_export() {
    check_all("colour", &mut open(Panel::Color, TrackKind::Video, 0), 50);
    check_all("export", &mut open(Panel::Export, TrackKind::Video, 0), 20);
}

#[test]
fn of_the_mixer() {
    let mut s = open(Panel::Mixer, TrackKind::Video, 0);
    // room for every strip, or some have to be scrolled to
    for other in Panel::ALL.iter().filter(|p| **p != Panel::Mixer) {
        s.app().dock.close_panel(*other);
    }
    s.run();
    let all = sliders(&mut s).into_iter();
    let (upright, others): (Vec<_>, Vec<_>) =
        all.partition(|(n, r)| n.starts_with("Pan ") || n.contains("olume") && r.height() > 40.0);
    check("faders", &mut s, &upright, true, 7);
    check("mixer", &mut s, &others, false, 3);
}

#[test]
fn of_the_speed_dialog() {
    let mut s = open(Panel::Media, TrackKind::Video, 0);
    let behind = sliders(&mut s);
    s.app().run("speed");
    s.run();
    let mut all = sliders(&mut s);
    all.retain(|x| !behind.contains(x));
    check("speed", &mut s, &all, false, 1);
}

#[test]
fn dials_turn_all_the_way() {
    let mut s = open(Panel::Inspector, TrackKind::Video, 0);
    let rotation =
        |s: &mut Stage| s.app().ed.project().seq().video[0].clips[0].props.param(Prop::Rotation).value;
    let (x, y) = s.find("Angle");
    let at = |a: f32| (x + 12.0 * a.to_radians().cos(), y + 12.0 * a.to_radians().sin());
    s.hover(at(0.0).0, at(0.0).1);
    s.button(at(0.0), true);
    let mut last = rotation(&mut s);
    for a in (20..=400).step_by(20) {
        let p = at(a as f32);
        s.hover(p.0, p.1);
        s.hover(p.0, p.1);
        let now = rotation(&mut s);
        assert!(now > last + 10.0, "at {a}: {last} -> {now}");
        last = now;
    }
    s.button(at(40.0), false);
    assert!((last - 400.0).abs() < 4.0, "{last}");
}

#[test]
fn colour_wheels_follow() {
    let mut s = open(Panel::Color, TrackKind::Video, 0);
    let red = |s: &mut Stage, p| s.app().ed.project().seq().video[0].clips[0].props.param(p).value;
    for (name, p) in [("Lift wheel", Prop::LiftR), ("Gamma wheel", Prop::GammaR), ("Gain wheel", Prop::GainR)]
    {
        let (x, y) = s.find(name);
        s.hover(x, y);
        s.button((x, y), true);
        let mut seen = vec![red(&mut s, p)];
        for i in 1..=5 {
            s.hover(x, y - 8.0 * i as f32);
            s.hover(x, y - 8.0 * i as f32);
            seen.push(red(&mut s, p));
        }
        s.button((x, y - 40.0), false);
        assert!(seen.windows(2).skip(1).all(|w| w[0] != w[1]), "{name}: {seen:?}");
    }
}

/// The first change makes a reset button appear in the header, and the picker has to stay open and follow.
#[test]
fn an_open_colour_picker_follows() {
    let mut s = open(Panel::Inspector, TrackKind::Video, 0);
    s.app().ed.edit("Outline", |p| {
        p.seq_mut().video[0].clips[0].effects = vec![Effect::new(EffectKind::StickerOutline)];
    });
    s.app().ui.inspector.tab = Tab::Effects;
    s.run();
    let color = |s: &mut Stage| s.app().ed.project().seq().video[0].clips[0].effects[0].color.unwrap();
    s.click("Effect colour");
    let end = s.find("Pick from the picture");
    // the field of colours is above the bar of hues, which is above the row that ends with this button
    let at = |x: f32| (end.0 - 140.0 + x, end.1 - 90.0);
    let mut seen = vec![color(&mut s)];
    s.hover(at(0.0).0, at(0.0).1);
    s.button(at(0.0), true);
    for i in 1..=5 {
        s.hover(at(8.0 * i as f32).0, at(0.0).1 - 4.0 * i as f32);
        s.hover(at(8.0 * i as f32).0, at(0.0).1 - 4.0 * i as f32);
        seen.push(color(&mut s));
    }
    s.button(at(40.0), false);
    assert!(seen.windows(2).all(|w| w[0] != w[1]), "{seen:?}");
}
