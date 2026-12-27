//! Masks: shapes drawn on a clip. They say which part of its picture is seen, or where its colours and effects work.
//!
//! The points of a path are shares of the picture's size, counted from the middle of the mask, so they stay as they are when
//! the mask is moved, grown or turned. "Picture pixels" are those of the sequence at a zoom of 100 %, from the picture's
//! middle, y down, before the clip is flipped: a mask stays with the content whatever is done to the clip.
use crate::{Color, Ease, Key, MaskId, Param, Prop, Props, Time};
use serde::{Deserialize, Serialize};

pub type Pt = (f64, f64);

fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}
fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}
fn mix(a: Pt, b: Pt, x: f64) -> Pt {
    (a.0 + (b.0 - a.0) * x, a.1 + (b.1 - a.1) * x)
}

/// A point of a closed path, with the handles of the curves before and after it, counted from the point. No handle = a
/// straight line begins there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f64; 6]", into = "[f64; 6]")]
pub struct MaskPoint {
    pub at: Pt,
    pub before: Pt,
    pub after: Pt,
}

impl From<[f64; 6]> for MaskPoint {
    fn from(v: [f64; 6]) -> MaskPoint {
        MaskPoint { at: (v[0], v[1]), before: (v[2], v[3]), after: (v[4], v[5]) }
    }
}
impl From<MaskPoint> for [f64; 6] {
    /// Short numbers: a hundredth of a pixel is enough.
    fn from(p: MaskPoint) -> [f64; 6] {
        [p.at.0, p.at.1, p.before.0, p.before.1, p.after.0, p.after.1].map(|v| (v * 1e6).round() / 1e6)
    }
}

impl MaskPoint {
    pub fn corner(at: Pt) -> MaskPoint {
        MaskPoint { at, ..MaskPoint::default() }
    }
    /// Both handles lie on one line, so the curve goes through without a corner.
    pub fn smooth(&self) -> bool {
        let (a, b) = (self.before, self.after);
        let (la, lb) = (a.0.hypot(a.1), b.0.hypot(b.1));
        la > 1e-9 && lb > 1e-9 && (a.0 * b.0 + a.1 * b.1) / (la * lb) < -0.9995
    }
    /// The point moved, turned or scaled by `f`.
    pub fn map(&self, f: impl Fn(Pt) -> Pt) -> MaskPoint {
        let at = f(self.at);
        MaskPoint {
            at,
            before: sub(f(add(self.at, self.before)), at),
            after: sub(f(add(self.at, self.after)), at),
        }
    }
    fn mix(&self, o: &MaskPoint, x: f64) -> MaskPoint {
        MaskPoint {
            at: mix(self.at, o.at, x),
            before: mix(self.before, o.before, x),
            after: mix(self.after, o.after, x),
        }
    }
}

/// Whether the way from a to b is a straight line.
pub fn straight(a: &MaskPoint, b: &MaskPoint) -> bool {
    a.after == (0.0, 0.0) && b.before == (0.0, 0.0)
}

/// The place at `u` (0..1) of the way from a to b.
pub fn along(a: &MaskPoint, b: &MaskPoint, u: f64) -> Pt {
    if straight(a, b) {
        return mix(a.at, b.at, u);
    }
    let (p, q) = (add(a.at, a.after), add(b.at, b.before));
    let v = 1.0 - u;
    let k = [v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u];
    let sum = |f: fn(Pt) -> f64| f(a.at) * k[0] + f(p) * k[1] + f(q) * k[2] + f(b.at) * k[3];
    (sum(|p| p.0), sum(|p| p.1))
}

/// A closed path as a polygon whose sides are about `step` long where it is curved.
pub fn polygon(points: &[MaskPoint], step: f64) -> Vec<Pt> {
    let mut out = vec![];
    for (i, a) in points.iter().enumerate() {
        let b = &points[(i + 1) % points.len()];
        out.push(a.at);
        if !straight(a, b) {
            let long = |v: Pt| v.0.hypot(v.1);
            let way = long(a.after) + long(b.before) + long(sub(add(b.at, b.before), add(a.at, a.after)));
            let n = (way / step.max(1e-9)).ceil().clamp(4.0, 64.0) as usize;
            out.extend((1..n).map(|k| along(a, b, k as f64 / n as f64)));
        }
    }
    out
}

