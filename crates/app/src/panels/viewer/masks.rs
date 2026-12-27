//! Masks on the picture: drawing one with the pen, and moving, growing, turning and bending those that are there. As with
//! clips, a drag is worked out anew for every movement from how the mask was when it began.
use super::view::View;
use super::{Mode, handles};
use crate::App;
use crate::masks as work;
use crate::theme::{self, Theme, theme};
use crate::widgets::{self as w, Btn};
use egui::{
    Color32, CursorIcon, Key, Modifiers, Painter, PointerButton, Pos2, Rect, Response, Shape, Stroke,
};
use egui::{StrokeKind, Ui, Vec2, pos2, vec2};
use qedit_core::{ClipId, Color, Mask, MaskForm, MaskId, MaskNow, MaskPoint, Project, Prop, Time};
use qedit_core::{along, inside, polygon};
use qedit_render::{PictureSpace, clip_space};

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
fn pos(p: P) -> Pos2 {
    pos2(p.0 as f32, p.1 as f32)
}

/// What is under the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// Of the box around a rectangle or an ellipse: top left, top right, bottom right, bottom left.
    Corner(usize),
    /// Top, right, bottom, left.
    Side(usize),
    Turn,
    Feather,
    Point(usize),
    /// The handles of a point of a path.
    Before(usize),
    After(usize),
    /// The line from this point to the next one, and how far along it.
    Line(usize, f64),
    Inside,
    /// The line of a mask that isn't worked on.
    Other(MaskId),
}

/// The mouse and what it does.
#[derive(Default)]
pub struct Mouse {
    over: Option<Hit>,
    pressed: Option<Hit>,
    grab: Option<Grab>,
    /// Ctrl just added this point; letting the button go doesn't take it away again.
    added: bool,
    pen: Option<Pen>,
}

/// A path that is being drawn.
struct Pen {
    clip: ClipId,
    /// In shares of the picture's size, from its middle.
    points: Vec<MaskPoint>,
    bending: bool,
    /// It is closed when the button is let go.
    closing: bool,
    /// A text goes behind it when it is done.
    behind: bool,
}

/// A mask as it is at the playhead, with the way onto the screen.
struct Drawn {
    clip: ClipId,
    id: MaskId,
    /// The playhead in the clip's source.
    at: Time,
    now: MaskNow,
    space: PictureSpace,
    color: Color,
    on: bool,
}

