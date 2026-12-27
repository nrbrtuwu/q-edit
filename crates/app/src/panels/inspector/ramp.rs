//! The speed curve of a clip (time remapping): a graph whose points can be dragged, ready-made curves, and the numbers of
//! the chosen point. The timeline shows the same curve on the clip.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn, NumberField};
use egui::{CursorIcon, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use qedit_core::edit::{self, RampShape};
use qedit_core::*;

/// The graph goes from a tenth to ten times the normal speed.
const DECADES: f64 = 1.0;
const LABEL: &str = "Change speed curve";

/// How high a speed is drawn, 0 to 1; normal speed is in the middle.
pub fn level(speed: f64) -> f32 {
    ((speed.max(1e-6).log10() / DECADES).clamp(-1.0, 1.0) / 2.0 + 0.5) as f32
}

/// The speed at a height, in handy steps and catching at normal speed.
pub fn speed_at(level: f32) -> f64 {
    let v = 10f64.powf((level.clamp(0.0, 1.0) as f64 - 0.5) * 2.0 * DECADES);
    if (v.log10()).abs() < 0.035 {
        return 1.0;
    }
    let step = if v < 0.5 {
        0.01
    } else if v < 2.0 {
        0.05
    } else {
        0.1
    };
    (v / step).round() * step
}

pub fn percent(speed: f64) -> String {
    let v = speed * 100.0;
    if v < 10.0 && (v - v.round()).abs() > 0.05 { format!("{v:.1}%") } else { format!("{v:.0}%") }
}

/// A clip whose speed can change: something that runs.
fn runs(p: &Project, c: &Clip) -> bool {
    match &c.source {
        Source::Media { .. } => p.media_of(c).is_some_and(|m| m.kind != MediaKind::Image),
        s => matches!(s, Source::Sequence { .. }),
    }
}

/// These clips and the picture or sound that belongs to them and is selected too: they have to stay in step.
pub fn with_linked(app: &App, ids: &[ClipId]) -> Vec<ClipId> {
    let mut all = edit::linked(app.ed.project().seq(), ids);
    all.retain(|i| ids.contains(i) || app.sel.clips.contains(*i));
    all
}

/// The clips among `ids` that get the same points as `c`: itself, and what is linked to it.
fn same_points(p: &Project, ids: &[ClipId], c: &Clip) -> Vec<ClipId> {
    let same = |o: &&Clip| o.id == c.id || (o.link.is_some() && o.link == c.link && o.offset == c.offset);
    ids.iter().filter_map(|i| p.seq().clip(*i)).filter(same).map(|o| o.id).collect()
}

/// The points with number `i` elsewhere, but still between its neighbours, and with another speed.
pub fn moved(ramp: &[SpeedPoint], i: usize, at: Time, speed: f64) -> Vec<SpeedPoint> {
    let mut ramp = ramp.to_vec();
    let lo = i.checked_sub(1).map_or(-Time::MAX, |j| ramp[j].at + Time(1));
    let hi = ramp.get(i + 1).map_or(Time::MAX, |k| k.at - Time(1));
    if let Some(k) = ramp.get_mut(i) {
        (k.at, k.speed) = (at.clamp(lo, hi), speed.clamp(edit::MIN_SPEED, edit::MAX_SPEED));
    }
    ramp
}

/// Which ready-made curve a clip has, by its number.
pub fn ready_made(c: &Clip) -> Option<usize> {
    // the length is rounded to whole frames, so the points aren't exactly where they would be put now
    let near = (c.source_end() - c.offset).scale(0.04);
    let like = |a: &SpeedPoint, b: &SpeedPoint| {
        (a.at - b.at).abs() <= near && (a.speed - b.speed).abs() < 1e-6 && a.to == b.to
    };
    RampShape::ALL.iter().position(|s| {
        let ready = s.0.for_clip(c);
        ready.len() == c.ramp.len() && ready.iter().zip(&c.ramp).all(|(a, b)| like(a, b))
    })
}

/// The rows below the speed of a clip. `ids` are all clips whose speed is meant.
pub(super) fn rows(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    let shape = ready_made(lead);
    let now = match shape {
        Some(i) => RampShape::ALL[i].1,
        None if lead.ramp.is_empty() => "None",
        None => "Own curve",
    };
    let names = |i: usize| match i {
        0 => "None".to_owned(),
        1 => "Own curve".to_owned(),
        i => RampShape::ALL[i - 2].1.to_owned(),
    };
    let help = "Lets the speed change within the clip.";
    let (_, picked) = w::Row::new("Speed curve").changed(!lead.ramp.is_empty()).help(help).show(ui, |ui| {
        let selected = shape.map_or(usize::from(!lead.ramp.is_empty()), |i| i + 2);
        w::Combo::new(now).name("Speed curve").show(ui, Some(selected), RampShape::ALL.len() + 2, names)
    });
    match picked {
        Some(0) => remove(app, ids),
        Some(1) if lead.ramp.is_empty() => {
            // two points that change nothing yet
            app.ed.edit(LABEL, |p| {
                edit::set_ramp(p, ids, true, |c| {
                    let len = c.source_end() - c.offset;
                    [0.25, 0.75].map(|x| SpeedPoint::new(c.offset + len.scale(x), 1.0)).to_vec()
                });
            });
        }
        Some(i) if i > 1 => apply(app, ids, RampShape::ALL[i - 2].0),
        _ => {}
    }
    if !lead.ramp.is_empty() {
        graph(app, ui, ids, lead);
    }
}

fn graph(app: &mut App, ui: &mut Ui, ids: &[ClipId], c: &Clip) {
    let t = theme(ui);
    let ids = same_points(app.ed.project(), ids, c);
    let set = |app: &mut App, ramp: Vec<SpeedPoint>| {
        app.ed.live(|p| edit::set_ramp(p, &ids, true, |_| ramp.clone()));
    };
    let (area, ground) = ui.allocate_exact_size(vec2(ui.available_width(), 118.0), Sense::click());
    let ground = ground.on_hover_cursor(CursorIcon::Crosshair);
    let plot = area.shrink2(vec2(8.0, 8.0));
    let (from, len) = (c.offset, (c.source_end() - c.offset).max(Time(1)));
    // left is where the clip begins, also if it runs backwards
    let turn = |x: f64| if c.reversed { 1.0 - x } else { x };
    let x_of = |at: Time| plot.left() + plot.width() * turn((at - from).0 as f64 / len.0 as f64) as f32;
    let y_of = |speed: f64| plot.bottom() - plot.height() * level(speed);
    let source = |x: f32| from + len.scale(turn(((x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64));
    let speed = |y: f32| speed_at((plot.bottom() - y) / plot.height()) / c.speed;

    let p = ui.painter().with_clip_rect(area);
    p.rect(area, theme::RADIUS, t.input, Stroke::new(1.0, t.line), StrokeKind::Inside);
    for v in [0.25, 0.5, 1.0, 2.0, 4.0] {
        let y = y_of(v);
        p.hline(area.x_range(), y, Stroke::new(1.0, if v == 1.0 { t.line } else { t.line_soft }));
        if v != 0.5 && v != 2.0 {
            let place = pos2(area.left() + 5.0, y - 1.0);
            p.text(place, egui::Align2::LEFT_BOTTOM, percent(v), theme::small(), t.faint);
        }
    }
    let warp = c.warp();
    let line: Vec<Pos2> = (0..=160)
        .map(|i| {
            let x = plot.left() + plot.width() * i as f32 / 160.0;
            pos2(x, y_of(warp.speed(source(x).0 as f64)))
        })
        .collect();
    p.add(Shape::line(line, Stroke::new(1.75, t.accent)));
    if c.covers(app.playhead) {
        let x = x_of(c.source_time(app.playhead));
        p.vline(x, area.y_range(), Stroke::new(1.0, t.playhead));
    }

    let chosen_id = ui.scope_id().with(("speed point", c.id));
    let mut chosen: usize = ui.data(|d| d.get_temp(chosen_id)).unwrap_or(0).min(c.ramp.len() - 1);
    let mut gone = None;
    for (i, k) in c.ramp.iter().enumerate() {
        let at = pos2(x_of(k.at), y_of(k.speed * c.speed));
        if !area.expand(2.0).x_range().contains(at.x) {
            continue;
        }
        let id = ui.scope_id().with(("point", i));
        let r = ui.interact(Rect::from_center_size(at, vec2(15.0, 15.0)), id, Sense::click_and_drag());
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, i == chosen, format!("Speed point {}", i + 1))
        });
        let r = r.on_hover_cursor(CursorIcon::Grab);
        if r.clicked() || r.drag_started() {
            chosen = i;
        }
        if r.double_clicked() || (r.hovered() && ui.input(|i| i.pointer.secondary_clicked())) {
            gone = Some(i);
        }
        if r.drag_started() {
            app.ed.begin(LABEL);
        }
        if r.dragged()
            && !app.drag_cancelled()
            && let (Some(m), Some(o)) = (r.interact_pointer_pos(), ui.input(|i| i.pointer.press_origin()))
        {
            // straight up or to the side is easy to hit
            let d = m - o;
            let before = app.ed.before().and_then(|p| p.seq().clip(c.id)).map_or(&c.ramp, |c| &c.ramp).clone();
            if let Some(was) = before.get(i) {
                let start = pos2(x_of(was.at), y_of(was.speed * c.speed));
                let to = if d.x.abs() < 4.0 { was.at } else { source(start.x + d.x) };
                let v = if d.y.abs() < 3.0 { was.speed } else { speed(start.y + d.y) };
                app.ed.begin(LABEL);
                app.ed.restart();
                set(app, moved(&before, i, to, v));
            }
        }
        if r.drag_stopped() {
            app.ed.end();
        }
        let fill = if i == chosen { t.accent } else { t.dim };
        p.circle(at, if r.hovered() || r.dragged() { 5.5 } else { 4.5 }, fill, Stroke::new(1.5, t.text));
        if r.dragged() {
            let above = at.y > area.top() + 26.0;
            let side = if above { egui::Align2::CENTER_BOTTOM } else { egui::Align2::CENTER_TOP };
            let place = pos2(at.x.clamp(area.left() + 20.0, area.right() - 20.0), at.y);
            let away = vec2(0.0, if above { -8.0 } else { 8.0 });
            p.text(place + away, side, percent(k.speed * c.speed), theme::small(), t.text);
        }
    }
    if ground.double_clicked()
        && let Some(m) = ground.interact_pointer_pos()
    {
        let (mut ramp, i) = edit::with_point(c, source(m.x));
        ramp[i].speed = speed(m.y);
        app.ed.edit("Add speed point", |p| edit::set_ramp(p, &ids, true, |_| ramp.clone()));
        chosen = i;
    }
    ui.add_space(2.0);

    let k = c.ramp[chosen.min(c.ramp.len() - 1)];
    w::row(ui, "Point", |ui| {
        let meta = Meta { unit: Unit::Percent, decimals: 0, ..w::number(100.0, 1.0, 10000.0) };
        let mut v = k.speed * c.speed * 100.0;
        let e = NumberField::new(&mut v, &meta).width(70.0).name("Speed of the point").show(ui);
        if e.started {
            app.ed.begin(LABEL);
        }
        if e.changed && !app.drag_cancelled() {
            // always from how it was, or what follows would move a little more each time
            app.ed.begin(LABEL);
            app.ed.restart();
            let v = v / 100.0 / c.speed;
            app.ed.live(|p| edit::set_ramp(p, &ids, true, |o| moved(&o.ramp, chosen, k.at, v)));
        }
        if e.ended {
            app.ed.end();
        }
        if IconBtn::new(Icon::Trash, "Remove speed point").small().show(ui).clicked() {
            gone = Some(chosen);
        }
    });
    // the way to the next point belongs to the earlier one in the file
    let way = if c.reversed { chosen.checked_sub(1) } else { Some(chosen).filter(|i| i + 1 < c.ramp.len()) };
    if let Some(i) = way {
        w::row(ui, "To the next", |ui| {
            let mut to = c.ramp[i].to;
            if w::segmented(ui, &mut to, &Glide::ALL).changed() {
                let mut ramp = c.ramp.clone();
                ramp[i].to = to;
                app.ed.edit(LABEL, |p| edit::set_ramp(p, &ids, true, |_| ramp.clone()));
            }
        });
    }
    if let Some(i) = gone.filter(|i| *i < c.ramp.len()) {
        let mut ramp = c.ramp.clone();
        ramp.remove(i);
        app.ed.edit("Remove speed point", |p| edit::set_ramp(p, &ids, true, |_| ramp.clone()));
        chosen = i.saturating_sub(1);
    }
    ui.data_mut(|d| d.insert_temp(chosen_id, chosen));
    w::note(ui, "Double-click adds a point, or removes one.");
}

