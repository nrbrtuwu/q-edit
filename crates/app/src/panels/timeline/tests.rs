//! Tests with the real mouse and keyboard, on the sample project.
use super::*;
use crate::drag::{Drag, Part};
use crate::panels::Panel;
use crate::testing::{self, Stage};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2, pos2};
use qedit_core::*;
use qedit_media::{Peak, Picture};
use std::sync::Mutex;
use std::time::Instant;

/// Stands in for real pictures and sound: a landscape in the colours of the file, whose sun rises with the time, and a
/// voice-like waveform.
#[derive(Default)]
struct Painted(Mutex<HashMap<(u64, i64, u32), Arc<Picture>>>);

impl art::Supply for Painted {
    fn thumb(&self, m: &Media, t: Time, _step: Time, height: u32) -> Option<Arc<Picture>> {
        let mut all = self.0.lock().unwrap();
        let n = all.len();
        let make = || {
            let (w, h) = (m.info.width.max(1) as f32, m.info.height.max(1) as f32);
            let (hp, wp) = (height as usize, (height as f32 * w / h) as usize);
            let hue = m.id.0 as f32 * 0.137 % 1.0;
            let mut rgba = Vec::with_capacity(wp * hp * 4);
            let sun = (0.2 + t.secs() as f32 * 0.05, 0.62 - t.secs() as f32 * 0.03);
            for y in 0..hp {
                for x in 0..wp {
                    let (u, v) = (x as f32 / wp as f32, y as f32 / hp as f32);
                    let hill = 0.62 + 0.09 * (u * 7.0 + hue * 9.0).sin() + 0.05 * (u * 17.0).sin();
                    let d = ((u - sun.0) * w / h).hypot(v - sun.1);
                    let light = if d < 0.09 { 0.45 } else { 0.18 / (1.0 + d * 6.0) };
                    let (sat, val) = if v > hill { (0.5, 0.2 + 0.2 * (1.0 - v)) } else { (0.45, 0.45 + 0.35 * v) };
                    let c = egui::ecolor::Hsva::new((hue + v * 0.12) % 1.0, sat, (val + light).min(1.0), 1.0);
                    let c = egui::Color32::from(c);
                    rgba.extend([c.r(), c.g(), c.b(), 255]);
                }
            }
            let (id, width, height) = (n as u64 + 1, wp as u32, hp as u32);
            Arc::new(Picture { id, time: t, rough: false, width, height, rgba })
        };
        Some(all.entry((m.id.0, t.0, height)).or_insert_with(make).clone())
    }
    fn sound(&self, m: &Media, _stream: u32) -> Option<Arc<dyn art::Sound>> {
        Some(Arc::new(Voice(m.id.0 as f64)))
    }
}

struct Voice(f64);

impl art::Sound for Voice {
    fn columns(&self, from: f64, step: f64, out: &mut [Peak]) {
        out.iter_mut().enumerate().for_each(|(i, o)| *o = self.at(from + (i as f64 + 0.5) * step));
    }
}

impl Voice {
    fn at(&self, t: f64) -> Peak {
        let word = ((t * 2.3 + self.0).sin() * (t * 0.71 + self.0 * 2.0).cos()).abs().powf(0.6);
        let fine = 0.72 + 0.28 * (t * 61.0).sin() * (t * 17.0).cos();
        let peak = (word * fine * 0.85) as f32;
        Peak { min: -peak * 0.9, max: peak, rms: peak * 0.4 }
    }
}

fn stage(size: Vec2, scale: f32, more: impl FnOnce(&mut App) + 'static) -> Stage {
    Stage::sized(size, scale, |app| {
        app.set_project(testing::sample(), None);
        app.ui.timeline.supply = Some(Box::<Painted>::default());
        app.focus = Panel::Timeline;
        app.run("maximize-panel");
        more(app);
    })
}

fn plain() -> Stage {
    let mut s = stage(vec2(1400.0, 620.0), 1.0, |_| {});
    s.run();
    s
}