impl Drawn {
    fn path(&self) -> Option<&[MaskPoint]> {
        if let MaskForm::Path(p) = &self.now.form { Some(p) } else { None }
    }
    /// From picture pixels to the screen.
    fn put(&self, view: &View, p: P) -> P {
        let q = view.to_screen(self.space.to_frame(p));
        (q.x as f64, q.y as f64)
    }
    /// The line on the screen.
    fn line(&self, view: &View) -> Vec<MaskPoint> {
        self.now.outline(self.space.size, 0.0).iter().map(|p| p.map(|q| self.put(view, q))).collect()
    }
    /// The corners of its box in the frame.
    fn quad(&self) -> [P; 4] {
        [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
            .map(|p| self.space.to_frame(self.now.to_picture(p, self.space.size)))
    }
    /// Where the handle for the soft edge is, and the direction in which it gets softer.
    fn feather(&self, view: &View, line: &[MaskPoint]) -> Option<(Pos2, Vec2)> {
        let from = |p: P| pos(self.put(view, p));
        let mut down = from((0.0, 1000.0)) - from((0.0, 0.0));
        let base = if self.path().is_some() {
            let far = |p: &P| pos(*p).to_vec2().dot(down);
            pos(polygon(line, 4.0).into_iter().max_by(|a, b| far(a).total_cmp(&far(b)))?)
        } else {
            let c = self.quad().map(|q| view.to_screen(q));
            down = c[3] - c[0];
            c[2] + (c[3] - c[2]) / 2.0
        };
        let down = if down.length() > 0.01 { down.normalized() } else { vec2(0.0, 1.0) };
        let away = 20.0 + (self.now.feather * self.space.zoom() * view.k) as f32 / 2.0;
        let room = view.area.shrink(7.0);
        [down, -down].into_iter().map(|d| (base + d * away, d)).find(|p| room.contains(p.0))
    }
}

/// The masks of the leading clip, if they can be seen now.
fn drawn(app: &App) -> Vec<Drawn> {
    let p = app.ed.project();
    let Some(c) = app.sel.lead(p).filter(|c| !c.masks.is_empty()) else { return vec![] };
    let Some(space) = clip_space(p, p.active, c.id, app.playhead) else { return vec![] };
    let at = c.source_time(app.playhead);
    let one = |m: &Mask| Drawn { clip: c.id, id: m.id, at, now: m.now(at), space, color: m.color, on: m.on };
    c.masks.iter().map(one).collect()
}

/// The mask with handles.
pub fn selected(app: &App) -> Option<(ClipId, MaskId)> {
    let sel = app.ui.viewer.masks.sel.filter(|_| app.ui.viewer.handles)?;
    drawn(app).iter().any(|d| (d.clip, d.id) == sel).then_some(sel)
}

fn worked_on(app: &App) -> Option<Drawn> {
    let sel = selected(app)?;
    drawn(app).into_iter().find(|d| (d.clip, d.id) == sel)
}

/// Whether it may be changed.
fn open(app: &App, clip: ClipId) -> bool {
    let s = app.ed.project().seq();
    s.find(clip).is_some_and(|(r, _)| s.track(r).is_some_and(|t| !t.lock))
}

/// The nearest place on a line: from which point, how far along, and how far away it is.
fn nearest(line: &[MaskPoint], at: Pos2) -> Option<(usize, f64, f32)> {
    const STEPS: usize = 48;
    let all = (0..line.len()).flat_map(|i| (0..=STEPS).map(move |s| (i, s as f64 / STEPS as f64)));
    let far = |(i, u): (usize, f64)| {
        let q = along(&line[i], &line[(i + 1) % line.len()], u);
        (i, u, (pos(q) - at).length())
    };
    all.map(far).min_by(|a, b| a.2.total_cmp(&b.2))
}

fn hit(app: &App, view: &View, at: Pos2) -> Option<Hit> {
    let all = drawn(app);
    let sel = selected(app);
    let near = |q: Pos2, r: f32| (q - at).length() <= r;
    let other = || {
        let mut lines = all.iter().rev().filter(|d| Some((d.clip, d.id)) != sel);
        lines.find(|d| nearest(&d.line(view), at).is_some_and(|n| n.2 <= 5.0)).map(|d| Hit::Other(d.id))
    };
    let Some(d) = all.iter().find(|d| Some((d.clip, d.id)) == sel) else { return other() };
    let line = d.line(view);
    if d.path().is_some() {
        for &i in app.ui.viewer.masks.points.iter().filter(|i| **i < line.len()) {
            let p = &line[i];
            for (h, hit) in [(p.after, Hit::After(i)), (p.before, Hit::Before(i))] {
                if h.0.hypot(h.1) > 2.0 && near(pos(add(p.at, h)), 7.0) {
                    return Some(hit);
                }
            }
        }
        let far = |i: &usize| (pos(line[*i].at) - at).length();
        if let Some(i) = (0..line.len()).min_by(|a, b| far(a).total_cmp(&far(b))).filter(|i| far(i) <= 8.0) {
            return Some(Hit::Point(i));
        }
    } else {
        let s = handles::spots(view, &d.quad());
        if s.turn.is_some_and(|c| near(c, 9.0)) {
            return Some(Hit::Turn);
        }
        if let Some(i) = (0..4).find(|i| near(s.corners[*i], 9.0)) {
            return Some(Hit::Corner(i));
        }
        if let Some(i) = (0..4).find(|i| !s.small && near(s.sides[*i], 9.0)) {
            return Some(Hit::Side(i));
        }
    }
    if d.feather(view, &line).is_some_and(|f| near(f.0, 8.0)) {
        return Some(Hit::Feather);
    }
    if let Some((i, u, far)) = nearest(&line, at).filter(|_| d.path().is_some())
        && far <= 6.0
    {
        return Some(Hit::Line(i, u));
    }
    other().or_else(|| inside(&polygon(&line, 4.0), (at.x as f64, at.y as f64)).then_some(Hit::Inside))
}

// ---------------------------------------------------------------- dragging

/// A drag that is going on: the mask when it began, and what is grabbed.
struct Grab {
    hit: Hit,
    clip: ClipId,
    id: MaskId,
    at: Time,
    was: MaskNow,
    space: PictureSpace,
    /// Where the mouse went down, in picture pixels.
    from: P,
    /// The points that move.
    points: Vec<usize>,
    /// Direction for the soft edge, in picture pixels.
    way: P,
    last: Option<(P, Modifiers)>,
    note: String,
}

impl Grab {
    fn new(app: &App, d: Drawn, hit: Hit, from: P, way: P) -> Option<Grab> {
        if !open(app, d.clip) || matches!(hit, Hit::Other(_)) {
            return None;
        }
        let n = d.path().map_or(0, <[_]>::len);
        let points = match hit {
            Hit::Line(i, _) => vec![i, (i + 1) % n.max(1)],
            _ => app.ui.viewer.masks.points.iter().copied().filter(|i| *i < n).collect(),
        };
        let Drawn { clip, id, at, now, space, .. } = d;
        Some(Grab { hit, clip, id, at, was: now, space, from, points, way, last: None, note: String::new() })
    }
    fn label(&self) -> &'static str {
        match self.hit {
            Hit::Turn => "Turn mask",
            Hit::Corner(_) | Hit::Side(_) => "Resize mask",
            Hit::Feather => "Change feather",
            Hit::Inside => "Move mask",
            _ => "Change mask",
        }
    }
    /// The mouse goes to `to`; what is said beside it.
    fn apply(&self, m: &mut Mask, to: P, k: Modifiers) -> String {
        let (was, size) = (&self.was, self.space.size);
        let centre = (was.center.0 * size.0, was.center.1 * size.1);
        let mut by = sub(to, self.from);
        if k.shift && matches!(self.hit, Hit::Inside | Hit::Point(_) | Hit::Line(..)) {
            // only across or up and down
            if by.0.abs() > by.1.abs() { by.1 = 0.0 } else { by.0 = 0.0 }
        }
        let own = |p: P| was.from_picture(p, size);
        match self.hit {
            Hit::Inside => {
                let c = add(centre, by);
                m.set_center(self.at, (c.0 / size.0, c.1 / size.1));
                format!("{:.0}, {:.0}", c.0, -c.1)
            }
            Hit::Corner(_) | Hit::Side(_) => {
                let sign = match self.hit {
                    Hit::Corner(i) => [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][i],
                    Hit::Side(i) => [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][i],
                    _ => (0.0, 0.0),
                };
                let by = turned(by, -was.turn);
                let whole = (was.size.0 * size.0, was.size.1 * size.1);
                // with Alt it grows to both sides
                let both = if k.alt { 2.0 } else { 1.0 };
                let mut now = (whole.0 + both * by.0 * sign.0, whole.1 + both * by.1 * sign.1);
                if k.shift {
                    let grown = match self.hit {
                        Hit::Side(i) if i % 2 == 0 => now.1 / whole.1,
                        Hit::Side(_) => now.0 / whole.0,
                        _ => (now.0 / whole.0 + now.1 / whole.1) / 2.0,
                    };
                    now = (whole.0 * grown, whole.1 * grown);
                }
                let now = (now.0.max(2.0), now.1.max(2.0));
                if !k.alt {
                    let shift = ((now.0 - whole.0) / 2.0 * sign.0, (now.1 - whole.1) / 2.0 * sign.1);
                    let c = add(centre, turned(shift, was.turn));
                    m.set_center(self.at, (c.0 / size.0, c.1 / size.1));
                }
                m.props.set(Prop::MaskW, self.at, now.0 / size.0 * 100.0);
                m.props.set(Prop::MaskH, self.at, now.1 / size.1 * 100.0);
                format!("{:.0} × {:.0}", now.0, now.1)
            }
            Hit::Turn => {
                let angle = |p: P| (p.1 - centre.1).atan2(p.0 - centre.0).to_degrees();
                let by = (angle(to) - angle(self.from) + 540.0).rem_euclid(360.0) - 180.0;
                let turn = was.turn + by;
                let turn = if k.shift { (turn / 15.0).round() * 15.0 } else { (turn * 10.0).round() / 10.0 };
                m.props.set(Prop::MaskTurn, self.at, turn);
                format!("{turn:.0}°")
            }
            Hit::Feather => {
                let f = (was.feather + 2.0 * dot(by, self.way)).clamp(0.0, 2000.0).round();
                m.props.set(Prop::MaskFeather, self.at, f);
                format!("Feather {f:.0} px")
            }
            Hit::Other(_) => String::new(),
            Hit::Point(i) | Hit::Before(i) | Hit::After(i) | Hit::Line(i, _) => {
                let Some(o) = m.outline_mut() else { return String::new() };
                let mut points = o.at(self.at);
                let Some(p) = points.get_mut(i) else { return String::new() };
                let free = sub(own(to), p.at);
                match self.hit {
                    // pulls the handles out of a corner
                    Hit::Point(_) if k.alt => (p.after, p.before) = (free, (-free.0, -free.1)),
                    Hit::Before(_) | Hit::After(_) => {
                        let smooth = p.smooth() && !k.alt;
                        let first = matches!(self.hit, Hit::Before(_));
                        let (one, two) =
                            if first { (&mut p.before, &mut p.after) } else { (&mut p.after, &mut p.before) };
                        if smooth {
                            // the other one keeps its length and stays opposite
                            let k = two.0.hypot(two.1) / free.0.hypot(free.1).max(1e-9);
                            *two = (-free.0 * k, -free.1 * k);
                        }
                        *one = free;
                    }
                    _ => {
                        let by = sub(own(add(self.from, by)), own(self.from));
                        for i in &self.points {
                            if let Some(p) = points.get_mut(*i) {
                                p.at = add(p.at, by);
                            }
                        }
                    }
                }
                o.set(self.at, points);
                String::new()
            }
        }
    }
}

