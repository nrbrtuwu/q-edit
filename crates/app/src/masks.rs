//! What is done with masks: adding them, letting them follow what is under them, attaching other clips to them and putting
//! a text behind somebody. How they are drawn on the picture is in panels/viewer/masks.rs.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::jobs::Job;
use crate::panels::Panel;
use crate::panels::viewer::masks as lines;
use qedit_core::{
    Clip, ClipId, EffectKind, Mask, MaskId, MaskNow, MaskPoint, MaskShape, MaskStep, MediaKind, Project,
    Prop, SeqId, Source, Text, Time, TrackKind, TrackRef, edit, timecode, write_keys,
};
use qedit_engine::follow::{End, Follow, Followed, follow};
use qedit_render::{clip_anchor, clip_space};
use std::sync::Arc;

type Pt = (f64, f64);
/// A number and its values at times of the source.
type Row = (Prop, Vec<(Time, f64)>);

/// What of a mask follows the movement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    Place,
    #[default]
    Size,
    Points,
}

impl How {
    pub const ALL: [(How, &str); 3] =
        [(How::Place, "Place"), (How::Size, "Size, turn"), (How::Points, "Each point")];
}

/// What is remembered about masks while q-edit runs.
#[derive(Default)]
pub struct State {
    /// The mask that is worked on.
    pub sel: Option<(ClipId, MaskId)>,
    /// The points of its path that are selected.
    pub points: Vec<usize>,
    pub how: How,
    /// Attached clips also grow and turn.
    pub grow: bool,
    /// The one that is following just now.
    pub job: Option<(ClipId, MaskId, Job)>,
    pub(crate) mouse: lines::Mouse,
}

// ---------------------------------------------------------------- which clip, which mask

/// The clip masks are for: the leading selected one, else the topmost picture at the playhead.
pub fn target(app: &App) -> Option<ClipId> {
    let p = app.ed.project();
    let s = p.seq();
    let open = |id: ClipId| {
        s.find(id).is_some_and(|(r, _)| r.kind == TrackKind::Video && !s.tracks(r.kind)[r.index].lock)
            && clip_space(p, s.id, id, app.playhead).is_some()
    };
    match app.sel.lead(p) {
        Some(c) => Some(c.id).filter(|id| open(*id)),
        None => (0..s.video.len()).rev().find_map(|i| {
            let c = s.video[i].at(app.playhead)?;
            (c.on && s.audible(TrackRef::video(i)) && c.text().is_none() && open(c.id)).then_some(c.id)
        }),
    }
}

/// The mask that is worked on, if its clip is the leading one: that which was chosen, or the only one it has.
pub fn current(app: &App) -> Option<(ClipId, MaskId)> {
    let c = app.sel.lead(app.ed.project())?;
    let sel = app.ui.viewer.masks.sel.filter(|s| s.0 == c.id && c.mask(s.1).is_some());
    sel.or_else(|| (c.masks.len() == 1).then(|| (c.id, c.masks[0].id)))
}

fn mask(app: &App, (clip, id): (ClipId, MaskId)) -> Option<&Mask> {
    app.ed.project().seq().clip(clip)?.mask(id)
}

/// Changes a mask in one step.
pub fn change(app: &mut App, (clip, id): (ClipId, MaskId), label: &str, f: impl FnOnce(&mut Mask)) {
    app.ed.edit(label, |p| {
        if let Some(m) = p.seq_mut().clip_mut(clip).and_then(|c| c.mask_mut(id)) {
            f(m);
        }
    });
}

/// Works on this mask from now on.
pub fn select(app: &mut App, clip: ClipId, id: MaskId) {
    if app.sel.lead(app.ed.project()).map(|c| c.id) != Some(clip) {
        app.sel.set_clips([clip]);
    }
    let st = &mut app.ui.viewer.masks;
    (st.sel, st.points) = (Some((clip, id)), vec![]);
}