const V1: TrackRef = TrackRef { kind: TrackKind::Video, index: 0 };
const V2: TrackRef = TrackRef { kind: TrackKind::Video, index: 1 };
const A1: TrackRef = TrackRef { kind: TrackKind::Audio, index: 0 };

fn clip(s: &mut Stage, r: TrackRef, i: usize) -> Clip {
    s.app().ed.project().seq().track(r).unwrap().clips[i].clone()
}
fn rect(s: &mut Stage, id: ClipId) -> Rect {
    let app = s.app();
    mouse::rect_of(app.ui.timeline.map.as_ref().unwrap(), app.ed.project(), id).unwrap()
}
/// A place on the lane of a track, at a time.
fn spot(s: &mut Stage, r: TrackRef, secs: f64) -> Pos2 {
    let m = s.app().ui.timeline.map.clone().unwrap();
    let row = *m.row(r).unwrap();
    pos2(m.x(Time::from_secs(secs)), row.top + 9.0)
}
/// An event with these keys held, also after it.
fn send(s: &mut Stage, m: Modifiers, e: Event) {
    s.harness().event(Event::ModifiersChanged(m));
    s.harness().event(e);
    // single steps: whoever holds a button for long is dragging
    s.harness().step();
}
fn button(s: &mut Stage, m: Modifiers, at: Pos2, pressed: bool) {
    send(s, m, Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: m });
}
fn click(s: &mut Stage, m: Modifiers, at: Pos2) {
    send(s, m, Event::PointerMoved(at));
    button(s, m, at, true);
    button(s, m, at, false);
    s.run();
}
/// Presses, moves, and holds: let go with button(.., false).
fn pull(s: &mut Stage, m: Modifiers, from: Pos2, to: Pos2) {
    send(s, m, Event::PointerMoved(from));
    button(s, m, from, true);
    for k in 1..=4 {
        send(s, m, Event::PointerMoved(from.lerp(to, k as f32 / 4.0)));
    }
}
fn drag(s: &mut Stage, m: Modifiers, from: Pos2, to: Pos2) {
    pull(s, m, from, to);
    button(s, m, to, false);
    s.run();
}
/// Everything undone, and all of it in view again.
fn afresh(s: &mut Stage) {
    s.app().ed.go_to(0);
    s.app().run("zoom-fit");
    s.run();
}
fn picked(s: &mut Stage) -> usize {
    s.app().sel.clips.len()
}
fn steps(s: &mut Stage) -> usize {
    s.app().ed.steps().1
}
const NONE: Modifiers = Modifiers::NONE;
/// The Ctrl key as Windows reports it.
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

#[test]
fn clicks_select() {
    let mut s = plain();
    let (a, b) = (clip(&mut s, V1, 0), clip(&mut s, V1, 2));
    let (pa, pb) = (rect(&mut s, a.id).center(), rect(&mut s, b.id).center());
    click(&mut s, NONE, pa);
    assert_eq!(picked(&mut s), 2, "a picture and its sound");
    click(&mut s, Modifiers::ALT, pa);
    assert_eq!(picked(&mut s), 1, "Alt: without the sound");
    click(&mut s, CTRL, pb);
    assert_eq!(picked(&mut s), 3);
    click(&mut s, CTRL, pb);
    assert_eq!(picked(&mut s), 1);
    click(&mut s, NONE, pa);
    click(&mut s, Modifiers::SHIFT, pb);
    assert_eq!(picked(&mut s), 6, "all between them");
    // an empty place: nothing is selected, and the playhead goes there
    let empty = spot(&mut s, V2, 18.0);
    click(&mut s, NONE, empty);
    assert_eq!(picked(&mut s), 0);
    assert!((s.app().playhead.secs() - 18.0).abs() < 0.1);
    assert!(s.app().sel.gap.is_some(), "it is a gap");
    s.key(NONE, Key::Delete);
    assert_eq!(steps(&mut s), 0, "other tracks are in the way");
}