/// Makes a round point of a corner and the other way round. `size`: of the picture in pixels.
fn toggled(points: &[MaskPoint], i: usize, size: P) -> MaskPoint {
    let p = points[i];
    if p.before != (0.0, 0.0) || p.after != (0.0, 0.0) {
        return MaskPoint::corner(p.at);
    }
    let n = points.len();
    let px = |q: P| (q.0 * size.0, q.1 * size.1);
    let (a, b, c) = (px(points[(i + n - 1) % n].at), px(p.at), px(points[(i + 1) % n].at));
    let far = |a: P, b: P| (a.0 - b.0).hypot(a.1 - b.1);
    let l = far(a, c).max(1e-6);
    let out = |k: f64| ((c.0 - a.0) / l * k / size.0, (c.1 - a.1) / l * k / size.1);
    MaskPoint { at: p.at, before: out(-far(a, b) / 3.0), after: out(far(b, c) / 3.0) }
}

/// Deletes the selected points, or the whole mask if none are or too few would be left.
fn delete(app: &mut App, d: &Drawn) {
    let points = std::mem::take(&mut app.ui.viewer.masks.points);
    let n = d.path().map_or(0, <[_]>::len);
    if !open(app, d.clip) {
        return;
    }
    if points.is_empty() || n < points.len() + 3 {
        return work::remove(app, (d.clip, d.id));
    }
    work::change(app, (d.clip, d.id), "Remove points", |m| {
        if let Some(o) = m.outline_mut() {
            o.remove(&points);
        }
    });
}

