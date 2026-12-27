//! Hits: the picture jumps on a beat and settles again (zoom punch, flash, shake ...). They are ordinary keyframes, so
//! everything about them can be changed afterwards.
use super::*;

/// What happens to the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hit {
    Zoom,
    Flash,
    Shake,
    Colours,
    Blur,
    Glow,
    Glitch,
    Negative,
}

/// A number that jumps, and how far at full strength.
enum Jump {
    /// Grows by this part of itself.
    Grow(Prop, f64),
    Add(Prop, f64),
    /// A parameter of an effect, by its place; then what the others are if the clip doesn't have the effect yet.
    Effect(EffectKind, usize, f64, &'static [(usize, f64)]),
}

pub struct HitMeta {
    pub hit: Hit,
    pub name: &'static str,
    pub hint: &'static str,
    jumps: &'static [Jump],
}

/// In the order of the enum. One more kind is one more line here.
pub const HITS: &[HitMeta] = &[
    HitMeta {
        hit: Hit::Zoom,
        name: "Zoom punch",
        hint: "Jumps closer and glides back.",
        jumps: &[Jump::Grow(Prop::Zoom, 0.3)],
    },
    HitMeta {
        hit: Hit::Flash,
        name: "Flash",
        hint: "White for a moment.",
        jumps: &[Jump::Add(Prop::Exposure, 4.0), Jump::Add(Prop::Blacks, 100.0)],
    },
    HitMeta {
        hit: Hit::Shake,
        name: "Shake",
        hint: "Trembles and calms down.",
        jumps: &[Jump::Effect(EffectKind::Shake, 0, 100.0, &[(1, 200.0)])],
    },
    HitMeta {
        hit: Hit::Colours,
        name: "Colour split",
        hint: "Red and blue drift apart and meet again.",
        jumps: &[Jump::Effect(EffectKind::RgbSplit, 0, 50.0, &[])],
    },
    HitMeta {
        hit: Hit::Blur,
        name: "Zoom blur",
        hint: "Rushes towards the middle.",
        jumps: &[Jump::Effect(EffectKind::ZoomBlur, 0, 45.0, &[])],
    },
    HitMeta {
        hit: Hit::Glow,
        name: "Glow",
        hint: "Bright parts light up.",
        jumps: &[Jump::Effect(EffectKind::Glow, 0, 180.0, &[(1, 70.0), (2, 35.0)])],
    },
    HitMeta {
        hit: Hit::Glitch,
        name: "Glitch",
        hint: "A broken signal for a moment.",
        jumps: &[Jump::Effect(EffectKind::Glitch, 0, 90.0, &[(1, 150.0)])],
    },
    HitMeta {
        hit: Hit::Negative,
        name: "Negative",
        hint: "Light and dark change places for a moment.",
        jumps: &[Jump::Effect(EffectKind::Invert, 0, 100.0, &[])],
    },
];

impl Hit {
    pub fn meta(self) -> &'static HitMeta {
        &HITS[self as usize]
    }
}

/// Source times of a hit: just before, at its height, and when it is over. In a reversed clip they go backwards.
struct Span {
    before: Time,
    top: Time,
    over: Time,
}