/// Whether a point is inside of a polygon.
pub fn inside(polygon: &[Pt], p: Pt) -> bool {
    let mut turns = 0;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        let side = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
        if a.1 <= p.1 && b.1 > p.1 && side > 0.0 {
            turns += 1;
        } else if a.1 > p.1 && b.1 <= p.1 && side < 0.0 {
            turns -= 1;
        }
    }
    turns != 0
}

/// Left, top, right and bottom end of some points.
pub fn bounds(points: &[Pt]) -> [f64; 4] {
    let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    points.iter().fold(start, |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
}

/// The points of a path at one moment of the clip's source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutlineKey {
    pub t: Time,
    pub points: Vec<MaskPoint>,
    #[serde(default)]
    pub ease: Ease,
}

/// A path, or one that changes once it has keyframes (sorted by time). All of them have the same number of points.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub points: Vec<MaskPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<OutlineKey>,
}

impl Outline {
    pub fn new(points: Vec<MaskPoint>) -> Outline {
        Outline { points, keys: vec![] }
    }
    pub fn animated(&self) -> bool {
        !self.keys.is_empty()
    }
    pub fn at(&self, t: Time) -> Vec<MaskPoint> {
        let i = self.keys.partition_point(|k| k.t <= t);
        match (i.checked_sub(1).map(|i| &self.keys[i]), self.keys.get(i)) {
            (Some(a), Some(b)) => {
                let x = a.ease.apply((t - a.t).0 as f64 / (b.t - a.t).0 as f64);
                a.points.iter().zip(&b.points).map(|(p, q)| p.mix(q, x)).collect()
            }
            (Some(k), None) | (None, Some(k)) => k.points.clone(),
            (None, None) => self.points.clone(),
        }
    }
    /// Changes the path; with keyframes: the one at t (a new one if there is none).
    pub fn set(&mut self, t: Time, points: Vec<MaskPoint>) {
        if self.animated() { self.set_key(t, points) } else { self.points = points }
    }
    pub fn set_key(&mut self, t: Time, points: Vec<MaskPoint>) {
        match self.keys.binary_search_by_key(&t, |k| k.t) {
            Ok(i) => self.keys[i].points = points,
            Err(i) => {
                let ease = i.checked_sub(1).map(|i| self.keys[i].ease).unwrap_or_default();
                self.keys.insert(i, OutlineKey { t, points, ease });
            }
        }
    }
    pub fn key_at(&self, t: Time) -> Option<usize> {
        self.keys.binary_search_by_key(&t, |k| k.t).ok()
    }
    /// Without keyframes left, the path stays what it was there.
    pub fn remove_key(&mut self, i: usize) {
        let k = self.keys.remove(i);
        if self.keys.is_empty() {
            self.points = k.points;
        }
    }
    fn all(&mut self) -> impl Iterator<Item = &mut Vec<MaskPoint>> {
        [&mut self.points].into_iter().chain(self.keys.iter_mut().map(|k| &mut k.points))
    }
    /// A new point at `u` of the way after point i, in all keyframes. The path keeps its shape. Returns its number.
    pub fn insert(&mut self, i: usize, u: f64) -> usize {
        for points in self.all().filter(|p| i < p.len()) {
            let j = (i + 1) % points.len();
            let (a, b) = (points[i], points[j]);
            let mut new = MaskPoint::corner(along(&a, &b, u));
            if !straight(&a, &b) {
                let (p, q) = (add(a.at, a.after), add(b.at, b.before));
                let (l, m, r) = (mix(a.at, p, u), mix(p, q, u), mix(q, b.at, u));
                new.before = sub(mix(l, m, u), new.at);
                new.after = sub(mix(m, r, u), new.at);
                points[i].after = sub(l, a.at);
                points[j].before = sub(r, b.at);
            }
            points.insert(i + 1, new);
        }
        i + 1
    }
    /// Takes points away in all keyframes. A path keeps at least three.
    pub fn remove(&mut self, which: &[usize]) -> bool {
        let left = (0..self.points.len()).filter(|i| !which.contains(i)).count();
        if left < 3 || left == self.points.len() {
            return false;
        }
        for points in self.all() {
            let mut i = 0;
            points.retain(|_| {
                i += 1;
                !which.contains(&(i - 1))
            });
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskShape {
    Rectangle,
    Ellipse,
    Path(Outline),
}

impl MaskShape {
    pub fn name(&self) -> &'static str {
        match self {
            MaskShape::Rectangle => "Rectangle",
            MaskShape::Ellipse => "Ellipse",
            MaskShape::Path(_) => "Path",
        }
    }
}

/// What a mask does with those above it in the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskMode {
    #[default]
    Add,
    Subtract,
    /// Only what is in both.
    Intersect,
}

impl MaskMode {
    pub const ALL: [(MaskMode, &str); 3] =
        [(MaskMode::Add, "Add"), (MaskMode::Subtract, "Subtract"), (MaskMode::Intersect, "Intersect")];
}

/// On which side of the line the soft edge is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatherSide {
    #[default]
    Both,
    Inside,
    Outside,
}