fn insert(app: &mut App, d: &Drawn, i: usize, u: f64) {
    if !open(app, d.clip) {
        return;
    }
    let mut at = i;
    work::change(app, (d.clip, d.id), "Add a point", |m| {
        if let Some(o) = m.outline_mut() {
            at = o.insert(i, u.clamp(0.02, 0.98));
        }
    });
    app.ui.viewer.masks.points = vec![at];
}

/// Everything the mouse does with masks. False: it is for the clips.
pub fn interact(app: &mut App, ui: &Ui, r: &Response, view: &View) -> bool {
    let (mouse, k, pressed, down) = ui
        .input(|i| (i.pointer.latest_pos(), i.modifiers, i.pointer.primary_pressed(), i.pointer.any_down()));
    let there = app.ui.viewer.handles && !app.transport.playing() && !drawn(app).is_empty();
    let Some(mouse) = mouse.filter(|_| there) else {
        app.ui.viewer.masks.mouse = Mouse::default();
        return false;
    };
    if app.ui.viewer.masks.mouse.grab.is_none() && (!down || pressed) {
        let mut over = r.contains_pointer().then(|| hit(app, view, mouse)).flatten();
        // the handles of a clip lie above the lines of masks that aren't worked on
        let clips =
            || matches!(handles::hit(app, view, mouse), Some(h) if !matches!(h, handles::Hit::Clip(_)));
        if selected(app).is_none() && clips() {
            over = None;
        }
        app.ui.viewer.masks.mouse.over = over;
    }
    if pressed && r.contains_pointer() {
        let found = app.ui.viewer.masks.mouse.over;
        if selected(app).is_none() && found.is_none() {
            app.ui.viewer.masks.mouse.pressed = None;
            return false;
        }
        press(app, found, k);
    }
    let st = &app.ui.viewer.masks.mouse;
    if selected(app).is_none() && st.over.is_none() && st.grab.is_none() {
        return false;
    }
    drag(app, ui, r, view, mouse, k);
    let pressed = app.ui.viewer.masks.mouse.pressed;
    if r.double_clicked()
        && let Some(d) = worked_on(app)
        && let Some(points) = d.path()
    {
        match pressed {
            Some(Hit::Point(i)) if i < points.len() && open(app, d.clip) => {
                let size = (d.now.size.0 * d.space.size.0, d.now.size.1 * d.space.size.1);
                let new = toggled(points, i, size);
                work::change(app, (d.clip, d.id), "Change point", |m| {
                    if let Some(o) = m.outline_mut() {
                        let mut points = o.at(d.at);
                        points[i] = new;
                        o.set(d.at, points);
                    }
                });
            }
            Some(Hit::Line(i, u)) => insert(app, &d, i, u),
            _ => {}
        }
    } else if r.clicked_by(PointerButton::Primary) {
        click(app, pressed, k);
    }
    let st = &app.ui.viewer.masks.mouse;
    if let Some(c) = st.grab.as_ref().map(|g| g.hit).or(st.over).and_then(|h| cursor(app, view, h)) {
        ui.ctx().set_cursor_icon(c);
    }
    true
}