#[test]
fn clips_move_and_come_back() {
    let mut s = plain();
    let c = clip(&mut s, V2, 0);
    let from = rect(&mut s, c.id).center_top() + vec2(0.0, 8.0);
    let zoom = s.app().ui.timeline.map.as_ref().unwrap().view.zoom as f32;
    // off every snapping point
    pull(&mut s, NONE, from, from + vec2(zoom * 4.0, 0.0));
    assert!(s.app().ed.editing(), "it moves live");
    button(&mut s, NONE, from + vec2(zoom * 4.0, 0.0), false);
    let now = clip(&mut s, V2, 0);
    assert!((now.start - c.start - Time::from_secs(4.0)).abs() < Time::from_secs(0.1), "{:?}", now.start);
    let fps = s.app().fps();
    assert_eq!(fps.round(now.start), now.start, "on a frame");
    assert_eq!(steps(&mut s), 1);
    s.app().run("undo");
    assert_eq!(clip(&mut s, V2, 0).start, c.start);
    // Esc
    pull(&mut s, NONE, from, from + vec2(200.0, 0.0));
    s.key(NONE, Key::Escape);
    assert_eq!(clip(&mut s, V2, 0).start, c.start);
    assert_eq!(picked(&mut s), 1, "Esc ends the drag, not the selection");
    button(&mut s, NONE, from + vec2(200.0, 0.0), false);
    assert_eq!((clip(&mut s, V2, 0).start, steps(&mut s)), (c.start, 0));
    // Alt copies
    drag(&mut s, Modifiers::ALT, from, from + vec2(zoom * 5.0, 0.0));
    assert_eq!(clip(&mut s, V2, 0).start, c.start);
    assert_eq!(s.app().ed.project().seq().video[1].clips.len(), 3);
}

#[test]
fn clips_snap_and_change_tracks() {
    let mut s = plain();
    let c = clip(&mut s, V2, 0);
    let from = rect(&mut s, c.id).center_top() + vec2(0.0, 8.0);
    let to = spot(&mut s, V2, 11.0).x - rect(&mut s, c.id).left();
    // three points beside the cut at 11 s
    drag(&mut s, NONE, from, from + vec2(to + 3.0, 0.0));
    assert_eq!(clip(&mut s, V2, 0).start, Time::from_secs(11.0));
    // up over the highest track: a new one
    let from = rect(&mut s, c.id).center_top() + vec2(0.0, 8.0);
    let top = s.app().ui.timeline.map.as_ref().unwrap().video.top();
    drag(&mut s, NONE, from, pos2(from.x, top + 3.0));
    let p = s.app().ed.project().clone();
    assert_eq!(p.seq().video.len(), 4);
    assert_eq!(p.seq().find(c.id).unwrap().0, TrackRef::video(3));
    // a picture is lifted, its sound stays on its track
    afresh(&mut s);
    let c = clip(&mut s, V1, 1);
    let track = |s: &mut Stage, link: bool| {
        let p = s.app().ed.project().clone();
        let found = p.seq().clips().find(|(_, x)| if link { x.link == c.link && x.id != c.id } else { x.id == c.id });
        found.unwrap().0
    };
    let sound = track(&mut s, true);
    let from = rect(&mut s, c.id).center_top() + vec2(0.0, 8.0);
    let to = pos2(from.x, spot(&mut s, V2, 1.0).y);
    drag(&mut s, NONE, from, to);
    assert_eq!((track(&mut s, false), track(&mut s, true)), (V2, sound));
}