/// Adds a mask to a clip and selects it.
pub(crate) fn add(app: &mut App, clip: ClipId, mask: Mask) -> Option<MaskId> {
    let label = format!("Add {} mask", mask.shape.name().to_lowercase());
    let id = app.ed.edit(&label, |p| edit::add_mask(p, clip, mask))?;
    select(app, clip, id);
    Some(id)
}

/// A shape of half the size in the middle of what the viewer shows of the clip.
fn add_shape(app: &mut App, shape: MaskShape) {
    let Some(clip) = target(app) else { return };
    app.pause();
    app.dock.show_panel(Panel::Viewer);
    let mut m = Mask::new(MaskId(0), shape);
    for prop in [Prop::MaskW, Prop::MaskH] {
        m.props.set(prop, Time::ZERO, 50.0);
    }
    add(app, clip, m);
}

pub fn remove(app: &mut App, (clip, id): (ClipId, MaskId)) {
    app.ed.edit("Remove mask", |p| {
        if let Some(c) = p.seq_mut().clip_mut(clip) {
            c.masks.retain(|m| m.id != id);
            c.mask_effects &= !c.masks.is_empty();
        }
    });
}

// ---------------------------------------------------------------- following

/// Everything about following that is worked out before it begins, and what is needed to read the result.
struct Plan {
    p: Arc<Project>,
    seq: SeqId,
    clip: ClipId,
    /// The clip whose video is followed: the same one, or one under an adjustment layer.
    video: ClipId,
    now: MaskNow,
    how: How,
    start: Time,
    task: Follow,
}

/// The part of the timeline in which both clips are, up to the start of the last frame.
fn both(p: &Project, a: &Clip, b: &Clip) -> (Time, Time) {
    let end = a.end().min(b.end()) - p.seq().fps.frame_dur();
    (a.start.max(b.start), p.seq().fps.round(end))
}