/// The button goes down: selects what is there, so that it can be dragged at once.
fn press(app: &mut App, mut found: Option<Hit>, k: Modifiers) {
    app.ui.viewer.masks.mouse.added = false;
    match found {
        Some(Hit::Other(id)) => {
            if let Some(clip) = app.sel.lead(app.ed.project()).map(|c| c.id) {
                work::select(app, clip, id);
            }
        }
        Some(Hit::Line(i, u)) if k.command => {
            if let Some(d) = worked_on(app) {
                insert(app, &d, i, u);
                found = app.ui.viewer.masks.points.first().map(|i| Hit::Point(*i));
                app.ui.viewer.masks.mouse.added = true;
            }
        }
        Some(Hit::Point(i)) if !k.command => {
            let points = &mut app.ui.viewer.masks.points;
            match points.iter().position(|p| *p == i) {
                Some(at) if k.shift => drop(points.remove(at)),
                None if k.shift => points.push(i),
                None => *points = vec![i],
                Some(_) => {}
            }
        }
        _ => {}
    }
    app.ui.viewer.masks.mouse.pressed = found;
}

fn drag(app: &mut App, ui: &Ui, r: &Response, view: &View, mouse: Pos2, k: Modifiers) {
    let primary = PointerButton::Primary;
    if r.drag_started_by(primary)
        && let (Some(d), Some(from)) = (worked_on(app), ui.input(|i| i.pointer.press_origin()))
        && let Some(hit) = app.ui.viewer.masks.mouse.pressed
    {
        app.pause();
        let own = |q: Pos2| d.space.from_frame(view.to_frame(q));
        let way = d.feather(view, &d.line(view)).map_or((0.0, 1.0), |f| {
            let v = sub(own(f.0 + f.1 * 10.0), own(f.0));
            let l = v.0.hypot(v.1).max(1e-9);
            (v.0 / l, v.1 / l)
        });
        let from = own(from);
        if let Some(g) = Grab::new(app, d, hit, from, way) {
            app.ed.begin(g.label());
            app.ui.viewer.masks.mouse.grab = Some(g);
        }
    }
    if app.drag_cancelled() {
        app.ui.viewer.masks.mouse.grab = None;
    }
    if let Some(mut g) = app.ui.viewer.masks.mouse.grab.take() {
        let to = g.space.from_frame(view.to_frame(mouse));
        if g.last != Some((to, k)) {
            g.last = Some((to, k));
            app.ed.restart();
            g.note = app.ed.live(|p| mask_of(p, g.clip, g.id).map(|m| g.apply(m, to, k)).unwrap_or_default());
        }
        if r.dragged_by(primary) {
            app.ui.viewer.masks.mouse.grab = Some(g);
        } else {
            app.ed.end();
        }
    }
}

fn mask_of(p: &mut Project, clip: ClipId, id: MaskId) -> Option<&mut Mask> {
    p.seq_mut().clip_mut(clip)?.mask_mut(id)
}

fn click(app: &mut App, pressed: Option<Hit>, k: Modifiers) {
    let added = app.ui.viewer.masks.mouse.added;
    match pressed {
        None => {
            let st = &mut app.ui.viewer.masks;
            if st.points.is_empty() {
                st.sel = None;
            }
            st.points.clear();
        }
        Some(Hit::Point(i)) if k.command && !added => {
            if let Some(d) = worked_on(app) {
                app.ui.viewer.masks.points = vec![i];
                delete(app, &d);
            }
        }
        Some(Hit::Line(i, _)) => {
            let n = worked_on(app).and_then(|d| d.path().map(<[_]>::len)).unwrap_or(1);
            app.ui.viewer.masks.points = vec![i, (i + 1) % n];
        }
        Some(Hit::Inside) => app.ui.viewer.masks.points.clear(),
        _ => {}
    }
}

fn cursor(app: &App, view: &View, h: Hit) -> Option<CursorIcon> {
    match h {
        Hit::Corner(i) => Some(handles::arrow(view, &worked_on(app)?.quad(), handles::Hit::Corner(i))),
        Hit::Side(i) => Some(handles::arrow(view, &worked_on(app)?.quad(), handles::Hit::Side(i))),
        Hit::Turn if app.ui.viewer.masks.mouse.grab.is_some() => Some(CursorIcon::Grabbing),
        Hit::Turn => Some(CursorIcon::Grab),
        Hit::Feather => Some(CursorIcon::ResizeVertical),
        Hit::Point(_) | Hit::Before(_) | Hit::After(_) => Some(CursorIcon::Crosshair),
        Hit::Line(..) | Hit::Other(_) => Some(CursorIcon::PointingHand),
        Hit::Inside => Some(CursorIcon::Move),
    }
}