impl FeatherSide {
    pub const ALL: [(FeatherSide, &str); 3] =
        [(FeatherSide::Both, "Both"), (FeatherSide::Inside, "Inside"), (FeatherSide::Outside, "Outside")];
}

/// Colours of the lines, for one mask after the other.
pub const MASK_COLORS: [Color; 6] = [
    Color::rgb(255, 196, 64),
    Color::rgb(80, 214, 176),
    Color::rgb(255, 122, 168),
    Color::rgb(140, 170, 255),
    Color::rgb(255, 146, 84),
    Color::rgb(190, 226, 90),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub id: MaskId,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub on: bool,
    /// Of its line in the viewer.
    pub color: Color,
    pub shape: MaskShape,
    #[serde(default)]
    pub mode: MaskMode,
    /// What is outside counts as inside.
    #[serde(default, skip_serializing_if = "is_false")]
    pub invert: bool,
    #[serde(default)]
    pub side: FeatherSide,
    /// Its numbers: those of Group::Mask.
    #[serde(default)]
    pub props: Props,
}

fn yes() -> bool {
    true
}
fn is_true(v: &bool) -> bool {
    *v
}
fn is_false(v: &bool) -> bool {
    !*v
}

/// The form of a mask at one moment.
#[derive(Clone, Debug, PartialEq)]
pub enum MaskForm {
    /// Roundness of the corners, 0..1.
    Rectangle(f64),
    Ellipse,
    Path(Vec<MaskPoint>),
}

/// A mask with its numbers worked out for one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskNow {
    pub id: MaskId,
    pub form: MaskForm,
    /// Its middle, as a share of the picture's size from the picture's middle, y down.
    pub center: Pt,
    /// 1.0 = as large as the picture; for a path: as it was drawn.
    pub size: Pt,
    /// Degrees, clockwise.
    pub turn: f64,
    /// Width of the soft edge in picture pixels.
    pub feather: f64,
    pub side: FeatherSide,
    /// Picture pixels it is larger than drawn.
    pub expand: f64,
    /// 0..1
    pub opacity: f64,
    pub mode: MaskMode,
    pub invert: bool,
}