impl Plan {
    fn new(
        p: &Arc<Project>,
        (clip, id): (ClipId, MaskId),
        t: Time,
        forward: bool,
        how: How,
    ) -> Result<Plan, &'static str> {
        let s = p.seq();
        let nowhere = "Move the playhead onto the clip first.";
        let c = s.clip(clip).ok_or(nowhere)?;
        let m = c.mask(id).ok_or(nowhere)?;
        let space = clip_space(p, s.id, clip, t).ok_or(nowhere)?;
        let now = m.now(c.source_time(t));
        let film = |c: &&Clip| p.media_of(c).is_some_and(|m| m.kind == MediaKind::Video);
        let track = s.find(clip).ok_or(nowhere)?.0.index;
        // a picture, a text or a colour doesn't move by itself, but what is under it may
        let under = || {
            let seen = |i: &usize| s.audible(TrackRef::video(*i));
            (0..track).rev().filter(seen).find_map(|i| s.video[i].at(t).filter(|c| c.on).filter(film))
        };
        let v = Some(c).filter(film).or_else(under);
        let v = v.ok_or("Only videos can be followed. There is none under this mask.")?;
        let media = p.media_of(v).filter(|m| !m.offline).ok_or("The video's file is missing.")?;
        let (first, last) = both(p, c, v);
        let to = if forward { last } else { first };
        if forward && t >= to || !forward && t <= to {
            return Err(match forward {
                true => "The playhead is at the end of the clip. Move it to where following shall begin.",
                false => "The playhead is at the start of the clip. Move it to where following shall begin.",
            });
        }
        let (from, to) = (v.source_time(t), v.source_time(to));
        if from == to {
            return Err("The picture stands still here.");
        }
        let there = clip_space(p, s.id, v.id, t).ok_or(nowhere)?;
        let share = |q: Pt| {
            let q = there.from_frame(space.to_frame(q));
            (q.0 / there.size.0, q.1 / there.size.1)
        };
        let line = now.outline(space.size, 0.0);
        let step = (space.size.0 + space.size.1) / 200.0;
        let area = qedit_core::polygon(&line, step).into_iter().map(share).collect();
        let center = share((now.center.0 * space.size.0, now.center.1 * space.size.1));
        let how = if m.outline().is_none() && how == How::Points { How::Size } else { how };
        let ends = |q: &MaskPoint| {
            [q.at, (q.at.0 + q.before.0, q.at.1 + q.before.1), (q.at.0 + q.after.0, q.at.1 + q.after.1)]
        };
        let points =
            if how == How::Points { line.iter().flat_map(ends).map(share).collect() } else { vec![] };
        let task = Follow { media: media.clone(), from, to, area, center, points };
        Ok(Plan { p: p.clone(), seq: s.id, clip, video: v.id, now, how, start: t, task })
    }

    /// When something of the video is on the timeline.
    fn time(&self, t: Time) -> Option<Time> {
        let s = self.p.sequence(self.seq)?;
        let (c, v) = (s.clip(self.clip)?, s.clip(self.video)?);
        let (first, last) = both(&self.p, c, v);
        Some(v.timeline_time(t).clamp(first, last))
    }

    /// What was found, as moments of the mask, sorted by time; and the size of its clip's picture.
    fn steps(&self, found: &[Followed]) -> Option<(Vec<MaskStep>, Pt)> {
        let c = self.p.sequence(self.seq)?.clip(self.clip)?;
        let size = clip_space(&self.p, self.seq, self.clip, self.start)?.size;
        let mut steps: Vec<MaskStep> = vec![];
        let mut first: Option<(f64, f64)> = None;
        let mut before = 0.0;
        for f in found {
            let t = self.time(f.t)?;
            let (own, there) =
                (clip_space(&self.p, self.seq, self.clip, t)?, clip_space(&self.p, self.seq, self.video, t)?);
            let film = |q: Pt| own.from_frame(there.to_frame(q));
            let put = |q: Pt| film((q.0 * there.size.0, q.1 * there.size.1));
            // a stick that turns and grows with it shows what that is in the mask's own picture
            let at = (f.center.0 * there.size.0, f.center.1 * there.size.1);
            let (sin, cos) = f.turn.to_radians().sin_cos();
            let (a, b) = (film(at), film((at.0 + 100.0 * f.zoom * cos, at.1 + 100.0 * f.zoom * sin)));
            let (length, angle) = ((b.0 - a.0).hypot(b.1 - a.1), (b.1 - a.1).atan2(b.0 - a.0).to_degrees());
            let (length0, angle0) = *first.get_or_insert((length, angle));
            let turn = angle - angle0;
            let turn = turn + ((before - turn) / 360.0).round() * 360.0;
            before = turn;
            let k = length / length0.max(1e-9);
            let center = (a.0 / size.0, a.1 / size.1);
            let whole = self.how == How::Size;
            let points = (self.how == How::Points).then(|| {
                let now = MaskNow { center, ..self.now.clone() };
                let own = |q: &Pt| now.from_picture(put(*q), size);
                let all = f.points.chunks(3).map(|q| {
                    let (at, one, two) = (own(&q[0]), own(&q[1]), own(&q[2]));
                    MaskPoint {
                        at,
                        before: (one.0 - at.0, one.1 - at.1),
                        after: (two.0 - at.0, two.1 - at.1),
                    }
                });
                all.collect()
            });
            steps.push(MaskStep {
                t: if self.clip == self.video { f.t } else { c.source_time(t) },
                center,
                size: whole.then_some((self.now.size.0 * k, self.now.size.1 * k)),
                turn: whole.then_some(self.now.turn + turn),
                points,
            });
        }
        steps.sort_by_key(|s| s.t);
        steps.dedup_by_key(|s| s.t);
        Some((steps, size))
    }
}