/// Keys for the mask that is worked on, while the picture has the keyboard.
pub fn keys(app: &mut App, ui: &Ui) {
    let Some(d) = worked_on(app) else { return };
    let gone = |i: &mut egui::InputState| {
        i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace)
    };
    if ui.input_mut(gone) {
        delete(app, &d);
    }
}

/// Moves the selected points or the mask by pixels of the frame. False if no mask is worked on.
pub fn nudge(app: &mut App, by: P) -> bool {
    let Some(d) = worked_on(app) else { return false };
    let (from, to) = (d.space.from_frame((0.0, 0.0)), d.space.from_frame(by));
    let first = app.ui.viewer.masks.points.first().copied().filter(|_| d.path().is_some());
    let hit = first.map_or(Hit::Inside, Hit::Point);
    if let Some(g) = Grab::new(app, d, hit, from, (0.0, 1.0)) {
        app.ed.live(|p| mask_of(p, g.clip, g.id).map(|m| g.apply(m, to, Modifiers::NONE)));
    }
    true
}

// ---------------------------------------------------------------- drawing one

/// Whether a mask is being drawn.
pub fn drawing(app: &App) -> bool {
    matches!(app.ui.viewer.mode, Mode::Pen(_))
}

/// Starts the pen. `behind`: a text goes behind what is drawn.
pub fn begin(app: &mut App, clip: ClipId, behind: bool) {
    app.pause();
    if !app.sel.clips.contains(clip) {
        app.sel.set_clips([clip]);
    }
    app.ui.viewer.start(Mode::Pen(clip));
    let pen = Pen { clip, points: vec![], bending: false, closing: false, behind };
    let st = &mut app.ui.viewer.masks;
    (st.sel, st.mouse) = (None, Mouse { pen: Some(pen), ..Mouse::default() });
}

pub fn cancel(app: &mut App) {
    app.ui.viewer.start(Mode::Move);
    app.ui.viewer.masks.mouse.pen = None;
}

/// Ends drawing if its clip isn't at the playhead any more.
pub fn check(app: &mut App) {
    let p = app.ed.project();
    let there = |x: &Pen| open(app, x.clip) && clip_space(p, p.active, x.clip, app.playhead).is_some();
    if drawing(app) && !app.ui.viewer.masks.mouse.pen.as_ref().is_some_and(there) {
        cancel(app);
    }
}

/// Closes the line: it is a mask from now on.
fn finish(app: &mut App) {
    let Some(pen) = app.ui.viewer.masks.mouse.pen.take_if(|p| p.points.len() >= 3) else { return };
    cancel(app);
    let mut m = Mask::path(MaskId(0), pen.points);
    // cut-out people look glued on without it
    m.props.set(Prop::MaskFeather, Time::ZERO, 4.0);
    if work::add(app, pen.clip, m).is_some() && pen.behind {
        work::make_behind(app, pen.clip);
    }
}

/// The pen on the picture. `r` is the whole area.
pub fn draw_line(app: &mut App, ui: &Ui, r: &Response, view: &View) {
    let p = app.ed.project();
    let Some(pen) = app.ui.viewer.masks.mouse.pen.as_ref() else { return };
    let Some(space) = clip_space(p, p.active, pen.clip, app.playhead) else { return };
    let (mut done, back) = ui.input_mut(|i| {
        let back = i.consume_key(Modifiers::NONE, Key::Backspace)
            || i.consume_key(Modifiers::NONE, Key::Delete)
            || i.consume_key(Modifiers::CTRL, Key::Z);
        (i.consume_key(Modifiers::NONE, Key::Enter), back)
    });
    let (mouse, pressed, down) =
        ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.primary_down()));
    if r.contains_pointer() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }
    let share = |q: Pos2| {
        let p = space.from_frame(view.to_frame(q));
        (p.0 / space.size.0, p.1 / space.size.1)
    };
    let screen = |p: P| view.to_screen(space.to_frame((p.0 * space.size.0, p.1 * space.size.1)));
    let near = |i: Option<&MaskPoint>, m: Pos2, r: f32| i.is_some_and(|p| (screen(p.at) - m).length() <= r);
    if let Some(pen) = app.ui.viewer.masks.mouse.pen.as_mut() {
        if back {
            pen.points.pop();
            pen.bending = false;
        }
        if let Some(m) = mouse.filter(|_| pressed && r.contains_pointer()) {
            if pen.points.len() >= 3 && near(pen.points.first(), m, 9.0) {
                pen.closing = true;
            } else if near(pen.points.last(), m, 3.0) {
                // the second half of a double-click
                pen.closing = pen.points.len() >= 3;
            } else {
                pen.points.push(MaskPoint::corner(share(m)));
                pen.bending = true;
            }
        } else if let Some(m) = mouse.filter(|_| down && pen.bending) {
            if let Some(p) = pen.points.last_mut() {
                let out = if (screen(p.at) - m).length() > 4.0 { sub(share(m), p.at) } else { (0.0, 0.0) };
                (p.after, p.before) = (out, (-out.0, -out.1));
            }
        } else if !down {
            pen.bending = false;
            // only now, or the clip under the mouse gets this click
            done |= pen.closing;
        }
    }
    if done {
        finish(app);
    }
}