#[test]
fn edges_trim_ripple_and_roll() {
    let mut s = plain();
    let c = clip(&mut s, V1, 5);
    let r = rect(&mut s, c.id);
    let zoom = s.app().ui.timeline.map.as_ref().unwrap().view.zoom as f32;
    let edge = pos2(r.right() - 2.0, r.top() + 8.0);
    drag(&mut s, NONE, edge, edge - vec2(zoom * 1.3, 0.0));
    let now = clip(&mut s, V1, 5);
    assert!((now.dur.secs() - 2.7).abs() < 0.1, "{}", now.dur.secs());
    assert_eq!(clip(&mut s, A1, 5).dur, now.dur, "its sound too");
    // the file has 8 seconds
    drag(&mut s, NONE, edge - vec2(zoom * 1.3, 0.0), edge + vec2(zoom * 9.0, 0.0));
    assert_eq!(clip(&mut s, V1, 5).dur, Time::from_secs(8.0));
    afresh(&mut s);
    // Ctrl: what follows moves up
    let c = clip(&mut s, V1, 0);
    let r = rect(&mut s, c.id);
    let (edge, end) = (pos2(r.right() - 5.0, r.top() + 8.0), s.app().ed.project().seq().video[0].end());
    drag(&mut s, CTRL, edge, edge - vec2(zoom * 2.0, 0.0));
    let after = s.app().ed.project().seq().video[0].end();
    assert!((end - after - Time::from_secs(2.0)).abs() < Time::from_secs(0.1), "{:?}", end - after);
    afresh(&mut s);
    // on the cut itself both sides give way
    let cut = pos2(r.right(), r.top() + 8.0);
    drag(&mut s, NONE, cut, cut + vec2(zoom * 1.5, 0.0));
    let (a, b) = (clip(&mut s, V1, 0), clip(&mut s, V1, 1));
    assert_eq!(a.end(), b.start);
    assert!((a.end().secs() - 7.5).abs() < 0.1, "{}", a.end().secs());
    assert_eq!(b.end(), Time::from_secs(11.0));
}

#[test]
fn a_frame_selects_what_it_touches() {
    let mut s = plain();
    let (a, b) = (spot(&mut s, V2, 0.5), spot(&mut s, V1, 7.0));
    pull(&mut s, NONE, a, b);
    // V1 has two clips there, with their sound
    assert_eq!(picked(&mut s), 4);
    button(&mut s, NONE, b, false);
    assert_eq!((picked(&mut s), steps(&mut s)), (4, 0));
}

#[test]
fn media_lands_where_it_is_dropped() {
    let mut s = plain();
    let id = s.app().ed.project().media[6].id;
    let at = spot(&mut s, V2, 15.0);
    let ctx = s.app().ctx.clone();
    button(&mut s, NONE, pos2(700.0, 5.0), true);
    egui::DragAndDrop::set_payload(&ctx, Drag::Media { ids: vec![id], part: Part::Both });
    for x in [40.0, 10.0, 0.0] {
        send(&mut s, NONE, Event::PointerMoved(at + vec2(x, 0.0)));
    }
    assert!(s.app().ui.timeline.preview.as_ref().is_some_and(|x| x.new.len() == 1), "it is shown before");
    assert_eq!(steps(&mut s), 0);
    button(&mut s, NONE, at, false);
    let c = clip(&mut s, V2, 1);
    assert!((c.start.secs() - 15.0).abs() < 0.3, "{}", c.start.secs());
    assert_eq!((picked(&mut s), steps(&mut s)), (1, 1));
    assert!(s.app().ui.timeline.preview.is_none());
}

#[test]
fn files_from_the_explorer_are_one_step() {
    let mut s = plain();
    let file = std::path::PathBuf::from("Z:/nowhere/new clip.mp4");
    let info = s.app().ed.project().media[0].info.clone();
    s.app().ui.timeline.files.found.insert(file.clone(), drops::Found::Media(MediaKind::Video, Box::new(info)));
    let (at, media) = (spot(&mut s, V2, 15.0), s.app().ed.project().media.len());
    let ctx = s.app().ctx.clone();
    button(&mut s, NONE, pos2(700.0, 5.0), true);
    egui::DragAndDrop::set_payload(&ctx, Drag::Files(vec![file]));
    send(&mut s, NONE, Event::PointerMoved(at));
    send(&mut s, NONE, Event::PointerMoved(at + vec2(1.0, 0.0)));
    assert_eq!(s.app().ui.timeline.preview.as_ref().map(|x| x.new.len()), Some(2), "picture and sound");
    button(&mut s, NONE, at, false);
    let p = s.app().ed.project().clone();
    assert_eq!((p.media.len(), steps(&mut s), picked(&mut s)), (media + 1, 1, 2));
    assert_eq!(p.media.last().unwrap().name, "new clip.mp4");
}