/// Lets the mask that is worked on follow what is under it, from the playhead to the end or the start of the clip.
pub fn start(app: &mut App, forward: bool) {
    let Some(which) = current(app).filter(|_| app.ui.viewer.masks.job.is_none()) else { return };
    app.pause();
    let plan = Plan::new(app.ed.project(), which, app.playhead, forward, app.ui.viewer.masks.how);
    let plan = match plan {
        Ok(p) => p,
        Err(why) => return app.toasts.info(why),
    };
    let task = plan.task.clone();
    let job = app.jobs.start(
        "Following",
        move |job| {
            follow(&task, |part, _| {
                job.progress(part);
                !job.cancelled()
            })
        },
        move |app, found| {
            app.ui.viewer.masks.job = None;
            match found {
                Ok((found, end)) => finish(app, &plan, which, &found, end),
                Err(e) => {
                    log::error!("following: {e:#}");
                    app.toasts.warn(e.to_string());
                }
            }
        },
    );
    app.ui.viewer.masks.job = Some((which.0, which.1, job));
}

fn finish(app: &mut App, plan: &Plan, which: (ClipId, MaskId), found: &[Followed], end: End) {
    let steps = plan.steps(found).filter(|s| s.0.len() > 1);
    let last = found.last().and_then(|f| plan.time(f.t)).filter(|_| plan.seq == app.ed.project().active);
    let there = mask(app, which).is_some();
    if let Some((steps, size)) = steps.filter(|_| there) {
        change(app, which, "Follow movement", |m| m.write_steps(&steps, size));
    } else if end == End::Done || !there {
        return;
    }
    let at = last.map_or(String::new(), |t| format!(" at {}", timecode(t, app.fps())));
    match end {
        End::Done => return app.toasts.good("The mask follows the movement"),
        End::Stopped => app.toasts.info(format!("Stopped{at}")),
        End::Lost => {
            app.toasts.warn(format!("Lost it{at}. Put the mask back in its place there and follow on."))
        }
        End::Left => app.toasts.info(format!("It leaves the picture{at}")),
    }
    // where it goes on
    if let Some(t) = last {
        app.seek(app.fps().round(t));
    }
}

// ---------------------------------------------------------------- attaching

/// The clips that can be attached to a mask: those of other video tracks at the playhead, texts first.
pub fn attachable(app: &App, clip: ClipId) -> Vec<(ClipId, String)> {
    let p = app.ed.project();
    let s = p.seq();
    let tracks = s.video.iter().rev().filter(|t| !t.lock);
    let mut all: Vec<&Clip> = tracks
        .filter_map(|t| t.at(app.playhead))
        .filter(|c| c.id != clip && c.on && c.source != Source::Adjustment)
        .collect();
    all.sort_by_key(|c| c.text().is_none());
    all.into_iter().map(|c| (c.id, p.clip_name(c))).collect()
}