/// The bar under the picture while drawing.
pub fn bar(app: &mut App, ui: &mut Ui) {
    let Some(pen) = &app.ui.viewer.masks.mouse.pen else { return };
    let (n, behind) = (pen.points.len(), pen.behind);
    let t = theme(ui);
    let text = match n {
        0 if behind => "Draw around whoever stands in front of the text.",
        0 => "Click around what shall stay.",
        1 | 2 => "Click for a corner, drag for a curve.",
        _ => "Click the first point to close the line.",
    };
    w::right(ui, |ui| {
        if Btn::new("Done").primary().keys("Enter").enabled(n >= 3).show(ui).clicked() {
            finish(app);
        }
        if Btn::new("Cancel").keys("Esc").show(ui).clicked() {
            cancel(app);
        }
        let room = ui.available_rect_before_wrap();
        w::text_in(ui.painter(), room, text, theme::body(), t.text, egui::Align::Min);
    });
}

// ---------------------------------------------------------------- on the screen

fn shade(p: &Painter, line: Vec<Pos2>, closed: bool, width: f32, color: Color32) {
    let draw = |line, s: Stroke| if closed { Shape::closed_line(line, s) } else { Shape::line(line, s) };
    p.add(draw(line.clone(), Stroke::new(width + 1.5, Color32::from_black_alpha(90))));
    p.add(draw(line, Stroke::new(width, color)));
}

fn knob(p: &Painter, at: Pos2, round: bool, full: bool, hot: bool, color: Color32) {
    let size = if hot { 9.5 } else { 7.5 };
    let (fill, line) = if full { (color, Color32::WHITE) } else { (Color32::WHITE, color) };
    let stroke = Stroke::new(1.25, line);
    if round {
        p.circle(at, size / 2.0, fill, stroke);
    } else {
        p.rect(Rect::from_center_size(at, vec2(size, size)), 1.5, fill, stroke, StrokeKind::Middle);
    }
}

/// A line beside another one, `by` pixels to the outside. `line` goes round clockwise if `turn` is 1.
fn beside(line: &[P], by: f64, turn: f64) -> Vec<Pos2> {
    let n = line.len();
    let normal = |a: P, b: P| {
        let (x, y) = sub(b, a);
        let l = x.hypot(y).max(1e-9);
        (y / l * turn, -x / l * turn)
    };
    let one = |i: usize| {
        let (a, b, c) = (line[(i + n - 1) % n], line[i], line[(i + 1) % n]);
        let m = add(normal(a, b), normal(b, c));
        // at a corner it is farther away, but not much
        let k = by / (dot(m, m) / 2.0).max(0.6);
        pos((b.0 + m.0 * k, b.1 + m.1 * k))
    };
    (0..n).map(one).collect()
}