#[test]
fn the_wheel_zooms_at_the_mouse_and_the_blade_cuts() {
    let mut s = plain();
    let at = spot(&mut s, V1, 13.0);
    send(&mut s, NONE, Event::PointerMoved(at));
    let before = s.app().ui.timeline.map.clone().unwrap();
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 3.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: CTRL,
    };
    send(&mut s, CTRL, wheel);
    for _ in 0..20 {
        s.run();
    }
    let after = s.app().ui.timeline.map.clone().unwrap();
    assert!(after.view.zoom > before.view.zoom * 1.2, "{} {}", before.view.zoom, after.view.zoom);
    assert!((after.time(at.x) - before.time(at.x)).abs() < before.span(2.0), "the same time under the mouse");
    s.key(NONE, Key::B);
    assert_eq!(s.app().ui.timeline.tool, Tool::Blade);
    let n = s.app().ed.project().seq().clips().count();
    let at = spot(&mut s, V1, 13.0);
    click(&mut s, NONE, at);
    assert_eq!(s.app().ed.project().seq().clips().count(), n + 2);
    s.key(NONE, Key::V);
    assert_eq!(s.app().ui.timeline.tool, Tool::Select);
}

#[test]
fn commands_do_what_they_say() {
    let mut app = testing::app(testing::sample());
    app.focus = Panel::Timeline;
    let count = |app: &App| app.ed.project().seq().clips().count();
    let n = count(&app);
    app.playhead = Time::from_secs(2.0);
    app.sel.clear();
    assert!(app.run("split"));
    // V1, A1, the caption, voice and music
    assert_eq!(count(&app), n + 5);
    app.run("undo");
    let q = app.ed.project().seq();
    let ids = [q.video[0].clips[0].id, q.audio[0].clips[0].id];
    app.sel.set_clips(ids);
    assert!(app.run("trim-start"));
    assert_eq!(app.playhead, Time::ZERO);
    assert_eq!(app.ed.project().seq().video[0].clips[0].end(), Time::from_secs(4.0));
    app.run("undo");
    // a run of nudges is one step
    let id = app.ed.project().seq().video[1].clips[0].id;
    app.sel.set_clips([id]);
    let start = app.ed.project().seq().clip(id).unwrap().start;
    let steps = app.ed.steps().1;
    for _ in 0..3 {
        assert!(app.run("nudge-right"));
    }
    let now = app.ed.project().seq().clip(id).unwrap().start;
    assert_eq!((now - start, app.ed.steps().1), (app.fps().time(3), steps + 1));
    // copy, paste at the playhead, paste again over it
    app.playhead = Time::from_secs(14.0);
    assert!(app.run("copy") && app.run("paste"));
    assert_eq!(count(&app), n + 1);
    assert_eq!(app.playhead, Time::from_secs(16.5));
    assert!(!app.run("speed"), "pictures have no speed");
    // marks
    app.playhead = Time::from_secs(5.0);
    app.run("mark-in");
    app.playhead = Time::from_secs(9.0);
    app.run("mark-out");
    let end = app.ed.project().seq().end();
    app.run("extract");
    assert_eq!(end - app.ed.project().seq().end(), Time::from_secs(4.0));
    // markers: the second M on the same place edits it
    app.playhead = Time::from_secs(3.0);
    let marks = app.ed.project().seq().markers.len();
    app.run("marker-add");
    assert!(!app.dialogs.any());
    app.run("marker-add");
    assert!(app.dialogs.any());
    assert_eq!(app.ed.project().seq().markers.len(), marks + 1);
}