/// Places, and with `grow` also sizes and angles, that keep a clip where it is on a mask at t0: the numbers and their
/// keyframes in the clip's source.
fn attached(
    p: &Project,
    (clip, id): (ClipId, MaskId),
    other: ClipId,
    t0: Time,
    grow: bool,
) -> Option<Vec<Row>> {
    let s = p.seq();
    let (c, o) = (s.clip(clip)?, s.clip(other)?);
    let m = c.mask(id)?;
    // the middle of the mask in the frame, and a stick that turns and grows with it
    let at = |t: Time| {
        let (space, now) = (clip_space(p, s.id, clip, t)?, m.now(c.source_time(t)));
        let size = (now.size.0 * now.size.1).abs().sqrt() * 100.0;
        let mid = (now.center.0 * space.size.0, now.center.1 * space.size.1);
        let (sin, cos) = now.turn.to_radians().sin_cos();
        let (a, b) = (space.to_frame(mid), space.to_frame((mid.0 + size * cos, mid.1 + size * sin)));
        Some((a, (b.0 - a.0, b.1 - a.1)))
    };
    let (mid0, stick0) = at(t0)?;
    let anchor = clip_anchor(p, s.id, other, t0)?;
    let off = (anchor.0 - mid0.0, anchor.1 - mid0.1);
    let get = |x: Prop| o.get(x, t0);
    let was = [get(Prop::PosX), get(Prop::PosY), get(Prop::Zoom), get(Prop::Rotation)];
    let (first, last) = both(p, c, o);
    let fps = s.fps;
    let mut rows: [Vec<(Time, f64)>; 4] = Default::default();
    let mut before = 0.0;
    for n in fps.frame(first)..=fps.frame(last) {
        let t = fps.time(n);
        let (mid, stick) = at(t)?;
        let l = (stick0.0 * stick0.0 + stick0.1 * stick0.1).max(1e-9);
        // how the stick turned and grew, as one complex number
        let k = match grow {
            true => {
                ((stick.0 * stick0.0 + stick.1 * stick0.1) / l, (stick.1 * stick0.0 - stick.0 * stick0.1) / l)
            }
            false => (1.0, 0.0),
        };
        let to = (mid.0 + k.0 * off.0 - k.1 * off.1, mid.1 + k.1 * off.0 + k.0 * off.1);
        let turn = k.1.atan2(k.0).to_degrees();
        let turn = turn + ((before - turn) / 360.0f64).round() * 360.0;
        before = turn;
        let v =
            [was[0] + to.0 - anchor.0, was[1] - (to.1 - anchor.1), was[2] * k.0.hypot(k.1), was[3] + turn];
        let own = o.source_time(t);
        rows.iter_mut().zip(v).for_each(|(r, v)| r.push((own, v)));
    }
    // a clip that is played backwards
    rows.iter_mut().for_each(|r| r.sort_by_key(|x| x.0));
    let props = [Prop::PosX, Prop::PosY, Prop::Zoom, Prop::Rotation];
    Some(props.into_iter().zip(rows).take(if grow { 4 } else { 2 }).collect())
}

/// Lets another clip move with the mask that is worked on, from where it is now.
pub fn attach(app: &mut App, other: ClipId) {
    let Some(which) = current(app) else { return };
    let moves = |c: &Clip| {
        let m = c.mask(which.1);
        m.is_some_and(|m| m.key_times().next().is_some())
            || c.props.animated(Prop::PosX)
            || c.props.animated(Prop::PosY)
    };
    if !app.ed.project().seq().clip(which.0).is_some_and(moves) {
        return app.toasts.info("The mask stands still. Let it follow the movement first.");
    }
    let grow = app.ui.viewer.masks.grow;
    let rows = attached(app.ed.project(), which, other, app.playhead, grow);
    let Some(rows) = rows.filter(|r| r[0].1.len() > 1) else {
        return app.toasts.info("Move the playhead to where both clips are.");
    };
    app.ed.edit("Attach to mask", |p| {
        let Some(c) = p.seq_mut().clip_mut(other) else { return };
        for (prop, values) in rows {
            let most = if prop == Prop::PosX || prop == Prop::PosY { 0.3 } else { 0.1 };
            write_keys(c.props.param_mut(prop), &values, most);
        }
    });
    let name = app.ed.project().seq().clip(other).map(|c| app.ed.project().clip_name(c)).unwrap_or_default();
    app.toasts.good(format!("{name} moves with the mask"));
}

/// The clip the command attaches: another selected one, else the first of [`attachable`].
fn to_attach(app: &App) -> Option<ClipId> {
    let (clip, _) = current(app)?;
    let all = attachable(app, clip);
    let selected = all.iter().find(|x| app.sel.clips.contains(x.0));
    selected.or(all.first()).map(|x| x.0)
}

// ---------------------------------------------------------------- a text behind somebody

/// Whether a clip shows only a part of its picture, by masks or a green screen.
fn cut_out(c: &Clip) -> bool {
    let keyed = c.effects.iter().any(|e| e.on && e.kind == EffectKind::ChromaKey);
    keyed || !c.mask_effects && c.masks.iter().any(|m| m.on)
}