impl Mask {
    pub fn new(id: MaskId, shape: MaskShape) -> Mask {
        Mask {
            id,
            name: String::new(),
            on: true,
            color: MASK_COLORS[0],
            shape,
            mode: MaskMode::Add,
            invert: false,
            side: FeatherSide::Both,
            props: Props::default(),
        }
    }
    /// A path from points in shares of the picture's size, counted from the picture's middle.
    pub fn path(id: MaskId, mut points: Vec<MaskPoint>) -> Mask {
        let [l, t, r, b] = bounds(&polygon(&points, 0.01));
        let c = ((l + r) / 2.0, (t + b) / 2.0);
        points.iter_mut().for_each(|p| p.at = sub(p.at, c));
        let mut m = Mask::new(id, MaskShape::Path(Outline::new(points)));
        m.set_center(Time::ZERO, c);
        m
    }
    pub fn outline(&self) -> Option<&Outline> {
        if let MaskShape::Path(o) = &self.shape { Some(o) } else { None }
    }
    pub fn outline_mut(&mut self) -> Option<&mut Outline> {
        if let MaskShape::Path(o) = &mut self.shape { Some(o) } else { None }
    }
    pub fn set_center(&mut self, t: Time, c: Pt) {
        self.props.set(Prop::MaskX, t, c.0 * 100.0);
        self.props.set(Prop::MaskY, t, -c.1 * 100.0);
    }
    /// How it is at a time of the clip's source.
    pub fn now(&self, t: Time) -> MaskNow {
        let get = |p| self.props.at(p, t);
        MaskNow {
            id: self.id,
            form: match &self.shape {
                MaskShape::Rectangle => MaskForm::Rectangle(get(Prop::MaskRound) / 100.0),
                MaskShape::Ellipse => MaskForm::Ellipse,
                MaskShape::Path(o) => MaskForm::Path(o.at(t)),
            },
            center: (get(Prop::MaskX) / 100.0, -get(Prop::MaskY) / 100.0),
            size: (get(Prop::MaskW) / 100.0, get(Prop::MaskH) / 100.0),
            turn: get(Prop::MaskTurn),
            feather: get(Prop::MaskFeather),
            side: self.side,
            expand: get(Prop::MaskExpand),
            opacity: get(Prop::MaskOpacity) / 100.0,
            mode: self.mode,
            invert: self.invert,
        }
    }
    /// The times of all its keyframes, in the clip's source; some may be there twice.
    pub fn key_times(&self) -> impl Iterator<Item = Time> {
        let shape = self.outline().into_iter().flat_map(|o| o.keys.iter().map(|k| k.t));
        self.props.0.values().flat_map(|p| p.keys.iter().map(|k| k.t)).chain(shape)
    }
    /// Moves its keyframes to other times of the source.
    pub fn shift_keys(&mut self, by: Time) {
        self.props.0.values_mut().flat_map(|p| &mut p.keys).for_each(|k| k.t += by);
        self.outline_mut().into_iter().flat_map(|o| &mut o.keys).for_each(|k| k.t += by);
    }
    /// Stays from now on as it is at t.
    pub fn hold(&mut self, t: Time) {
        self.props.0.values_mut().for_each(|p| *p = Param::new(p.at(t)));
        if let Some(o) = self.outline_mut() {
            *o = Outline::new(o.at(t));
        }
    }
    /// Puts in order what a file may have wrong. False if nothing is left of it.
    pub(crate) fn repair(&mut self) -> bool {
        let Some(o) = self.outline_mut() else { return true };
        let whole = |p: &[MaskPoint]| p.iter().all(|p| <[f64; 6]>::from(*p).iter().all(|v| v.is_finite()));
        let n = o.points.len();
        o.keys.retain(|k| k.points.len() == n && whole(&k.points));
        o.keys.sort_by_key(|k| k.t);
        o.keys.dedup_by_key(|k| k.t);
        n >= 3 && whole(&o.points)
    }
}

/// How far a circle's handles are from its points.
const CIRCLE: f64 = 0.552_284_75;