/// A key at t that changes nothing about the curve.
fn hold(p: &mut Param, t: Time) {
    const IN: [f32; 4] = [1.0 / 3.0, 0.0, 2.0 / 3.0, 0.0];
    const OUT: [f32; 4] = [1.0 / 3.0, 1.0, 2.0 / 3.0, 1.0];
    let Err(i) = p.keys.binary_search_by_key(&t, |k| k.t) else { return };
    let v = p.at(t);
    if i == 0 || i == p.keys.len() {
        p.keys.insert(i, Key { t, v, ease: Ease::Linear });
        return;
    }
    let (a, b) = (p.keys[i - 1], p.keys[i]);
    let curve = match a.ease {
        Ease::Linear | Ease::Hold => {
            p.keys.insert(i, Key { t, v, ease: a.ease });
            return;
        }
        Ease::InOut => {
            // two curves in one: they part in the middle
            let mid = a.t + (b.t - a.t).scale(0.5);
            if mid <= a.t || mid >= b.t {
                p.keys.insert(i, Key { t, v, ease: Ease::Linear });
                return;
            }
            p.keys[i - 1].ease = Ease::In;
            p.keys.insert(i, Key { t: mid, v: (a.v + b.v) / 2.0, ease: Ease::Out });
            return hold(p, t);
        }
        Ease::In => IN,
        Ease::Out => OUT,
        Ease::Bezier(c) => c,
    };
    // de Casteljau: a piece of such a curve is one as well
    let [x1, y1, x2, y2] = curve.map(f64::from);
    let x = (t - a.t).0 as f64 / (b.t - a.t).0 as f64;
    let mix = |a: (f64, f64), b: (f64, f64), u: f64| (a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u);
    let cut = |u: f64| {
        let (p1, p2, p3) = ((x1, y1), (x2, y2), (1.0, 1.0));
        let (l1, m, r2) = (mix((0.0, 0.0), p1, u), mix(p1, p2, u), mix(p2, p3, u));
        let (l2, r1) = (mix(l1, m, u), mix(m, r2, u));
        (l1, l2, mix(l2, r1, u), r1, r2)
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..50 {
        let u = (low + high) / 2.0;
        if cut(u).2.0 < x { low = u } else { high = u }
    }
    let (l1, l2, m, r1, r2) = cut((low + high) / 2.0);
    let ease = |p: (f64, f64), q: (f64, f64), from: (f64, f64), to: (f64, f64)| {
        let (w, h) = (to.0 - from.0, to.1 - from.1);
        if w < 1e-9 || h.abs() < 1e-9 {
            return Ease::Linear;
        }
        let f = |p: (f64, f64)| [((p.0 - from.0) / w) as f32, ((p.1 - from.1) / h) as f32];
        let ([a, b], [c, d]) = (f(p), f(q));
        Ease::Bezier([a, b, c, d])
    };
    p.keys[i - 1].ease = ease(l1, l2, (0.0, 0.0), m);
    p.keys.insert(i, Key { t, v, ease: ease(r1, r2, m, (1.0, 1.0)) });
}

/// Lets a number jump to `peak` of what it is and glide back to exactly the curve it had. A hit that begins before this one
/// is over cuts it short; `near` says whether two keys are as close as the first two of a hit.
fn jump(p: &mut Param, s: &Span, near: impl Fn(Time, Time) -> bool, peak: impl Fn(f64) -> f64) {
    let forward = s.over > s.top;
    let mut over = s.over;
    let mut later: Vec<Key> =
        p.keys.iter().filter(|k| if forward { k.t > s.top } else { k.t < s.top }).copied().collect();
    if !forward {
        later.reverse();
    }
    let inside = |t: Time| if forward { t < s.over } else { t > s.over };
    if let Some(w) =
        later.windows(2).take_while(|w| inside(w[0].t)).find(|w| w[0].v != w[1].v && near(w[0].t, w[1].t))
    {
        over = w[0].t;
    }
    let top = peak(p.at(s.top));
    hold(p, s.before);
    hold(p, over);
    let (a, b) = (s.before.min(over), s.before.max(over));
    p.keys.retain(|k| k.t <= a || k.t >= b);
    let i = p.keys.partition_point(|k| k.t <= a);
    let (up, down) = if forward { (Ease::Linear, Ease::Out) } else { (Ease::In, Ease::Linear) };
    p.keys.insert(i, Key { t: s.top, v: top, ease: down });
    if let Some(k) = i.checked_sub(1) {
        p.keys[k].ease = up;
    }
}

fn hit(c: &mut Clip, fps: Fps, t: Time, kind: Hit, strength: f64, length: Time) {
    // one frame up, two where they are short: quick, but the eye still sees that it moves
    let rise = if fps.as_f64() > 45.0 { 2 } else { 1 };
    let top = fps.frame(t);
    let over = fps.frame(fps.round(t + length)).max(top + rise + 1);
    let was = c.clone();
    let at = |frame: i64| was.source_time(fps.time(frame));
    let s = Span { before: at(top - rise), top: at(top), over: at(over) };
    let most = fps.frame_dur().scale(rise as f64 + 0.5);
    let near = |a: Time, b: Time| (was.timeline_time(a) - was.timeline_time(b)).abs() <= most;
    for j in kind.meta().jumps {
        match *j {
            Jump::Grow(p, by) | Jump::Add(p, by) => {
                let grow = matches!(j, Jump::Grow(..));
                let m = p.meta();
                let peak = |v: f64| if grow { v * (1.0 + by * strength) } else { v + by * strength };
                jump(c.props.param_mut(p), &s, near, |v| peak(v).clamp(m.min, m.max));
            }
            Jump::Effect(kind, i, by, others) => {
                // one that rests at zero was made by a hit; one that people set up themselves stays as it is
                let mine =
                    |e: &Effect| e.kind == kind && e.on && e.params.get(i).is_some_and(|p| p.value == 0.0);
                let k = c.effects.iter().position(mine).unwrap_or_else(|| {
                    let mut e = Effect::new(kind);
                    e.params[i].value = 0.0;
                    for &(k, v) in others {
                        e.params[k].value = v;
                    }
                    c.effects.push(e);
                    c.effects.len() - 1
                });
                let m = &kind.meta().params[i];
                jump(&mut c.effects[k].params[i], &s, near, |v| (v + by * strength).clamp(m.min, m.max));
            }
        }
    }
}

/// The picture that is seen at t: that of the highest video track that has one. Not on a locked track.
pub fn seen_at(p: &Project, t: Time) -> Option<ClipId> {
    let seq = p.seq();
    let shown = seq.video.iter().enumerate().rev().filter(|(i, _)| seq.audible(TrackRef::video(*i)));
    let found = shown.filter_map(|(_, t0)| Some((t0, t0.at(t).filter(|c| c.on && is_picture(c))?))).next();
    found.filter(|(t, _)| !t.lock).map(|(_, c)| c.id)
}

/// Gives pictures a hit at t: those of `ids` that are there at that time. `strength` 1 = as usual; it is over after
/// `length`. Several on a clip add up. Returns how many clips got one.
pub fn add_hit(p: &mut Project, ids: &[ClipId], t: Time, kind: Hit, strength: f64, length: Time) -> usize {
    let c = cx(p);
    let fps = c.fps;
    let all = c.seq.video.iter_mut().filter(|t| !t.lock).flat_map(|t| &mut t.clips);
    let mut n = 0;
    for c in all.filter(|c| ids.contains(&c.id) && c.covers(t)) {
        hit(c, fps, t, kind, strength, length);
        n += 1;
    }
    n
}

/// Hits on beats, for these clips or, without any, for whatever is seen. `follow`: strong beats hit harder. Returns
/// how many beats got one.
pub fn add_hits(
    p: &mut Project,
    ids: Option<&[ClipId]>,
    beats: &[Beat],
    kinds: &[Hit],
    (strength, length, follow): (f64, Time, bool),
) -> usize {
    let mut n = 0;
    for b in beats {
        let seen = seen_at(p, b.t);
        let ids = ids.unwrap_or(seen.as_slice());
        let k = if follow { 0.4 + 0.6 * b.strength as f64 } else { 1.0 };
        let hits: usize = kinds.iter().map(|&h| add_hit(p, ids, b.t, h, strength * k, length)).sum();
        n += usize::from(hits > 0);
    }
    n
}