/// The selected clips whose speed can change.
fn targets(app: &App) -> Vec<ClipId> {
    let p = app.ed.project();
    app.sel.clips.iter().filter(|i| p.seq().clip(*i).is_some_and(|c| runs(p, c))).collect()
}

fn can(app: &App) -> bool {
    app.start.is_none() && !targets(app).is_empty()
}

fn has_curve(app: &App) -> bool {
    let p = app.ed.project();
    app.start.is_none() && app.sel.clips.iter().any(|i| p.seq().clip(i).is_some_and(|c| !c.ramp.is_empty()))
}

fn apply(app: &mut App, ids: &[ClipId], shape: RampShape) {
    let smooth = app.settings.editing.smooth_slow;
    app.ed.edit("Speed curve", |p| {
        edit::smooth_when_slowed(p, ids, smooth, |p| edit::set_ramp(p, ids, true, |c| shape.for_clip(c)));
    });
}

fn remove(app: &mut App, ids: &[ClipId]) {
    app.ed.edit("Remove speed curve", |p| edit::set_ramp(p, ids, true, |_| vec![]));
}

/// A point at the playhead, or removes the one that is there.
fn point_here(app: &mut App) {
    let (p, at) = (app.ed.project(), app.playhead);
    let mut under: Vec<ClipId> = targets(app);
    under.retain(|i| p.seq().clip(*i).is_some_and(|c| c.covers(at)));
    if under.is_empty() {
        // nothing selected there: the topmost clip at the playhead with its sound
        let tracks = p.seq().video.iter().rev().chain(&p.seq().audio).filter(|t| !t.lock);
        let found = tracks.flat_map(|t| &t.clips).find(|c| c.covers(at) && runs(p, c));
        let Some(c) = found else {
            app.toasts.warn("Move the playhead over a video or sound first.");
            return;
        };
        under = edit::linked(p.seq(), &[c.id]);
    }
    let near = app.fps().frame_dur().scale(0.5);
    app.ed.edit("Add speed point", |p| {
        edit::set_ramp(p, &under, true, |c| {
            if let Some(i) = c.ramp.iter().position(|k| (c.timeline_time(k.at) - at).abs() < near) {
                let mut ramp = c.ramp.clone();
                ramp.remove(i);
                return ramp;
            }
            edit::with_point(c, c.source_time(at)).0
        });
    });
    app.sel.set_clips(under);
}