impl MaskNow {
    fn turned(&self, p: Pt, way: f64) -> Pt {
        let (s, c) = (self.turn * way).to_radians().sin_cos();
        (c * p.0 - s * p.1, s * p.0 + c * p.1)
    }
    /// From the mask's own coordinates (shares from its middle) to picture pixels. `size`: of the picture at 100 %.
    pub fn to_picture(&self, p: Pt, size: Pt) -> Pt {
        let q = self.turned((p.0 * self.size.0 * size.0, p.1 * self.size.1 * size.1), 1.0);
        (q.0 + self.center.0 * size.0, q.1 + self.center.1 * size.1)
    }
    pub fn from_picture(&self, p: Pt, size: Pt) -> Pt {
        let q = self.turned((p.0 - self.center.0 * size.0, p.1 - self.center.1 * size.1), -1.0);
        let part = |v: f64, of: f64| if of.abs() < 1e-9 { 0.0 } else { v / of };
        (part(q.0, self.size.0 * size.0), part(q.1, self.size.1 * size.1))
    }
    /// How far its edge really is from the drawn line, in picture pixels: a soft edge on one side moves it.
    pub fn grown(&self) -> f64 {
        match self.side {
            FeatherSide::Both => self.expand,
            FeatherSide::Inside => self.expand - self.feather / 2.0,
            FeatherSide::Outside => self.expand + self.feather / 2.0,
        }
    }
    /// Its line as a closed path in picture pixels. Rectangles and ellipses can be `grow` larger on all sides; a path
    /// stays as it is drawn. Empty when nothing is left.
    pub fn outline(&self, size: Pt, grow: f64) -> Vec<MaskPoint> {
        let c = (self.center.0 * size.0, self.center.1 * size.1);
        let half = (self.size.0 * size.0 / 2.0 + grow, self.size.1 * size.1 / 2.0 + grow);
        let place = |p: Pt| add(self.turned(p, 1.0), c);
        let (w, h) = half;
        let points: Vec<MaskPoint> = match &self.form {
            MaskForm::Path(points) => {
                return points.iter().map(|p| p.map(|q| self.to_picture(q, size))).collect();
            }
            _ if w <= 0.0 || h <= 0.0 => return vec![],
            MaskForm::Rectangle(round) if *round <= 0.0 => {
                [(-w, -h), (w, -h), (w, h), (-w, h)].map(MaskPoint::corner).to_vec()
            }
            form => {
                // grown corners stay round around the same middle
                let (rx, ry) = match form {
                    MaskForm::Rectangle(round) => {
                        let r = (round * (w - grow).min(h - grow).max(0.0) + grow).clamp(0.0, w.min(h));
                        (r, r)
                    }
                    _ => (w, h),
                };
                let mut out = vec![];
                for (x, y, first) in
                    [(1.0, -1.0, false), (1.0, 1.0, true), (-1.0, 1.0, false), (-1.0, -1.0, true)]
                {
                    // each corner: a quarter of an ellipse between its two ends, clockwise
                    let ends = [(x * w, y * (h - ry)), (x * (w - rx), y * h)];
                    let way = [(0.0, y * ry * CIRCLE), (x * rx * CIRCLE, 0.0)];
                    let (a, b) = if first { (0, 1) } else { (1, 0) };
                    out.push(MaskPoint { at: ends[a], before: (0.0, 0.0), after: way[a] });
                    out.push(MaskPoint { at: ends[b], before: way[b], after: (0.0, 0.0) });
                }
                // where two corners meet there is one point
                let mut points: Vec<MaskPoint> = vec![];
                for p in out {
                    match points.last_mut().filter(|l| (l.at.0 - p.at.0).hypot(l.at.1 - p.at.1) < 1e-6) {
                        Some(l) => l.after = p.after,
                        None => points.push(p),
                    }
                }
                let (first, last) = (points[0], points[points.len() - 1]);
                if points.len() > 4 && (first.at.0 - last.at.0).hypot(first.at.1 - last.at.1) < 1e-6 {
                    points[0].before = last.before;
                    points.pop();
                }
                points
            }
        };
        points.iter().map(|p| p.map(place)).collect()
    }
}

/// Whether masks let more than half of the picture through at a point in picture pixels, without looking at soft edges.
pub fn masks_show(masks: &[MaskNow], p: Pt, size: Pt) -> bool {
    let start = if masks.first().is_none_or(|m| m.mode != MaskMode::Add) { 1.0 } else { 0.0 };
    let all = masks.iter().fold(start, |a, m| {
        let line = m.outline(size, if matches!(m.form, MaskForm::Path(_)) { 0.0 } else { m.grown() });
        let within = inside(&polygon(&line, 4.0), p) != m.invert;
        let v = if within { m.opacity } else { 0.0 };
        match m.mode {
            MaskMode::Add => a + v - a * v,
            MaskMode::Subtract => a * (1.0 - v),
            MaskMode::Intersect => a * v,
        }
    });
    all >= 0.5
}