#[test]
fn the_speed_curve_is_drawn_with_the_mouse() {
    let mut s = plain();
    let c = clip(&mut s, V1, 1);
    let at = rect(&mut s, c.id).center();
    click(&mut s, NONE, at);
    assert!(s.app().run("ramp-slow-middle"));
    s.run();
    let (slow, sound) = (clip(&mut s, V1, 1), clip(&mut s, A1, 1));
    assert_eq!((slow.ramp.len(), &slow.ramp, slow.dur), (6, &sound.ramp, sound.dur), "the sound goes along");
    assert!(slow.dur > c.dur);
    let next = clip(&mut s, V1, 2);
    assert_eq!(next.start, slow.end(), "what follows makes room");

    // a point upwards: faster, so the clip gets shorter
    let place = |s: &mut Stage, i: usize| {
        let c = clip(s, V1, 1);
        let m = s.app().ui.timeline.map.clone().unwrap();
        let body = clip::parts(rect(s, c.id), true).body;
        let found = clip::speed_points(&m, &c, body).find(|k| k.0 == i).unwrap().1;
        (found, body)
    };
    let (from, _) = place(&mut s, 2);
    drag(&mut s, NONE, from, from - vec2(0.0, 12.0));
    let (now, sound) = (clip(&mut s, V1, 1), clip(&mut s, A1, 1));
    assert!(now.ramp[2].speed > slow.ramp[2].speed && now.ramp[2].at == slow.ramp[2].at, "{:?}", now.ramp);
    assert!(now.dur < slow.dur && now.ramp == sound.ramp && now.dur == sound.dur);
    assert_eq!(clip(&mut s, V1, 2).start, now.end());
    assert_eq!(steps(&mut s), 2);
    // sideways: the same speed at another time
    let (from, _) = place(&mut s, 2);
    drag(&mut s, Modifiers::SHIFT, from, from + vec2(9.0, 1.0));
    let side = clip(&mut s, V1, 1);
    assert!(side.ramp[2].speed == now.ramp[2].speed && side.ramp[2].at > now.ramp[2].at, "{:?}", side.ramp);
    // the line between two points takes both along
    let ((a, _), (b, _)) = (place(&mut s, 2), place(&mut s, 3));
    let middle = pos2((a.x + b.x) / 2.0, 0.0);
    let m = s.app().ui.timeline.map.clone().unwrap();
    let (_, body) = place(&mut s, 2);
    let y = clip::speed_y(body, side.speed_at(m.time(middle.x)));
    let from = pos2(middle.x, y);
    drag(&mut s, NONE, from, from + vec2(0.0, 10.0));
    let both = clip(&mut s, V1, 1);
    let less = |i: usize| both.ramp[i].speed / side.ramp[i].speed;
    assert!(less(2) < 0.9 && (less(2) - less(3)).abs() < 1e-6 && less(1) == 1.0, "{:?}", both.ramp);
    // Ctrl+click adds a point, a double click takes it away, and all of it can be undone
    let from = pos2(place(&mut s, 4).0.x + 14.0, clip::speed_y(body, 1.0));
    click(&mut s, CTRL, from);
    assert_eq!(clip(&mut s, V1, 1).ramp.len(), 7);
    let (at, _) = place(&mut s, 5);
    // frames are a quarter of a second long here: a pause after the last click, then two in a row
    (0..20).for_each(|_| s.harness().step());
    s.app().ctx.options_mut(|o| o.input_options.max_double_click_delay = 1.5);
    [true, false, true, false].iter().for_each(|down| button(&mut s, NONE, at, *down));
    s.run();
    assert_eq!(clip(&mut s, V1, 1).ramp.len(), 6);
    s.app().run("speed-curve-remove");
    s.run();
    assert_eq!(clip(&mut s, V1, 1).dur, c.dur);
    afresh(&mut s);
    assert_eq!(clip(&mut s, V1, 1), c);

    // a point at the playhead, and away again
    let t = c.start + s.app().fps().time(20);
    s.app().seek(t);
    for n in [1, 0] {
        s.app().run("speed-point");
        s.run();
        let c = clip(&mut s, V1, 1);
        assert_eq!((c.ramp.len(), clip(&mut s, A1, 1).ramp.len()), (n, n));
    }
}