/// Puts a text behind what is cut out of the clip. If nothing is yet, that is drawn first.
pub fn behind(app: &mut App) {
    let p = app.ed.project();
    // a selected text is the one that is meant, and the clip is what is under it
    let text = app.sel.lead(p).filter(|c| c.text().is_some()).map(|c| c.id);
    if text.is_some() {
        app.sel.clear();
    }
    let Some(clip) = target(app) else {
        app.sel.set_clips(text);
        return app.toasts.info("Move the playhead onto the clip with the person first.");
    };
    app.sel.set_clips(text.into_iter().chain([clip]));
    app.dock.show_panel(Panel::Viewer);
    if app.ed.project().seq().clip(clip).is_some_and(cut_out) {
        make_behind(app, clip);
    } else {
        lines::begin(app, clip, true);
    }
}

/// The second half of [`behind`], once there is a mask.
pub(crate) fn make_behind(app: &mut App, clip: ClipId) {
    let s = app.ed.project().seq();
    let here = |c: &&Clip| c.text().is_some() && c.start <= app.playhead && c.end() > app.playhead;
    let selected = app.sel.clips.iter().filter_map(|id| s.clip(id)).find(here);
    let above = s.find(clip).map_or(0, |f| f.0.index + 1);
    let there =
        selected.or_else(|| s.video.get(above..)?.iter().filter_map(|t| t.at(app.playhead)).find(here));
    let text = there.map(|c| c.id);
    let look = Text { text: "TITLE".into(), size: 24.0, outline: 0.0, shadow: 0.0, ..Text::default() };
    let new = Clip::new(ClipId(0), Source::Text(Box::new(look)), Time::ZERO, Time::from_secs(1.0));
    let made = app.ed.edit("Text behind a person", |p| edit::text_behind(p, clip, text, new));
    let Some(made) = made else {
        return app
            .toasts
            .warn("That didn't work here. Unlock the track of the clip, or switch its mask on.");
    };
    app.sel.set_clips([made.text]);
    app.ui.viewer.masks.sel = None;
    if text.is_none() {
        // what it says is written next
        app.ui.titles.type_into = Some(made.text);
        app.dock.show_panel(Panel::Inspector);
        app.ui.inspector.tab = crate::panels::inspector::Tab::Text;
    }
    app.toasts.good("The text is behind what you cut out");
}

// ---------------------------------------------------------------- commands

const fn cmd(id: &'static str, name: &'static str, at: u16, help: &'static str) -> Cmd {
    Cmd { id, name, menu: "Clip/Masks", at, help, on: can_add, ..Cmd::NEW }
}
fn can_add(app: &App) -> bool {
    app.start.is_none() && target(app).is_some()
}
fn has_mask(app: &App) -> bool {
    app.start.is_none() && current(app).is_some()
}
fn idle(app: &App) -> bool {
    has_mask(app) && app.ui.viewer.masks.job.is_none()
}