macro_rules! shape {
    ($id:literal, $at:literal, $Shape:ident, $name:literal, $help:literal) => {
        Cmd {
            id: $id,
            name: $name,
            help: $help,
            menu: "Clip/Speed curve",
            at: $at,
            icon: Some(Icon::Curve),
            on: can,
            run: |app| {
                let ids = targets(app);
                apply(app, &ids, RampShape::$Shape);
            },
            ..Cmd::NEW
        }
    };
}

/// Commands of the speed curve; part of those of the inspector.
#[rustfmt::skip]
pub const CMDS: [Cmd; 11] = [
    Cmd {
        id: "speed-point",
        name: "Add speed point",
        help: "The speed can change at the playhead. Again: takes the point away.",
        menu: "Clip/Speed curve",
        at: 304,
        icon: Some(Icon::Keyframe),
        keys: &["Alt+R"],
        on: |app| app.start.is_none() && app.ed.project().seq().clips().next().is_some(),
        run: point_here,
        ..Cmd::NEW
    },
    Cmd {
        id: "speed-curve-remove",
        name: "Remove speed curve",
        help: "The clip has the same speed everywhere again.",
        menu: "Clip/Speed curve",
        at: 305,
        icon: Some(Icon::Close),
        on: has_curve,
        run: |app| {
            let ids = targets(app);
            remove(app, &ids);
        },
        ..Cmd::NEW
    },
    shape!("ramp-speed-up", 401, SpeedUp, "Speed up", "Begins slowly and gets faster and faster."),
    shape!("ramp-slow-down", 402, SlowDown, "Slow down", "Begins fast and ends in slow motion."),
    shape!("ramp-slow-middle", 403, SlowMiddle, "Slow middle", "Slow motion for the best moment in the middle."),
    shape!("ramp-fast-middle", 404, FastMiddle, "Fast middle", "Hurries through the middle."),
    shape!("ramp-bullet", 405, Bullet, "Bullet time", "Fast, nearly stops, and shoots off again."),
    shape!("ramp-hero", 406, Hero, "Hero", "Rushes in, then a long moment in slow motion."),
    shape!("ramp-beats", 407, Beats, "Beats", "Fast and slow in turns, for cuts to music."),
    shape!("ramp-flash-in", 408, FlashIn, "Flash in", "Starts very fast and settles to normal speed."),
    shape!("ramp-flash-out", 409, FlashOut, "Flash out", "Normal speed, and very fast at the end."),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_and_speeds() {
        assert_eq!((level(1.0), level(10.0), level(0.1), level(50.0)), (0.5, 1.0, 0.0, 1.0));
        assert_eq!((speed_at(0.5), speed_at(0.51), speed_at(1.0)), (1.0, 1.0, 10.0));
        for v in [0.25, 0.4, 0.8, 1.5, 3.0, 7.0] {
            assert!((speed_at(level(v)) - v).abs() < 1e-9, "{v}: {}", speed_at(level(v)));
        }
        assert_eq!((percent(0.255), percent(3.0), percent(0.033)), ("26%".into(), "300%".into(), "3.3%".into()));
    }
}