#[test]
fn transitions_come_and_go() {
    let mut app = testing::app(testing::sample());
    app.focus = Panel::Timeline;
    let id = app.ed.project().seq().video[0].clips[2].id;
    app.playhead = Time::from_secs(11.2);
    assert!(app.run("transition-add"));
    let has = |app: &App| app.ed.project().seq().clip(id).unwrap().trans_in.is_some();
    assert!(has(&app), "at the nearest cut");
    let cut = crate::selection::Edge { clip: id, start: true };
    app.ed.edit("x", |p| commands::change_transition(p, cut, |t| t.dur = Time::from_secs(99.0)));
    let t = commands::transition_of(app.ed.project(), cut).unwrap();
    assert_eq!(t.dur, Time::from_secs(4.5), "not longer than the clip");
    app.sel.transition = Some(cut);
    assert!(can(&app, crate::panels::Action::Delete));
    app.run("delete");
    assert!(!has(&app));
}

/// Fills in what the sample project doesn't have, to see all of it.
fn everything(app: &mut App) {
    app.ed.live(|p| {
        let s = Time::from_secs;
        let logo = p.media[7].id;
        p.media[7].offline = true;
        let (solid, adjust) = (ClipId(p.new_id()), ClipId(p.new_id()));
        let red = Source::Solid { color: Color::hex("#8a3b2f").unwrap() };
        let seq = p.seq_mut();
        (seq.mark_in, seq.mark_out) = (Some(s(2.0)), Some(s(27.0)));
        let v2 = &mut seq.video[1].clips;
        (v2[0].fade_in, v2[0].fade_out) = (s(0.6), s(0.8));
        v2.insert(1, Clip::new(solid, red, s(12.0), s(2.0)));
        v2.insert(2, Clip::new(adjust, Source::Adjustment, s(15.0), s(4.0)));
        v2.iter_mut().filter(|c| c.media() == Some(logo)).for_each(|c| c.dur = s(5.0));
        let zoom = v2[0].props.param_mut(Prop::Zoom);
        for (t, v) in [(0.2, 100.0), (1.0, 120.0), (2.2, 140.0)] {
            zoom.set_key(s(t), v);
        }
        seq.video[0].clips[3].speed = 1.5;
        for c in [&mut seq.video[0].clips[2], &mut seq.audio[0].clips[2]] {
            c.ramp = edit::RampShape::Bullet.for_clip(c);
        }
        seq.video[0].clips[4].on = false;
        seq.video[0].clips[5].props.set(Prop::Contrast, Time::ZERO, 20.0);
        seq.audio[0].clips[3].speed = 1.5;
        seq.audio[0].clips[2].start += s(0.2);
        seq.audio[0].clips[2].dur -= s(0.2);
        seq.audio[0].clips[2].trans_in = None;
        let voice = seq.audio[1].clips[0].props.param_mut(Prop::Gain);
        for (t, v) in [(3.0, 0.0), (4.0, -12.0), (9.0, -12.0), (10.0, 4.0)] {
            voice.set_key(s(t), v);
        }
        seq.audio[2].clips[0].fade_out = s(3.0);
        seq.audio[2].clips[0].props.set(Prop::Gain, Time::ZERO, -9.0);
        (seq.audio[1].name, seq.audio[1].label) = (Some("Voice".into()), Label::Orange);
        (seq.audio[2].name, seq.audio[2].duck, seq.audio[2].label) = (Some("Music".into()), true, Label::Teal);
        seq.markers[1].dur = s(3.0);
    });
    let ids: Vec<ClipId> = {
        let q = app.ed.project().seq();
        vec![q.audio[0].clips[1].id, q.video[0].clips[1].id]
    };
    app.sel.set_clips(ids);
    app.sel.track = Some(V1);
    app.playhead = Time::from_secs(9.3);
}