pub const CMDS: &[Cmd] = &[
    Cmd {
        icon: Some(Icon::MaskBox),
        run: |app| add_shape(app, MaskShape::Rectangle),
        ..cmd("mask-rectangle", "Rectangle mask", 313, "Shows only what is in a rectangle.")
    },
    Cmd {
        icon: Some(Icon::Mask),
        run: |app| add_shape(app, MaskShape::Ellipse),
        ..cmd("mask-ellipse", "Ellipse mask", 314, "Shows only what is in a circle or an ellipse.")
    },
    Cmd {
        icon: Some(Icon::Pen),
        keys: &["Shift+G"],
        checked: Some(|app| matches!(app.ui.viewer.mode, crate::panels::viewer::Mode::Pen(_))),
        run: |app| {
            if lines::drawing(app) {
                lines::cancel(app);
            } else if let Some(clip) = target(app) {
                app.dock.show_panel(Panel::Viewer);
                lines::begin(app, clip, false);
            }
        },
        ..cmd("mask-pen", "Draw a mask", 315, "Shows only what you draw around, with corners and curves.")
    },
    Cmd {
        icon: Some(Icon::TextBehind),
        run: behind,
        ..cmd(
            "mask-text-behind",
            "Text behind a person",
            400,
            "Draw around somebody, and the text is between them and the background.",
        )
    },
    Cmd {
        icon: Some(Icon::Link),
        on: |app| has_mask(app) && to_attach(app).is_some(),
        run: |app| {
            if let Some(id) = to_attach(app) {
                attach(app, id);
            }
        },
        ..cmd(
            "mask-attach",
            "Attach the text or picture to the mask",
            401,
            "It moves with the mask from then on.",
        )
    },
    Cmd {
        icon: Some(Icon::Follow),
        on: idle,
        run: |app| start(app, true),
        ..cmd(
            "mask-follow",
            "Follow the movement",
            500,
            "The mask stays on what is under it, until the end of the clip.",
        )
    },
    Cmd {
        icon: Some(Icon::Reverse),
        on: idle,
        run: |app| start(app, false),
        ..cmd(
            "mask-follow-back",
            "Follow it backwards",
            501,
            "The same from the playhead back to the start of the clip.",
        )
    },
    Cmd {
        icon: Some(Icon::Stop),
        on: |app| app.ui.viewer.masks.job.is_some(),
        run: |app| {
            if let Some((_, _, job)) = &app.ui.viewer.masks.job {
                job.cancel();
            }
        },
        ..cmd("mask-follow-stop", "Stop following", 502, "What was found until then stays.")
    },
    Cmd {
        icon: Some(Icon::Contrast),
        on: has_mask,
        checked: Some(|app| current(app).and_then(|m| mask(app, m)).is_some_and(|m| m.invert)),
        run: |app| {
            if let Some(m) = current(app) {
                change(app, m, "Invert mask", |m| m.invert ^= true);
            }
        },
        ..cmd("mask-invert", "Invert the mask", 600, "Shows what is outside of it.")
    },
    Cmd {
        icon: Some(Icon::Trash),
        on: has_mask,
        run: |app| {
            if let Some(m) = current(app) {
                remove(app, m);
            }
        },
        ..cmd("mask-remove", "Remove the mask", 601, "")
    },
];

