//! Selecting, moving, growing and turning clips on the picture. A drag is worked out anew for every movement from how
//! the clips were when it began, so nothing adds up and Esc or undo bring back exactly that.
use super::Mode;
use super::view::View;
use crate::App;
use crate::theme::{self, Theme};
use crate::widgets as w;
use egui::{Align, Color32, CursorIcon, Key, Modifiers, Painter, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Ui};
use egui::{pos2, vec2};
use qedit_core::{Clip, ClipId, Project, Prop, SeqId, Source, Time, TrackKind, edit};
use qedit_render::{Place, clip_anchor, clip_at, clip_place, clip_quad, text_engine};

type P = (f64, f64);

fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}
fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}
fn dot(a: P, b: P) -> f64 {
    a.0 * b.0 + a.1 * b.1
}
fn turned(p: P, degrees: f64) -> P {
    let (s, c) = degrees.to_radians().sin_cos();
    (c * p.0 - s * p.1, s * p.0 + c * p.1)
}
fn middle(a: P, b: P) -> P {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// What is under the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// Top left, top right, bottom right, bottom left.
    Corner(usize),
    /// Top, right, bottom, left.
    Side(usize),
    Turn,
    Anchor,
    /// A keyframe of the motion path, by its time in the source.
    Key(Time),
    Clip(ClipId),
}

/// A clip as it was when the drag began.
#[derive(Clone, Debug)]
struct Was {
    id: ClipId,
    /// The playhead in its source.
    at: Time,
    /// y up, as in the project.
    pos: P,
    zoom: f64,
    scale: P,
    turn: f64,
    /// Where its anchor point is in the frame.
    anchor: P,
    quad: [P; 4],
    place: Place,
    /// Width and height of a blur box.
    hide: Option<P>,
    text: bool,
}

fn was(p: &Project, seq: SeqId, id: ClipId, t: Time) -> Option<Was> {
    let c = p.sequence(seq)?.clip(id)?;
    let at = c.source_time(t);
    let get = |x: Prop| c.props.at(x, at);
    Some(Was {
        id,
        at,
        pos: (get(Prop::PosX), get(Prop::PosY)),
        zoom: get(Prop::Zoom),
        scale: (get(Prop::ScaleX), get(Prop::ScaleY)),
        turn: get(Prop::Rotation),
        anchor: clip_anchor(p, seq, id, t)?,
        quad: clip_quad(p, seq, id, t)?,
        place: clip_place(p, seq, id, t)?,
        hide: matches!(c.source, Source::Hide { .. }).then(|| (get(Prop::BoxW), get(Prop::BoxH))),
        text: c.text().is_some(),
    })
}

/// Lines things snap to: x values and y values.
#[derive(Clone, Debug, Default)]
struct Lines(Vec<f64>, Vec<f64>);

/// The bounds of points: left, top, right, bottom.
fn bounds(points: impl Iterator<Item = P>) -> [f64; 4] {
    points.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
        [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]
    })
}

/// A drag on the picture.
pub struct Grab {
    hit: Hit,
    seq: SeqId,
    t: Time,
    was: Vec<Was>,
    /// Where the mouse went down.
    from: P,
    bounds: [f64; 4],
    lines: Lines,
    last: Option<(P, Modifiers)>,
    shown: Shown,
}

/// What is drawn while dragging.
#[derive(Clone, Debug, Default)]
struct Shown {
    /// Snapped to these: x, y.
    x: Option<f64>,
    y: Option<f64>,
    note: String,
}

/// The selected clips that have a picture at the playhead; the leading one last.
pub fn pictured(app: &App) -> Vec<ClipId> {
    let p = app.ed.project();
    let s = p.seq();
    let seen = |id: &ClipId| {
        s.find(*id).is_some_and(|(r, i)| {
            r.kind == TrackKind::Video && s.audible(r) && s.tracks(r.kind)[r.index].clips[i].source != Source::Adjustment
        }) && clip_quad(p, s.id, *id, app.playhead).is_some()
    };
    app.sel.clips.iter().filter(seen).collect()
}

/// Those of them that may be changed.
fn movable(app: &App) -> Vec<ClipId> {
    let s = app.ed.project().seq();
    let open = |id: &ClipId| s.find(*id).is_some_and(|(r, _)| !s.tracks(r.kind)[r.index].lock);
    pictured(app).into_iter().filter(open).collect()
}

fn on_screen(view: &View, q: &[P; 4]) -> [Pos2; 4] {
    q.map(|p| view.to_screen(p))
}

/// Where the handles are: corners, middles of the sides, and the one for turning.
pub(super) struct Spots {
    pub corners: [Pos2; 4],
    pub sides: [Pos2; 4],
    pub turn: Option<Pos2>,
    pub small: bool,
}

pub(super) fn spots(view: &View, q: &[P; 4]) -> Spots {
    let c = on_screen(view, q);
    let mid = |a: usize, b: usize| c[a] + (c[b] - c[a]) / 2.0;
    let (sides, centre) = ([mid(0, 1), mid(1, 2), mid(2, 3), mid(3, 0)], mid(0, 2));
    let small = (c[1] - c[0]).length().min((c[3] - c[0]).length()) < 44.0;
    // above the picture, or in it where there is no room outside
    let up = (sides[0] - centre).normalized();
    let room = view.area.shrink(7.0);
    let turn = [sides[0] + up * 24.0, sides[0] - up * 24.0].into_iter().find(|p| room.contains(*p));
    Spots { corners: c, sides, turn, small }
}

/// The frame around several clips.
fn group_quad(app: &App, ids: &[ClipId]) -> Option<[P; 4]> {
    let (p, t) = (app.ed.project(), app.playhead);
    let quads: Vec<[P; 4]> = ids.iter().filter_map(|id| clip_quad(p, p.active, *id, t)).collect();
    match quads.len() {
        0 => None,
        1 => Some(quads[0]),
        _ => {
            let [l, t, r, b] = bounds(quads.into_iter().flatten());
            Some([(l, t), (r, t), (r, b), (l, b)])
        }
    }
}