/// The lines and handles of the leading clip's masks.
pub fn draw(app: &App, p: &Painter, view: &View, t: &Theme) {
    if !app.ui.viewer.handles {
        return;
    }
    let st = &app.ui.viewer.masks;
    let playing = app.transport.playing();
    let sel = selected(app);
    for d in drawn(app) {
        let color = theme::color(d.color);
        let line = d.line(view);
        let round = polygon(&line, 2.5);
        let screen: Vec<Pos2> = round.iter().map(|q| pos(*q)).collect();
        if screen.len() < 3 {
            continue;
        }
        if Some((d.clip, d.id)) != sel {
            let hot = st.mouse.over == Some(Hit::Other(d.id));
            let strong = if hot {
                1.0
            } else if d.on {
                0.75
            } else {
                0.35
            };
            if !playing {
                shade(p, screen, true, if hot { 1.75 } else { 1.0 }, color.gamma_multiply(strong));
            }
            continue;
        }
        shade(p, screen, true, 1.5, if d.on { color } else { color.gamma_multiply(0.5) });
        if playing {
            continue;
        }
        let hot = |h: Hit| st.mouse.grab.as_ref().map_or(st.mouse.over == Some(h), |g| g.hit == h);
        // where the soft edge begins and ends
        let k = d.space.zoom() * view.k;
        let (soft, grown) = (d.now.feather * k / 2.0, d.now.grown() * k);
        let corner = |i: usize| (round[i], round[(i + 1) % round.len()]);
        let area: f64 = (0..round.len()).map(corner).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
        for by in [grown - soft, grown + soft].into_iter().filter(|by| by.abs() > 1.5) {
            let mut line = beside(&round, by, area.signum());
            line.extend(line.first().copied());
            p.extend(Shape::dashed_line(&line, Stroke::new(1.0, color.gamma_multiply(0.7)), 4.0, 4.0));
        }
        if let Some((at, way)) = d.feather(view, &line) {
            let from = at - way * (20.0 + soft as f32);
            p.line_segment([from, at], Stroke::new(1.0, color.gamma_multiply(0.8)));
            let r = if hot(Hit::Feather) { 6.0 } else { 5.0 };
            p.circle(at, r, theme::mix(color, Color32::BLACK, 0.5), Stroke::new(1.5, Color32::WHITE));
        }
        if d.path().is_some() {
            for &i in st.points.iter().filter(|i| **i < line.len()) {
                let q = &line[i];
                for (h, hit) in [(q.before, Hit::Before(i)), (q.after, Hit::After(i))] {
                    if h.0.hypot(h.1) > 2.0 {
                        let end = pos(add(q.at, h));
                        shade(p, vec![pos(q.at), end], false, 1.0, Color32::WHITE);
                        knob(p, end, true, false, hot(hit), color);
                    }
                }
            }
            for (i, q) in line.iter().enumerate() {
                let round = q.before != (0.0, 0.0) || q.after != (0.0, 0.0);
                knob(p, pos(q.at), round, st.points.contains(&i), hot(Hit::Point(i)), color);
            }
        } else {
            let s = handles::spots(view, &d.quad());
            if let Some(at) = s.turn {
                p.line_segment([s.sides[0], at], Stroke::new(1.0, color));
                knob(p, at, true, false, hot(Hit::Turn), color);
            }
            if d.now.form == MaskForm::Ellipse {
                p.add(Shape::closed_line(s.corners.to_vec(), Stroke::new(1.0, color.gamma_multiply(0.35))));
            }
            for i in (0..4).filter(|_| !s.small) {
                knob(p, s.sides[i], false, false, hot(Hit::Side(i)), color);
            }
            for (i, at) in s.corners.iter().enumerate() {
                knob(p, *at, false, false, hot(Hit::Corner(i)), color);
            }
        }
    }
    let mouse = p.ctx().input(|i| i.pointer.latest_pos());
    if let (Some(g), Some(m)) = (&st.mouse.grab, mouse) {
        handles::note(p, view.area, m, &g.note, t);
    }
}

/// The line that is being drawn.
pub fn draw_pen(app: &App, p: &Painter, view: &View, t: &Theme) {
    let project = app.ed.project();
    let Some(pen) = &app.ui.viewer.masks.mouse.pen else { return };
    let Some(space) = clip_space(project, project.active, pen.clip, app.playhead) else { return };
    let put = |q: P| {
        let s = view.to_screen(space.to_frame((q.0 * space.size.0, q.1 * space.size.1)));
        (s.x as f64, s.y as f64)
    };
    let line: Vec<MaskPoint> = pen.points.iter().map(|q| q.map(put)).collect();
    let (Some(first), Some(last)) = (line.first(), line.last()) else { return };
    let mouse = p.ctx().input(|i| i.pointer.latest_pos()).filter(|m| view.area.contains(*m));
    let closing = line.len() >= 3 && mouse.is_some_and(|m| (pos(first.at) - m).length() <= 9.0);
    let steps = |a: &MaskPoint, b: &MaskPoint| {
        (0..=24).map(|s| pos(along(a, b, s as f64 / 24.0))).collect::<Vec<_>>()
    };
    let color = t.accent;
    let done: Vec<Pos2> = line.windows(2).flat_map(|q| steps(&q[0], &q[1])).collect();
    if done.len() > 1 {
        shade(p, done, false, 1.5, color);
    }
    if let Some(m) = mouse.filter(|_| !pen.bending) {
        let to = if closing { *first } else { MaskPoint::corner((m.x as f64, m.y as f64)) };
        p.extend(Shape::dashed_line(&steps(last, &to), Stroke::new(1.25, color), 5.0, 4.0));
    }
    if last.after != (0.0, 0.0) {
        let ends = [pos(add(last.at, last.before)), pos(add(last.at, last.after))];
        shade(p, ends.to_vec(), false, 1.0, Color32::WHITE);
        ends.into_iter().for_each(|e| knob(p, e, true, false, false, color));
    }
    for (i, q) in line.iter().enumerate() {
        knob(p, pos(q.at), q.after != (0.0, 0.0), i + 1 == line.len(), i == 0 && closing, color);
    }
    if closing {
        p.circle_stroke(pos(first.at), 9.0, Stroke::new(1.5, Color32::WHITE));
    }
}