/// The menu for a click with the right button on a mask.
pub(crate) const MENU: &[&str] = &[
    "mask-follow",
    "mask-follow-back",
    "mask-attach",
    "mask-text-behind",
    "-",
    "mask-invert",
    "mask-remove",
];

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::{Fps, MediaInfo};

    fn s(x: f64) -> Time {
        Time::from_secs(x)
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 0.02, "{a} should be {b}");
    }

    /// V1: a video from 0 to 4 s, half as large and turned; V2: an adjustment layer; V3: a text. The mask is on `on`.
    fn project(on: usize) -> (Arc<Project>, (ClipId, MaskId), ClipId) {
        let mut p = Project::new(1920, 1080, Fps::new(25, 1), 3, 0);
        let info = MediaInfo { width: 1280, height: 720, dur: s(10.0), ..Default::default() };
        let media = qedit_core::MediaId(p.new_id());
        let json =
            serde_json::json!({ "id": media, "path": "a.mp4", "name": "a", "kind": "video", "info": info });
        p.media.push(serde_json::from_value(json).unwrap());
        let sources =
            [Source::Media { id: media, stream: 0 }, Source::Adjustment, Source::Text(Box::default())];
        let ids: Vec<ClipId> = sources
            .into_iter()
            .enumerate()
            .map(|(i, source)| {
                let id = ClipId(p.new_id());
                p.seq_mut().video[i].clips.push(Clip::new(id, source, Time::ZERO, s(4.0)));
                id
            })
            .collect();
        let c = p.seq_mut().clip_mut(ids[0]).unwrap();
        for (prop, v) in [(Prop::Zoom, 50.0), (Prop::PosX, 100.0), (Prop::Rotation, 90.0)] {
            c.props.set(prop, Time::ZERO, v);
        }
        let mut m = Mask::new(MaskId(0), MaskShape::Ellipse);
        m.props.set(Prop::MaskW, Time::ZERO, 20.0);
        m.props.set(Prop::MaskH, Time::ZERO, 20.0);
        let id = edit::add_mask(&mut p, ids[on], m).unwrap();
        (Arc::new(p), (ids[on], id), ids[2])
    }

    #[test]
    fn a_followed_layer_moves_as_the_video_under_it_is_seen() {
        let (p, which, _) = project(1);
        let plan = Plan::new(&p, which, s(1.0), true, How::Size).unwrap();
        assert_eq!((plan.task.from, plan.task.to), (s(1.0), s(3.96)));
        // the frame's middle is 100 pixels to the left of the video's, which is its bottom, as it lies on its side
        near(plan.task.center.0, 0.0);
        near(plan.task.center.1, 100.0 / 540.0);
        // something goes to the right in the file: down on the screen
        let a = Followed { t: s(1.0), center: plan.task.center, zoom: 1.0, turn: 0.0, points: vec![] };
        let b = Followed { t: s(2.0), center: (0.1, a.center.1), zoom: 1.5, turn: 20.0, points: vec![] };
        let (steps, size) = plan.steps(&[a, b]).unwrap();
        assert_eq!((steps.len(), size), (2, (1920.0, 1080.0)));
        near(steps[1].center.0, 0.0);
        near(steps[1].center.1, 0.1 * 960.0 / 1080.0);
        near(steps[1].size.unwrap().0, 0.3);
        near(steps[1].turn.unwrap(), 20.0);
        // on the clip itself it is what the file says
        let (p, which, _) = project(0);
        let plan = Plan::new(&p, which, s(1.0), false, How::Place).unwrap();
        assert_eq!((plan.task.from, plan.task.to), (s(1.0), s(0.0)));
        let found = [(1.0, 0.0), (0.5, 0.1)].map(|(t, x)| Followed {
            t: s(t),
            center: (x, -x),
            zoom: 1.0,
            turn: 0.0,
            points: vec![],
        });
        let (steps, _) = plan.steps(&found).unwrap();
        assert!(steps[0].t == s(0.5) && steps[0].size.is_none());
        near(steps[0].center.0, 0.1);
        near(steps[0].center.1, -0.1);
        assert!(Plan::new(&p, which, s(3.96), true, How::Place).is_err());
    }

    #[test]
    fn what_is_attached_stays_where_it_is_on_the_mask() {
        let (p, which, text) = project(0);
        let mut p = (*p).clone();
        let m = p.seq_mut().clip_mut(which.0).unwrap().mask_mut(which.1).unwrap();
        // the mask goes to the right end of the file's picture and doubles
        write_keys(m.props.param_mut(Prop::MaskX), &[(s(0.0), 0.0), (s(4.0), 50.0)], 0.01);
        write_keys(m.props.param_mut(Prop::MaskW), &[(s(0.0), 20.0), (s(4.0), 40.0)], 0.01);
        write_keys(m.props.param_mut(Prop::MaskH), &[(s(0.0), 20.0), (s(4.0), 40.0)], 0.01);
        let rows = attached(&p, which, text, s(0.0), false).unwrap();
        let at = |i: usize, n: usize| rows[i].1[n].1;
        // as seen: down, a quarter of the frame's width
        near(at(0, 50), 0.0);
        near(at(1, 50), -240.0);
        assert_eq!((rows.len(), rows[0].1.len()), (2, 100));
        let rows = attached(&p, which, text, s(0.0), true).unwrap();
        let at = |i: usize, n: usize| rows[i].1[n].1;
        // it is 100 to the left of the mask, and then 150
        near(at(0, 50), -50.0);
        near(at(2, 50), 150.0);
        near(at(3, 50), 0.0);
    }
}