/// The keyframes of a movement with their places, and the points of the line through them.
type Path = (Vec<(Time, P)>, Vec<P>);

/// Whether the leading clip moves with keyframes, then its way: its keyframes and points in between.
fn path(app: &App, id: ClipId) -> Option<Path> {
    let p = app.ed.project();
    let c = p.seq().clip(id)?;
    let keys = |x: Prop| c.props.0.get(&x).map_or(&[][..], |k| &k.keys);
    let mut times: Vec<Time> = keys(Prop::PosX).iter().chain(keys(Prop::PosY)).map(|k| k.t).collect();
    times.sort();
    times.dedup();
    let (first, last) = (*times.first()?, *times.last()?);
    let now = c.source_time(app.playhead);
    let pos = |t: Time| (c.props.at(Prop::PosX, t), -c.props.at(Prop::PosY, t));
    let off = sub(clip_anchor(p, p.active, id, app.playhead)?, pos(now));
    let n = 90;
    let step = |i: i64| Time(first.0 + (last - first).0 / n * i);
    let line = (0..=n).map(|i| add(pos(step(i)), off)).collect();
    Some((times.into_iter().map(|t| (t, add(pos(t), off))).collect(), line))
}

/// What the mouse is over at `at`.
pub(super) fn hit(app: &App, view: &View, at: Pos2) -> Option<Hit> {
    let p = app.ed.project();
    let ids = movable(app);
    if app.ui.viewer.handles && !app.transport.playing() {
        let near = |q: Pos2, r: f32| (q - at).length() <= r;
        if let Some(q) = group_quad(app, &ids) {
            let lead = ids[ids.len() - 1];
            if let Some((keys, _)) = path(app, lead).filter(|_| ids.len() == 1)
                && let Some(k) = keys.iter().find(|k| near(view.to_screen(k.1), 7.0))
            {
                return Some(Hit::Key(k.0));
            }
            let s = spots(view, &q);
            if s.turn.is_some_and(|c| near(c, 9.0)) {
                return Some(Hit::Turn);
            }
            if let Some(i) = (0..4).find(|i| near(s.corners[*i], 9.0)) {
                return Some(Hit::Corner(i));
            }
            let clip = p.seq().clip(lead);
            let text = clip.is_some_and(|c| c.text().is_some());
            if ids.len() == 1 && !s.small {
                let grab = |i: &usize| (!text || i % 2 == 1) && near(s.sides[*i], 9.0);
                if let Some(i) = (0..4).find(grab) {
                    return Some(Hit::Side(i));
                }
            }
            if ids.len() == 1
                && shows_anchor(app, clip?)
                && clip_anchor(p, p.active, lead, app.playhead).is_some_and(|a| near(view.to_screen(a), 8.0))
            {
                return Some(Hit::Anchor);
            }
        }
    }
    clip_at(p, p.active, app.playhead, view.to_frame(at)).map(Hit::Clip)
}

/// The anchor point can be grabbed when somebody asked for it or already moved it; else it would be in the way of
/// everybody who grabs a clip in its middle.
fn shows_anchor(app: &App, c: &Clip) -> bool {
    app.ui.viewer.anchor || !c.props.is_default(Prop::AnchorX) || !c.props.is_default(Prop::AnchorY)
}

/// Selects a clip with what is linked to it; it leads the selection.
fn select(app: &mut App, id: ClipId, more: bool) {
    let s = app.ed.project().seq();
    let all = if app.settings.timeline.linked { edit::linked(s, &[id]) } else { vec![id] };
    if more && app.sel.clips.contains(id) {
        all.into_iter().for_each(|c| app.sel.clips.remove(c));
        return;
    }
    if !more {
        app.sel.clear();
    }
    app.sel.clips.extend(all);
    app.sel.clips.remove(id);
    app.sel.clips.add(id);
}

/// The clip under the one that is selected at this point, going around: for Alt+click.
fn below(app: &App, at: P) -> Option<ClipId> {
    let p = app.ed.project();
    let s = p.seq();
    let all: Vec<ClipId> = (0..s.video.len())
        .rev()
        .filter_map(|i| s.video[i].at(app.playhead).filter(|_| s.audible(qedit_core::TrackRef::video(i))))
        .filter(|c| c.source != Source::Adjustment)
        .filter(|c| clip_place(p, s.id, c.id, app.playhead).is_some_and(|q| q.contains(at.0, at.1)))
        .map(|c| c.id)
        .collect();
    let now = app.sel.clips.lead().and_then(|l| all.iter().position(|c| *c == l));
    all.get(now.map_or(0, |i| (i + 1) % all.len())).copied()
}

/// Everything else in view gives lines to snap to: the frame, guides, and the clips that aren't moving.
fn lines(app: &App, moving: &[ClipId]) -> Lines {
    let p = app.ed.project();
    let s = p.seq();
    let (fw, fh) = (s.width as f64, s.height as f64);
    let mut shares = vec![0.0, 0.5, 1.0];
    shares.extend(app.ui.viewer.guides.snaps());
    let mut l = Lines(shares.iter().map(|v| v * fw).collect(), shares.iter().map(|v| v * fh).collect());
    if let Some(c) = s.crop {
        l.0.extend([c.x, c.x + c.w / 2.0, c.x + c.w]);
        l.1.extend([c.y, c.y + c.h / 2.0, c.y + c.h]);
    }
    for track in &s.video {
        if let Some(c) = track.at(app.playhead).filter(|c| !moving.contains(&c.id) && c.source != Source::Adjustment)
            && let Some(q) = clip_quad(p, s.id, c.id, app.playhead)
        {
            let b = bounds(q.into_iter());
            l.0.extend([b[0], (b[0] + b[2]) / 2.0, b[2]]);
            l.1.extend([b[1], (b[1] + b[3]) / 2.0, b[3]]);
        }
    }
    l
}