// ---------------------------------------------------------------- following

/// Where a mask is at a time of the clip's source, found by following what is under it.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskStep {
    pub t: Time,
    /// As MaskNow::center.
    pub center: Pt,
    /// None: it isn't to change.
    pub size: Option<Pt>,
    pub turn: Option<f64>,
    pub points: Option<Vec<MaskPoint>>,
}

/// Which of these moments are needed so that straight ways between them stay within `most` of all. `off(a, i, b)`: how far
/// moment i is from the way between a and b.
fn needed(n: usize, most: f64, off: impl Fn(usize, usize, usize) -> f64) -> Vec<usize> {
    if n < 3 {
        return (0..n).collect();
    }
    let mut keep = vec![0, n - 1];
    let mut open = vec![(0, n - 1)];
    while let Some((a, b)) = open.pop() {
        let worst = (a + 1..b).map(|i| (i, off(a, i, b))).max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, _)) = worst.filter(|w| w.1 > most) {
            keep.push(i);
            open.extend([(a, i), (i, b)]);
        }
    }
    keep.sort();
    keep
}

/// Puts a row of values into a number as keyframes, in place of those it had in that time. Keyframes that a straight way
/// between their neighbours replaces within `most` are left out.
pub fn write_keys(p: &mut Param, values: &[(Time, f64)], most: f64) {
    let (Some(first), Some(last)) = (values.first(), values.last()) else { return };
    let keep = needed(values.len(), most, |a, i, b| {
        let x = (values[i].0 - values[a].0).0 as f64 / (values[b].0 - values[a].0).0.max(1) as f64;
        (values[a].1 + (values[b].1 - values[a].1) * x - values[i].1).abs()
    });
    p.keys.retain(|k| k.t < first.0 || k.t > last.0);
    let at = p.keys.partition_point(|k| k.t < first.0);
    let new = keep.into_iter().map(|i| Key { t: values[i].0, v: values[i].1, ease: Ease::Linear });
    p.keys.splice(at..at, new);
}