/// Pictures to look at: `cargo test -p q-edit timeline_looks -- --ignored`.
#[test]
#[ignore]
fn timeline_looks() {
    // with the real pictures and waveforms, if the footage is there
    let ready = |s: &mut Stage| {
        s.run();
        if testing::demo().join("dawn_mountains.mp4").exists() {
            s.app().ui.timeline.supply = None;
            for _ in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                s.run();
            }
        }
    };
    let mut s = Stage::sized(vec2(1600.0, 950.0), 1.0, |app| {
        app.set_project(testing::sample(), None);
        app.ui.timeline.supply = Some(Box::<Painted>::default());
        everything(app);
    });
    ready(&mut s);
    s.picture("timeline-window");
    let mut s = stage(vec2(1240.0, 430.0), 1.5, everything);
    ready(&mut s);
    // over a clip, with a transition chosen
    let c = clip(&mut s, V2, 0);
    let at = rect(&mut s, c.id).center();
    s.hover(at.x, at.y);
    s.picture("timeline-close");
    // zoomed in, while a clip is dragged to a new track
    let mut s = stage(vec2(1240.0, 560.0), 1.5, everything);
    ready(&mut s);
    s.app().run("zoom-in");
    s.app().run("zoom-in");
    s.app().run("tracks-taller");
    s.app().run("tracks-taller");
    ready(&mut s);
    let c = clip(&mut s, V1, 1);
    let from = rect(&mut s, c.id).center_top() + vec2(0.0, 8.0);
    pull(&mut s, NONE, from, from + vec2(96.0, -70.0));
    s.run();
    s.picture("timeline-drag");
    // right-clicked, and with nothing in it
    let mut s = stage(vec2(1000.0, 760.0), 1.0, everything);
    let c = clip(&mut s, V1, 2);
    let at = rect(&mut s, c.id).center_top() + vec2(0.0, 8.0);
    send(&mut s, NONE, Event::PointerMoved(at));
    for pressed in [true, false] {
        let button = egui::PointerButton::Secondary;
        send(&mut s, NONE, Event::PointerButton { pos: at, button, pressed, modifiers: NONE });
    }
    s.run();
    s.picture("timeline-menu");
    let mut s = Stage::sized(vec2(1000.0, 760.0), 1.0, |app| {
        app.start = None;
        app.focus = Panel::Timeline;
        app.run("maximize-panel");
    });
    s.run();
    s.picture("timeline-empty");
}

/// How long a frame takes with a thousand clips.
#[test]
#[ignore]
fn a_thousand_clips() {
    let mut s = stage(vec2(1600.0, 700.0), 1.0, |app| {
        app.ed.live(|p| {
            for i in 0..170u64 {
                let at = Time::from_secs(30.0 * (i + 1) as f64);
                for r in 0..6 {
                    let r = if r < 3 { TrackRef::video(r) } else { TrackRef::audio(r - 3) };
                    let id = ClipId(p.new_id());
                    let c = Clip { id, start: at, link: None, ..p.seq().track(r).unwrap().clips[0].clone() };
                    p.seq_mut().track_mut(r).unwrap().clips.push(c);
                }
            }
        });
    });
    s.run();
    let t = Instant::now();
    for i in 0..60 {
        s.hover(400.0 + i as f32 * 5.0, 300.0);
    }
    println!("{:.2} ms a frame", t.elapsed().as_secs_f64() * 1000.0 / 60.0);
}

#[test]
fn what_is_dragged_snaps_to_beats() {
    let mut app = crate::testing::app(crate::testing::sample());
    let mut p = qedit_core::Project::clone(app.ed.project());
    let id = p.seq().audio[2].clips[0].media().unwrap();
    let beats = (0..9).map(|i| Beat { t: Time::from_secs(0.35 + i as f64 * 0.7), strength: 0.5 }).collect();
    edit::set_beats(&mut p, id, Some(Beats { bpm: 85.7, beats, ..Default::default() }));
    let at = p.seq().fps.round(Time::from_secs(1.05));
    let there = |app: &App| super::mouse::points(app, &p, &Default::default(), false).contains(&at);
    assert!(there(&app));
    app.settings.timeline.snap_beats = false;
    assert!(!there(&app));
}