/// How far to shift so that one of the edges meets one of the lines, and that line.
fn snap(edges: &[f64], lines: &[f64], reach: f64) -> Option<(f64, f64)> {
    let all = edges.iter().flat_map(|e| lines.iter().map(move |l| (l - e, *l)));
    all.filter(|s| s.0.abs() <= reach).min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

/// The factor near r with which `from + way * factor` meets a line.
fn snap_factor(from: f64, way: f64, r: f64, lines: &[f64], reach: f64) -> Option<(f64, f64)> {
    if way.abs() < 1.0 {
        return None;
    }
    let (shift, line) = snap(&[from + way * r], lines, reach)?;
    Some((r + shift / way, line))
}

impl Grab {
    fn new(app: &App, hit: Hit, from: P) -> Option<Grab> {
        let p = app.ed.project();
        let ids = movable(app);
        let was: Vec<Was> = ids.iter().filter_map(|id| was(p, p.active, *id, app.playhead)).collect();
        if was.is_empty() {
            return None;
        }
        let bounds = bounds(was.iter().flat_map(|w| w.quad));
        let (lines, t) = (lines(app, &ids), app.playhead);
        Some(Grab { hit, seq: p.active, t, was, from, bounds, lines, last: None, shown: Shown::default() })
    }
    fn label(&self) -> &'static str {
        match self.hit {
            Hit::Clip(_) => "Move picture",
            Hit::Corner(_) | Hit::Side(_) => "Resize picture",
            Hit::Turn => "Turn picture",
            Hit::Anchor => "Move anchor point",
            Hit::Key(_) => "Move keyframe",
        }
    }
    /// Puts the project where the mouse says; it has to be as it was when the drag began. `reach`: how near things snap,
    /// in pixels of the frame.
    fn apply(&self, p: &mut Project, to: P, m: Modifiers, reach: f64) -> Shown {
        let reach = if m.alt { -1.0 } else { reach };
        let d = sub(to, self.from);
        match self.hit {
            Hit::Clip(_) => self.shift(p, d, m, reach),
            Hit::Key(t) => self.shift_key(p, t, d, m),
            Hit::Turn => self.turn(p, to, m),
            Hit::Anchor => self.anchor(p, to, reach),
            Hit::Corner(i) if self.was.len() > 1 => self.grow_all(p, i, d, m, reach),
            Hit::Corner(i) => self.grow(p, (self.was[0].quad[i], self.was[0].quad[(i + 2) % 4]), None, d, m, reach),
            Hit::Side(i) => {
                let q = &self.was[0].quad;
                let side = |i: usize| middle(q[i % 4], q[(i + 1) % 4]);
                self.grow(p, (side(i), side(i + 2)), Some(i % 2 == 1), d, m, reach)
            }
        }
    }
    fn set(&self, p: &mut Project, w: &Was, values: &[(Prop, f64)]) {
        if let Some(c) = p.sequences.iter_mut().find(|s| s.id == self.seq).and_then(|s| s.clip_mut(w.id)) {
            for (prop, v) in values {
                c.props.set(*prop, w.at, (v * 1000.0).round() / 1000.0);
            }
        }
    }
    /// Moves a clip so that what is at `now` gets to `goal`.
    fn put(&self, p: &mut Project, w: &Was, now: P, goal: P) {
        let d = sub(goal, now);
        self.set(p, w, &[(Prop::PosX, w.pos.0 + d.0), (Prop::PosY, w.pos.1 - d.1)]);
    }
    fn shift(&self, p: &mut Project, mut d: P, m: Modifiers, reach: f64) -> Shown {
        let (mut free_x, mut free_y) = (true, true);
        if m.shift {
            (free_x, free_y) = (d.0.abs() >= d.1.abs(), d.0.abs() < d.1.abs());
            d = if free_x { (d.0, 0.0) } else { (0.0, d.1) };
        }
        let lead = &self.was[self.was.len() - 1];
        // whole pixels for the clip that leads
        d.0 = if free_x { (lead.pos.0 + d.0).round() - lead.pos.0 } else { 0.0 };
        d.1 = if free_y { lead.pos.1 - (lead.pos.1 - d.1).round() } else { 0.0 };
        let [l, t, r, b] = self.bounds;
        let x = snap(&[l + d.0, (l + r) / 2.0 + d.0, r + d.0], &self.lines.0, reach).filter(|_| free_x);
        let y = snap(&[t + d.1, (t + b) / 2.0 + d.1, b + d.1], &self.lines.1, reach).filter(|_| free_y);
        d = add(d, (x.map_or(0.0, |s| s.0), y.map_or(0.0, |s| s.0)));
        for w in &self.was {
            self.put(p, w, (0.0, 0.0), d);
        }
        let note = format!("X {:.0}   Y {:.0}", lead.pos.0 + d.0, lead.pos.1 - d.1);
        Shown { x: x.map(|s| s.1), y: y.map(|s| s.1), note }
    }
    fn shift_key(&self, p: &mut Project, t: Time, d: P, m: Modifiers) -> Shown {
        let d = match m.shift {
            true if d.0.abs() >= d.1.abs() => (d.0, 0.0),
            true => (0.0, d.1),
            false => d,
        };
        let w = &self.was[0];
        let Some(c) = p.sequence(self.seq).and_then(|s| s.clip(w.id)) else { return Shown::default() };
        let (x, y) = (c.props.at(Prop::PosX, t) + d.0, c.props.at(Prop::PosY, t) - d.1);
        let moves: Vec<(Prop, f64)> = [(Prop::PosX, x.round()), (Prop::PosY, y.round())]
            .into_iter()
            .filter(|v| c.props.animated(v.0))
            .collect();
        self.set(p, &Was { at: t, ..w.clone() }, &moves);
        Shown { note: format!("X {x:.0}   Y {y:.0}"), ..Shown::default() }
    }
    fn turn(&self, p: &mut Project, to: P, m: Modifiers) -> Shown {
        let one = self.was.len() == 1;
        let [l, t, r, b] = self.bounds;
        let pivot = if one { self.was[0].anchor } else { ((l + r) / 2.0, (t + b) / 2.0) };
        let angle = |p: P| (p.1 - pivot.1).atan2(p.0 - pivot.0).to_degrees();
        let before = if one { self.was[0].turn } else { 0.0 };
        let by = (angle(to) - angle(self.from) + 180.0).rem_euclid(360.0) - 180.0;
        let mut now = before + by;
        let step = if m.shift { 15.0 } else { 45.0 };
        let near = (now / step).round() * step;
        if m.shift || (!m.alt && (near - now).abs() < 3.0) {
            now = near;
        }
        now = (now * 10.0).round() / 10.0;
        let by = now - before;
        for w in &self.was {
            self.set(p, w, &[(Prop::Rotation, w.turn + by)]);
            self.put(p, w, w.anchor, add(pivot, turned(sub(w.anchor, pivot), by)));
        }
        Shown { note: format!("{now:.1}°"), ..Shown::default() }
    }
    fn anchor(&self, p: &mut Project, to: P, reach: f64) -> Shown {
        let w = &self.was[0];
        let (lx, ly) = w.place.from_frame(to.0, to.1);
        let share = |v: f64, size: f64| {
            let edge = snap(&[v], &[-size / 2.0, 0.0, size / 2.0], reach);
            ((v + edge.map_or(0.0, |s| s.0)) / size.max(1e-6) * 100.0).clamp(-200.0, 200.0)
        };
        let (x, y) = (share(lx, w.place.w), -share(ly, w.place.h));
        self.set(p, w, &[(Prop::AnchorX, x), (Prop::AnchorY, y)]);
        // the picture itself stays where it is
        if let Some(q) = clip_place(p, self.seq, w.id, self.t) {
            self.put(p, w, (q.x, q.y), (w.place.x, w.place.y));
        }
        Shown { note: format!("Anchor {x:.0} %   {y:.0} %"), ..Shown::default() }
    }
    fn grow_all(&self, p: &mut Project, i: usize, d: P, m: Modifiers, reach: f64) -> Shown {
        let [l, t, r, b] = self.bounds;
        let q = [(l, t), (r, t), (r, b), (l, b)];
        let pivot = if m.command { middle(q[0], q[2]) } else { q[(i + 2) % 4] };
        let (mut k, shown) = self.factor(q[i], pivot, d, reach);
        // none of them may leave its range
        for w in &self.was {
            k = k.clamp(1.0 / w.zoom, 5000.0 / w.zoom);
        }
        for w in &self.was {
            self.set(p, w, &[(Prop::Zoom, w.zoom * k)]);
            let v = sub(w.anchor, pivot);
            self.put(p, w, w.anchor, add(pivot, (v.0 * k, v.1 * k)));
        }
        Shown { note: format!("{:.1} %", k * 100.0), ..shown }
    }
    /// How much larger a corner that is dragged by d makes everything around the pivot.
    fn factor(&self, corner: P, pivot: P, d: P, reach: f64) -> (f64, Shown) {
        let v = sub(corner, pivot);
        let k = (dot(add(v, d), v) / dot(v, v).max(1e-6)).max(0.01);
        let x = snap_factor(pivot.0, v.0, k, &self.lines.0, reach);
        let y = snap_factor(pivot.1, v.1, k, &self.lines.1, reach);
        let off = |s: Option<(f64, f64)>| s.map_or(f64::MAX, |s| (s.0 - k).abs());
        match (x, y) {
            (Some(s), Some(o)) if (s.0 - o.0).abs() < 1e-3 => {
                (s.0, Shown { x: Some(s.1), y: Some(o.1), note: String::new() })
            }
            (Some(s), _) if off(x) <= off(y) => (s.0, Shown { x: Some(s.1), ..Shown::default() }),
            (_, Some(s)) => (s.0, Shown { y: Some(s.1), ..Shown::default() }),
            _ => (k, Shown::default()),
        }
    }
    /// One clip by a corner or (`side`: Some(left or right)) a side. `ends`: what is dragged and what is opposite.
    fn grow(&self, p: &mut Project, ends: (P, P), side: Option<bool>, d: P, m: Modifiers, reach: f64) -> Shown {
        let w = &self.was[0];
        if let (true, Some(_)) = (w.text, side) {
            return self.wrap(p, d);
        }
        // A picture grows around its anchor point, a blur box away from the opposite corner; Ctrl does the other.
        let around = m.command != w.hide.is_some();
        let mut pivot = if around { ends.1 } else { w.anchor };
        let v = sub(ends.0, pivot);
        if dot(v, v) < 4.0 {
            pivot = ends.1;
        }
        let even = side.is_none() && (m.shift == w.hide.is_some());
        let straight = (w.turn / 90.0).fract().abs() < 1e-6;
        let (kx, ky, mut shown) = if even {
            let (k, s) = self.factor(ends.0, pivot, d, if straight { reach } else { -1.0 });
            (k, k, s)
        } else {
            let (a, b) = (turned(sub(ends.0, pivot), -w.turn), turned(sub(add(ends.0, d), pivot), -w.turn));
            let mut shown = Shown::default();
            let upright = w.turn.rem_euclid(360.0) < 1e-6;
            let mut k = |a: f64, b: f64, on: bool, from: f64, lines: &[f64], x: bool| {
                if !on || a.abs() < 1.0 {
                    return 1.0;
                }
                let k = (b / a).max(0.01);
                match snap_factor(from, a, k, lines, reach).filter(|_| upright) {
                    Some((k, line)) => {
                        *(if x { &mut shown.x } else { &mut shown.y }) = Some(line);
                        k
                    }
                    None => k,
                }
            };
            let x = k(a.0, b.0, side != Some(false), pivot.0, &self.lines.0, true);
            let y = k(a.1, b.1, side != Some(true), pivot.1, &self.lines.1, false);
            (x, y, shown)
        };
        if let Some((bw, bh)) = w.hide {
            self.set(p, w, &[(Prop::BoxW, bw * kx), (Prop::BoxH, bh * ky)]);
        } else if even {
            self.set(p, w, &[(Prop::Zoom, w.zoom * kx)]);
        } else {
            self.set(p, w, &[(Prop::ScaleX, w.scale.0 * kx), (Prop::ScaleY, w.scale.1 * ky)]);
        }
        let Some(c) = p.sequence(self.seq).and_then(|s| s.clip(w.id)) else { return shown };
        let get = |x: Prop| c.props.at(x, w.at);
        shown.note = if w.hide.is_some() {
            let s = p.sequence(self.seq).map_or((0.0, 0.0), |s| (s.width as f64, s.height as f64));
            format!("{:.0} × {:.0}", get(Prop::BoxW) / 100.0 * s.0, get(Prop::BoxH) / 100.0 * s.1)
        } else if even {
            format!("{:.1} %", get(Prop::Zoom))
        } else {
            format!("Width {:.1} %   Height {:.1} %", get(Prop::ScaleX), get(Prop::ScaleY))
        };
        // what must not move stays exactly where it was
        if pivot != w.anchor
            && let Some(q) = clip_quad(p, self.seq, w.id, self.t)
        {
            let i = (0..4).min_by(|a, b| {
                let far = |i: usize| dot(sub(w.quad[i], pivot), sub(w.quad[i], pivot));
                far(*a).total_cmp(&far(*b))
            });
            let now = match side {
                None => q[i.unwrap_or(0)],
                Some(_) => {
                    let e = (0..4).min_by(|a, b| {
                        let far = |i: usize| {
                            let v = sub(middle(w.quad[i], w.quad[(i + 1) % 4]), pivot);
                            dot(v, v)
                        };
                        far(*a).total_cmp(&far(*b))
                    });
                    let e = e.unwrap_or(0);
                    middle(q[e], q[(e + 1) % 4])
                }
            };
            self.put(p, w, now, pivot);
        }
        shown
    }
    /// The sides of a text say where its lines break.
    fn wrap(&self, p: &mut Project, d: P) -> Shown {
        let w = &self.was[0];
        let Hit::Side(i) = self.hit else { return Shown::default() };
        let away = turned(d, -w.turn).0 * if i == 1 { 1.0 } else { -1.0 };
        let Some(s) = p.sequences.iter_mut().find(|s| s.id == self.seq) else { return Shown::default() };
        let frame = s.width as f64;
        let k = (w.zoom * w.scale.0 / 1e4).max(0.01);
        let wrap = ((w.place.w + 2.0 * away) / k / frame * 100.0).clamp(5.0, 100.0);
        if let Some(t) = s.clip_mut(w.id).and_then(Clip::text_mut) {
            t.wrap = (wrap * 10.0).round() / 10.0;
        }
        Shown { note: format!("Line width {wrap:.0} %"), ..Shown::default() }
    }
}