impl Mask {
    /// Writes what following found as keyframes. `steps` are sorted by time; `size` is that of the picture in pixels.
    pub fn write_steps(&mut self, steps: &[MaskStep], size: Pt) {
        let (Some(first), Some(last)) = (steps.first(), steps.last()) else { return };
        let mut put = |prop: Prop, f: &dyn Fn(&MaskStep) -> Option<f64>, most: f64| {
            let values: Vec<(Time, f64)> = steps.iter().filter_map(|s| Some((s.t, f(s)?))).collect();
            if !values.is_empty() {
                write_keys(self.props.param_mut(prop), &values, most);
            }
        };
        // a quarter of a pixel can't be seen
        let (x, y) = (25.0 / size.0.max(1.0), 25.0 / size.1.max(1.0));
        put(Prop::MaskX, &|s| Some(s.center.0 * 100.0), x);
        put(Prop::MaskY, &|s| Some(-s.center.1 * 100.0), y);
        put(Prop::MaskW, &|s| s.size.map(|v| v.0 * 100.0), 0.1);
        put(Prop::MaskH, &|s| s.size.map(|v| v.1 * 100.0), 0.1);
        put(Prop::MaskTurn, &|s| s.turn, 0.1);
        let shapes: Vec<(Time, &Vec<MaskPoint>)> =
            steps.iter().filter_map(|s| Some((s.t, s.points.as_ref()?))).collect();
        let Some(o) = self.outline_mut().filter(|_| !shapes.is_empty()) else { return };
        let keep = needed(shapes.len(), 0.35, |a, i, b| {
            let x = (shapes[i].0 - shapes[a].0).0 as f64 / (shapes[b].0 - shapes[a].0).0.max(1) as f64;
            let far = |k: usize| {
                let q = mix(shapes[a].1[k].at, shapes[b].1[k].at, x);
                let d = sub(q, shapes[i].1[k].at);
                (d.0 * size.0).hypot(d.1 * size.1)
            };
            (0..shapes[i].1.len()).map(far).fold(0.0, f64::max)
        });
        o.keys.retain(|k| k.t < first.t || k.t > last.t);
        for i in keep {
            o.keys.push(OutlineKey { t: shapes[i].0, points: shapes[i].1.clone(), ease: Ease::Linear });
        }
        o.keys.sort_by_key(|k| k.t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: f64) -> Time {
        Time::from_secs(x)
    }
    fn near(a: Pt, b: Pt) -> bool {
        (a.0 - b.0).hypot(a.1 - b.1) < 1e-6
    }
    fn blob() -> Vec<MaskPoint> {
        [[0.0, -0.3, -0.1, 0.0, 0.1, 0.0], [0.3, 0.2, 0.0, -0.2, 0.0, 0.0], [-0.3, 0.2, 0.0, 0.0, 0.0, 0.0]]
            .map(MaskPoint::from)
            .to_vec()
    }

    #[test]
    fn a_path_changes_between_keyframes() {
        let mut o = Outline::new(blob());
        assert_eq!(o.at(s(5.0)), blob());
        o.set_key(s(1.0), blob());
        let moved: Vec<_> = blob().iter().map(|p| p.map(|q| (q.0 + 0.2, q.1))).collect();
        o.set(s(3.0), moved.clone());
        assert!(near(o.at(s(2.0))[1].at, (0.4, 0.2)) && near(o.at(s(2.0))[1].before, (0.0, -0.2)));
        assert_eq!((o.at(s(0.0)), o.at(s(9.0))), (blob(), moved.clone()));
        o.remove_key(0);
        o.remove_key(0);
        assert_eq!(o, Outline::new(moved));
    }

    #[test]
    fn points_come_and_go_in_all_keyframes_without_changing_the_shape() {
        let mut o = Outline::new(blob());
        o.set_key(s(1.0), blob());
        o.set_key(s(3.0), blob().iter().map(|p| p.map(|q| (q.0 * 2.0, q.1))).collect());
        let was = o.clone();
        let i = o.insert(0, 0.3);
        assert_eq!((i, o.points.len(), o.keys[1].points.len()), (1, 4, 4));
        assert_eq!(o.insert(3, 0.5), 4);
        for t in [0.0, 1.5, 3.0] {
            let (a, b) = (was.at(s(t)), o.at(s(t)));
            for k in 0..=10 {
                let u = k as f64 / 10.0;
                // the first curve was cut at 0.3
                assert!(near(along(&a[0], &a[1], 0.3 * u), along(&b[0], &b[1], u)), "{t} {u}");
                assert!(near(along(&a[0], &a[1], 0.3 + 0.7 * u), along(&b[1], &b[2], u)), "{t} {u}");
            }
            assert!(near(b[4].at, along(&a[2], &a[0], 0.5)));
        }
        assert!(o.remove(&[1, 4]));
        assert!(!o.remove(&[0]), "three points are the least");
        assert_eq!((o.points.len(), o.keys[0].points.len()), (3, 3));
    }

    #[test]
    fn outlines_in_the_picture() {
        let size = (200.0, 100.0);
        let mut m = Mask::new(MaskId(1), MaskShape::Ellipse);
        m.props.set(Prop::MaskW, s(0.0), 50.0);
        m.props.set(Prop::MaskH, s(0.0), 50.0);
        m.props.set(Prop::MaskX, s(0.0), 10.0);
        m.props.set(Prop::MaskY, s(0.0), 20.0);
        let line = m.now(s(0.0)).outline(size, 0.0);
        assert_eq!(line.len(), 4);
        assert!(line.iter().all(MaskPoint::smooth));
        // y counts up: 20 % of 100 above the middle
        for p in polygon(&line, 1.0) {
            let (x, y) = ((p.0 - 20.0) / 50.0, (p.1 + 20.0) / 25.0);
            assert!((x.hypot(y) - 1.0).abs() < 1e-3, "{p:?}");
        }
        assert_eq!(
            bounds(&polygon(&m.now(s(0.0)).outline(size, 5.0), 1.0)).map(f64::round),
            [-35.0, -50.0, 75.0, 10.0]
        );
        m.shape = MaskShape::Rectangle;
        m.props.set(Prop::MaskTurn, s(0.0), 90.0);
        assert_eq!(
            bounds(&polygon(&m.now(s(0.0)).outline(size, 0.0), 1.0)).map(f64::round),
            [-5.0, -70.0, 45.0, 30.0]
        );
        m.props.set(Prop::MaskRound, s(0.0), 50.0);
        assert_eq!(m.now(s(0.0)).outline(size, 0.0).len(), 8);
        m.props.set(Prop::MaskRound, s(0.0), 100.0);
        assert_eq!(m.now(s(0.0)).outline(size, 0.0).len(), 6);
        assert!(m.now(s(0.0)).outline(size, -30.0).is_empty());
        // there and back, also turned
        let now = m.now(s(0.0));
        assert!(near(now.from_picture(now.to_picture((0.2, -0.4), size), size), (0.2, -0.4)));
    }

    #[test]
    fn a_new_path_lies_around_its_middle() {
        let at = |x, y| MaskPoint::corner((x, y));
        let m = Mask::path(MaskId(1), vec![at(0.1, 0.1), at(0.3, 0.1), at(0.3, 0.4), at(0.1, 0.4)]);
        let now = m.now(s(0.0));
        assert!(near(now.center, (0.2, 0.25)));
        assert!(near(now.outline((100.0, 100.0), 0.0)[2].at, (30.0, 40.0)));
        let p = polygon(&now.outline((100.0, 100.0), 0.0), 1.0);
        assert!(inside(&p, (20.0, 20.0)) && !inside(&p, (5.0, 20.0)) && !inside(&p, (20.0, 45.0)));
    }

    #[test]
    fn followed_ways_need_few_keyframes() {
        let mut m = Mask::path(MaskId(1), blob());
        m.props.param_mut(Prop::MaskX).set_key(s(0.5), 7.0);
        m.props.param_mut(Prop::MaskX).set_key(s(2.0), 7.0);
        let steps: Vec<MaskStep> = (0..=60)
            .map(|i| {
                let x = i as f64 / 60.0;
                // to the right and, from the middle on, back
                let center = (0.2 * x.min(1.0 - x), 0.1 * x);
                MaskStep { t: s(1.0 + 2.0 * x), center, size: None, turn: None, points: Some(blob()) }
            })
            .collect();
        m.write_steps(&steps, (1920.0, 1080.0));
        let x = m.props.param(Prop::MaskX);
        assert_eq!(x.keys.iter().map(|k| k.t).collect::<Vec<_>>(), [s(0.5), s(1.0), s(2.0), s(3.0)]);
        assert!((x.at(s(2.0)) - 10.0).abs() < 0.02);
        assert_eq!((m.props.param(Prop::MaskY).keys.len(), m.outline().unwrap().keys.len()), (2, 2));
        assert!(m.props.is_default(Prop::MaskW));
        assert_eq!(m.key_times().count(), 8);
    }

    #[test]
    fn files_stay_small_and_whole() {
        let mut m = Mask::path(MaskId(3), blob());
        m.outline_mut().unwrap().set_key(s(1.0), blob());
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Mask>(&json).unwrap(), m);
        assert!(json.len() < 700, "{json}");
        m.outline_mut().unwrap().keys.push(OutlineKey { t: s(2.0), points: vec![], ease: Ease::Linear });
        assert!(m.repair());
        assert_eq!(m.outline().unwrap().keys.len(), 1);
        assert!(!Mask::path(MaskId(1), blob()[..2].to_vec()).repair());
    }
}