/// Everything the mouse does on the picture. `r` is the whole area.
pub fn interact(app: &mut App, ui: &Ui, r: &Response, view: &View) {
    let (mouse, m, pressed) = ui.input(|i| (i.pointer.latest_pos(), i.modifiers, i.pointer.primary_pressed()));
    let Some(mouse) = mouse else { return };
    if app.ui.viewer.grab.is_none() && r.contains_pointer() && !ui.input(|i| i.pointer.any_down()) {
        app.ui.viewer.over = hit(app, view, mouse);
    } else if !r.contains_pointer() {
        app.ui.viewer.over = None;
    }
    if pressed && r.contains_pointer() {
        let found = hit(app, view, mouse);
        app.ui.viewer.pressed = found;
        match found {
            Some(Hit::Clip(id)) if !m.alt => {
                if m.shift || m.command {
                    // decided when the button is let go: it may become a drag
                } else if !app.sel.clips.contains(id) {
                    select(app, id, false);
                }
            }
            _ => {}
        }
    }
    let primary = egui::PointerButton::Primary;
    if r.drag_started_by(primary)
        && let (Some(hit), Some(from)) = (app.ui.viewer.pressed, ui.input(|i| i.pointer.press_origin()))
    {
        app.pause();
        if let Hit::Clip(id) = hit
            && !app.sel.clips.contains(id)
        {
            select(app, id, m.shift || m.command);
        }
        if let Some(g) = Grab::new(app, hit, view.to_frame(from)) {
            app.ed.begin(g.label());
            app.ui.viewer.grab = Some(g);
        }
    }
    if app.drag_cancelled() {
        app.ui.viewer.grab = None;
    }
    if let Some(mut g) = app.ui.viewer.grab.take() {
        let to = view.to_frame(mouse);
        if g.last != Some((to, m)) {
            g.last = Some((to, m));
            app.ed.restart();
            g.shown = app.ed.live(|p| g.apply(p, to, m, 6.0 / view.k));
        }
        if r.dragged_by(primary) {
            app.ui.viewer.grab = Some(g);
        } else {
            app.ed.end();
        }
    }
    if r.clicked_by(primary) {
        match app.ui.viewer.pressed {
            Some(Hit::Key(t)) => {
                let to = app.sel.lead(app.ed.project()).map(|c| c.timeline_time(t));
                if let Some(t) = to {
                    app.seek(app.fps().round(t));
                }
            }
            Some(Hit::Clip(_)) if m.alt => {
                if let Some(id) = below(app, view.to_frame(mouse)) {
                    select(app, id, false);
                }
            }
            Some(Hit::Clip(id)) => select(app, id, m.shift || m.command),
            None if !m.shift && !m.command => app.sel.clear(),
            _ => {}
        }
    }
    if r.secondary_clicked()
        && let Some(Hit::Clip(id)) = hit(app, view, mouse)
        && !app.sel.clips.contains(id)
    {
        select(app, id, false);
    }
    if r.double_clicked()
        && let Some(Hit::Clip(id)) = app.ui.viewer.pressed
    {
        if app.ed.project().seq().clip(id).is_some_and(|c| c.text().is_some()) {
            super::typing::begin(app, ui.ctx(), id);
        } else {
            super::crop::begin(app, id);
        }
    }
    let shown = app.ui.viewer.grab.as_ref().map(|g| g.hit).or(app.ui.viewer.over);
    if let Some(c) = shown.and_then(|h| cursor(app, view, h)) {
        ui.ctx().set_cursor_icon(c);
    }
}

/// The arrow for a corner or a side of a box.
pub(super) fn arrow(view: &View, q: &[P; 4], h: Hit) -> CursorIcon {
    let along = |a: Pos2, b: Pos2| {
        // the arrow that fits the direction best, also for turned clips
        let angle = (b - a).angle().to_degrees().rem_euclid(180.0);
        match angle {
            a if !(22.5..157.5).contains(&a) => CursorIcon::ResizeHorizontal,
            a if a < 67.5 => CursorIcon::ResizeNwSe,
            a if a < 112.5 => CursorIcon::ResizeVertical,
            _ => CursorIcon::ResizeNeSw,
        }
    };
    let mid = view.to_screen(middle(q[0], q[2]));
    match h {
        Hit::Side(i) => along(mid, spots(view, q).sides[i]),
        Hit::Corner(i) => along(mid, view.to_screen(q[i])),
        _ => CursorIcon::Default,
    }
}

fn cursor(app: &App, view: &View, h: Hit) -> Option<CursorIcon> {
    match h {
        Hit::Corner(_) | Hit::Side(_) => group_quad(app, &movable(app)).map(|q| arrow(view, &q, h)),
        Hit::Turn => Some(if app.ui.viewer.grab.is_some() { CursorIcon::Grabbing } else { CursorIcon::Grab }),
        Hit::Anchor => Some(CursorIcon::Crosshair),
        Hit::Key(_) => Some(CursorIcon::PointingHand),
        Hit::Clip(_) => app.ui.viewer.grab.is_some().then_some(CursorIcon::Move),
    }
}

/// Arrow keys move what is selected by a pixel, with Shift by ten.
pub fn nudge(app: &mut App, ui: &Ui) {
    let mut d = (0.0, 0.0);
    ui.input_mut(|i| {
        for (m, k) in [(Modifiers::SHIFT, 10.0), (Modifiers::NONE, 1.0)] {
            for (key, x, y) in [
                (Key::ArrowLeft, -1.0, 0.0),
                (Key::ArrowRight, 1.0, 0.0),
                (Key::ArrowUp, 0.0, -1.0),
                (Key::ArrowDown, 0.0, 1.0),
            ] {
                let n = i.count_and_consume_key(m, key) as f64 * k;
                d = (d.0 + x * n, d.1 + y * n);
            }
        }
    });
    let now = ui.input(|i| i.time);
    if d != (0.0, 0.0) {
        // presses in quick succession are one step
        app.ed.begin("Nudge picture");
        app.ui.viewer.nudged = Some(now);
        let clips = if super::masks::nudge(app, d) { vec![] } else { movable(app) };
        for id in clips {
            let p = app.ed.project();
            let Some(w) = was(p, p.active, id, app.playhead) else { continue };
            let (x, y) = (w.pos.0 + d.0, w.pos.1 - d.1);
            app.ed.live(|p| {
                if let Some(c) = p.seq_mut().clip_mut(id) {
                    c.props.set(Prop::PosX, w.at, x);
                    c.props.set(Prop::PosY, w.at, y);
                }
            });
        }
    }
    if let Some(at) = app.ui.viewer.nudged {
        if now - at > 0.6 {
            app.ed.end();
            app.ui.viewer.nudged = None;
        } else {
            ui.ctx().request_repaint_after_secs(0.65);
        }
    }
}

/// Outlines, handles, the way of a moving clip, snapping lines and the values at the mouse.
pub fn draw(app: &App, p: &Painter, view: &View, t: &Theme) {
    let st = &app.ui.viewer;
    if app.transport.playing() && st.grab.is_none() || !st.handles {
        return;
    }
    let project = app.ed.project();
    let outline = |q: &[P; 4], width: f32, color: Color32| {
        let q = on_screen(view, q).to_vec();
        p.add(Shape::closed_line(q.clone(), Stroke::new(width + 1.5, Color32::from_black_alpha(70))));
        p.add(Shape::closed_line(q, Stroke::new(width, color)));
    };
    let ids = pictured(app);
    if let Some(Hit::Clip(id)) = st.over.filter(|_| st.grab.is_none() && matches!(st.mode, Mode::Move))
        && !ids.contains(&id)
        && let Some(q) = clip_quad(project, project.active, id, app.playhead)
    {
        outline(&q, 1.0, t.accent.gamma_multiply(0.75));
    }
    let open = movable(app);
    for id in &ids {
        if let Some(q) = clip_quad(project, project.active, *id, app.playhead) {
            let color = if open.contains(id) { t.accent } else { t.faint };
            outline(&q, if Some(id) == ids.last() { 1.5 } else { 1.0 }, color);
        }
    }
    let Some(q) = group_quad(app, &open).filter(|_| st.text.is_none() && super::masks::selected(app).is_none()) else {
        return;
    };
    if open.len() > 1 {
        outline(&q, 1.0, t.accent.gamma_multiply(0.6));
    }
    let lead = open[open.len() - 1];
    let clip = project.seq().clip(lead);
    if open.len() == 1
        && let Some((keys, line)) = path(app, lead)
    {
        let line: Vec<Pos2> = line.iter().map(|q| view.to_screen(*q)).collect();
        p.add(Shape::line(line.clone(), Stroke::new(3.0, Color32::from_black_alpha(80))));
        p.extend(Shape::dashed_line(&line, Stroke::new(1.5, t.warn), 5.0, 3.0));
        let now = clip.map(|c| c.source_time(app.playhead));
        for (at, q) in keys {
            let (c, r) = (view.to_screen(q), if Some(at) == now { 5.5 } else { 4.5 });
            let d = vec![c - vec2(0.0, r), c + vec2(r, 0.0), c + vec2(0.0, r), c - vec2(r, 0.0)];
            let fill = if Some(at) == now { t.warn } else { Color32::WHITE };
            p.add(Shape::convex_polygon(d, fill, Stroke::new(1.0, Color32::from_black_alpha(190))));
        }
    }
    let s = spots(view, &q);
    let line = Stroke::new(1.25, t.accent);
    let hot = |h: Hit| st.grab.as_ref().map_or(st.over == Some(h), |g| g.hit == h);
    if let Some(at) = s.turn {
        let from = s.sides[0] + (at - s.sides[0]).normalized() * 5.0;
        p.line_segment([from, at], Stroke::new(1.25, t.accent));
        p.circle(at, if hot(Hit::Turn) { 6.0 } else { 5.0 }, Color32::WHITE, line);
    }
    if open.len() == 1 && !s.small {
        let text = clip.is_some_and(|c| c.text().is_some());
        for (i, c) in s.sides.iter().enumerate().filter(|x| !text || x.0 % 2 == 1) {
            // a bar along the side
            let (a, b) = (s.corners[i], s.corners[(i + 1) % 4]);
            let way = (b - a).normalized() * if hot(Hit::Side(i)) { 9.0 } else { 7.0 };
            p.line_segment([*c - way, *c + way], Stroke::new(6.0, t.accent));
            p.line_segment([*c - way * 0.88, *c + way * 0.88], Stroke::new(3.5, Color32::WHITE));
        }
    }
    for (i, c) in s.corners.iter().enumerate() {
        let size = if hot(Hit::Corner(i)) { 10.0 } else { 8.0 };
        let rect = Rect::from_center_size(*c, vec2(size, size));
        p.rect(rect, 2.0, Color32::WHITE, line, StrokeKind::Middle);
    }
    if open.len() == 1
        && clip.is_some_and(|c| shows_anchor(app, c))
        && let Some(a) = clip_anchor(project, project.active, lead, app.playhead)
    {
        let c = view.to_screen(a);
        for (width, color) in [(3.0, Color32::from_black_alpha(130)), (1.25, Color32::WHITE)] {
            let stroke = Stroke::new(width, color);
            p.circle_stroke(c, 5.0, stroke);
            for v in [vec2(9.0, 0.0), vec2(-9.0, 0.0), vec2(0.0, 9.0), vec2(0.0, -9.0)] {
                p.line_segment([c + v * 0.55, c + v], stroke);
            }
        }
    }
    if let Some(g) = &st.grab {
        let snap = Stroke::new(1.0, Color32::from_rgb(255, 92, 170));
        let r = view.rect();
        if let Some(x) = g.shown.x {
            p.vline(view.to_screen((x, 0.0)).x, r.y_range(), snap);
        }
        if let Some(y) = g.shown.y {
            p.hline(r.x_range(), view.to_screen((0.0, y)).y, snap);
        }
        if let Some(mouse) = p.ctx().input(|i| i.pointer.latest_pos()) {
            note(p, view.area, mouse, &g.shown.note, t);
        }
    }
}

/// Values beside the mouse, kept within the area.
pub fn note(p: &Painter, area: Rect, mouse: Pos2, text: &str, t: &Theme) {
    if text.is_empty() {
        return;
    }
    let size = vec2(w::text_width(p, text, theme::small()) + 16.0, 22.0);
    let at = mouse + vec2(16.0, 18.0);
    let at = pos2(at.x.min(area.right() - size.x - 4.0), at.y.min(area.bottom() - size.y - 4.0));
    let rect = Rect::from_min_size(at, size);
    p.rect(rect, theme::RADIUS, t.popup, Stroke::new(1.0, t.line), StrokeKind::Inside);
    w::text_in(p, rect.shrink2(vec2(8.0, 0.0)), text, theme::small(), t.text, Align::Min);
}

/// Where the cursor and a selection are in a text that is being edited: rectangles as corners in the frame.
pub fn text_marks(app: &App, id: ClipId, range: (usize, usize)) -> Option<(Vec<[P; 4]>, [P; 2], P)> {
    let p = app.ed.project();
    let s = p.seq();
    let c = s.clip(id)?;
    let text = c.text()?;
    let place = clip_place(p, s.id, id, app.playhead)?;
    let frame = (s.width, s.height);
    let (at, h) = text_engine().carets(text, frame);
    let k = place.w / text_engine().measure(text, frame).0.max(1.0);
    let (kx, ky) = match place.w > 0.5 {
        true => (k, place.h / text_engine().measure(text, frame).1.max(1.0)),
        false => (c.get(Prop::Zoom, app.playhead) / 100.0, c.get(Prop::Zoom, app.playhead) / 100.0),
    };
    let put = |x: f64, y: f64| place.to_frame(x * kx, y * ky);
    let n = at.len() - 1;
    let (a, b) = (range.0.min(range.1).min(n), range.0.max(range.1).min(n));
    let mut marks: Vec<[P; 4]> = vec![];
    let mut i = a;
    while i < b {
        // one rectangle for every line
        let line = at[i].1;
        let end = (i..b).take_while(|j| at[*j].1 == line).last().unwrap_or(i) + 1;
        let right = if at[end.min(n)].1 == line { at[end.min(n)].0 } else { at[end - 1].0 + h * 0.2 };
        marks.push([put(at[i].0, line), put(right, line), put(right, line + h), put(at[i].0, line + h)]);
        i = end;
    }
    let c = at[range.1.min(n)];
    Some((marks, [put(c.0, c.1), put(c.0, c.1 + h)], (kx, ky)))
}

/// The place in a text nearest to a point of the frame.
pub fn text_place(app: &App, id: ClipId, at: P) -> Option<usize> {
    let p = app.ed.project();
    let s = p.seq();
    let text = s.clip(id)?.text()?;
    let place = clip_place(p, s.id, id, app.playhead)?;
    let (all, h) = text_engine().carets(text, (s.width, s.height));
    let size = text_engine().measure(text, (s.width, s.height));
    let (x, y) = place.from_frame(at.0, at.1);
    let (x, y) = (x * size.0 / place.w.max(1.0), y * size.1 / place.h.max(1.0));
    let far = |c: &P| ((c.1 + h / 2.0 - y).abs() / h).round() * 1e6 + (c.0 - x).abs();
    (0..all.len()).min_by(|a, b| far(&all[*a]).total_cmp(&far(&all[*b])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    /// The logo of the sample project: 800 x 800 in 1920 x 1080, so 1080 x 1080 in the middle at 100 %.
    fn logo(zoom: f64) -> (App, ClipId) {
        let mut app = testing::app(testing::sample());
        let id = app.ed.project().seq().video[1].clips[1].id;
        app.ed.edit("Zoom", |p| p.seq_mut().clip_mut(id).unwrap().props.set(Prop::Zoom, Time::ZERO, zoom));
        app.seek(Time::from_secs(24.5));
        app.sel.set_clips([id]);
        (app, id)
    }
    fn go(app: &App, hit: Hit, from: P, to: P, m: Modifiers) -> (Project, Shown) {
        let g = Grab::new(app, hit, from).unwrap();
        let mut p = (**app.ed.project()).clone();
        let shown = g.apply(&mut p, to, m, 8.0);
        (p, shown)
    }
    fn get(p: &Project, id: ClipId, x: Prop) -> f64 {
        p.seq().clip(id).unwrap().props.at(x, Time::ZERO)
    }
    const NONE: Modifiers = Modifiers::NONE;

    #[test]
    fn moving_snaps_to_the_middle_and_the_edges() {
        let (app, id) = logo(50.0);
        let hit = Hit::Clip(id);
        let (p, s) = go(&app, hit, (960.0, 540.0), (1100.4, 545.0), NONE);
        assert_eq!((get(&p, id, Prop::PosX), get(&p, id, Prop::PosY)), (140.0, 0.0));
        assert_eq!((s.x, s.y), (None, Some(540.0)));
        // its right edge meets the frame's: half of 540 from there
        let (p, s) = go(&app, hit, (960.0, 540.0), (960.0 + 685.0, 640.0), NONE);
        assert_eq!((get(&p, id, Prop::PosX), get(&p, id, Prop::PosY), s.x), (690.0, -100.0, Some(1920.0)));
        let (p, s) = go(&app, hit, (960.0, 540.0), (960.0 + 685.0, 640.0), Modifiers::ALT);
        assert_eq!((get(&p, id, Prop::PosX), s.x), (685.0, None));
        let (p, _) = go(&app, hit, (960.0, 540.0), (1100.0, 600.0), Modifiers::SHIFT);
        assert_eq!((get(&p, id, Prop::PosX), get(&p, id, Prop::PosY)), (140.0, 0.0));
    }

    #[test]
    fn corners_and_sides_grow_around_the_anchor_or_the_other_end() {
        let (app, id) = logo(50.0);
        let corner = (960.0 + 270.0, 540.0 + 270.0);
        let (p, _) = go(&app, Hit::Corner(2), corner, (corner.0 + 27.0, corner.1 + 27.0), NONE);
        assert_eq!((get(&p, id, Prop::Zoom), get(&p, id, Prop::PosX)), (55.0, 0.0));
        let (p, _) = go(&app, Hit::Corner(2), corner, (corner.0 + 54.0, corner.1 + 54.0), Modifiers::COMMAND);
        assert_eq!((get(&p, id, Prop::Zoom), get(&p, id, Prop::PosX), get(&p, id, Prop::PosY)), (55.0, 27.0, -27.0));
        let (p, _) = go(&app, Hit::Side(1), (1230.0, 540.0), (1257.0, 700.0), NONE);
        assert_eq!((get(&p, id, Prop::ScaleX), get(&p, id, Prop::ScaleY)), (110.0, 100.0));
        // the bottom corner meets the lower edge of the frame
        let (p, s) = go(&app, Hit::Corner(2), corner, (corner.0 + 265.0, corner.1 + 265.0), NONE);
        assert_eq!((get(&p, id, Prop::Zoom), s.y), (100.0, Some(1080.0)));
    }

    #[test]
    fn turning_snaps_and_the_anchor_leaves_the_picture_alone() {
        let (mut app, id) = logo(50.0);
        let (p, s) = go(&app, Hit::Turn, (960.0, 200.0), (1290.0, 205.0), NONE);
        assert_eq!((get(&p, id, Prop::Rotation), s.note.as_str()), (45.0, "45.0°"));
        app.ed.edit("Turn", |p| *p = go(&app_of(p), Hit::Turn, (960.0, 200.0), (1290.0, 205.0), NONE).0);
        let before = clip_place(app.ed.project(), app.ed.project().active, id, app.playhead).unwrap();
        let (p, _) = go(&app, Hit::Anchor, (960.0, 540.0), (1000.0, 700.0), Modifiers::ALT);
        let after = clip_place(&p, p.active, id, app.playhead).unwrap();
        assert!((before.x - after.x).abs() < 0.01 && (before.y - after.y).abs() < 0.01, "{before:?} {after:?}");
        let a = clip_anchor(&p, p.active, id, app.playhead).unwrap();
        assert!((a.0 - 1000.0).abs() < 0.1 && (a.1 - 700.0).abs() < 0.1);
    }

    fn app_of(p: &Project) -> App {
        let mut app = testing::app(p.clone());
        let id = p.seq().video[1].clips[1].id;
        app.seek(Time::from_secs(24.5));
        app.sel.set_clips([id]);
        app
    }

    #[test]
    fn several_clips_grow_as_one() {
        let (mut app, id) = logo(50.0);
        let text = app.ed.project().seq().video[2].clips[5].id;
        app.seek(Time::from_secs(26.0));
        app.sel.set_clips([text, id]);
        let q = group_quad(&app, &movable(&app)).unwrap();
        let (p, _) = go(&app, Hit::Corner(2), q[2], add(q[2], sub(q[2], q[0])), Modifiers::ALT);
        assert_eq!((get(&p, id, Prop::Zoom), get(&p, text, Prop::Zoom)), (100.0, 200.0));
        let mut now = app_of(&p);
        now.seek(app.playhead);
        now.sel.set_clips([text, id]);
        let r = group_quad(&now, &movable(&now)).unwrap();
        assert!((r[0].0 - q[0].0).abs() < 1.0 && (r[0].1 - q[0].1).abs() < 1.0);
    }
}
