//! Looking things up on a timeline.
use super::*;

/// The clips and everything linked to them, without what is on locked tracks.
pub fn linked(seq: &Sequence, ids: &[ClipId]) -> Vec<ClipId> {
    let links: HashSet<LinkId> =
        seq.clips().filter(|(_, c)| ids.contains(&c.id)).filter_map(|(_, c)| c.link).collect();
    seq.all_tracks()
        .filter(|(_, t)| !t.lock)
        .flat_map(|(_, t)| &t.clips)
        .filter(|c| ids.contains(&c.id) || c.link.is_some_and(|l| links.contains(&l)))
        .map(|c| c.id)
        .collect()
}

/// Places things snap to, sorted: the start, clip edges (not of the clips in `without`), markers,
/// the marked part and the playhead if given.
pub fn snap_points(seq: &Sequence, playhead: Option<Time>, without: &[ClipId]) -> Vec<Time> {
    let skip: HashSet<&ClipId> = without.iter().collect();
    let mut out = vec![Time::ZERO];
    for (_, c) in seq.clips().filter(|(_, c)| !skip.contains(&c.id)) {
        out.extend([c.start, c.end()]);
    }
    for m in &seq.markers {
        out.extend([m.t, m.t + m.dur]);
    }
    out.extend(seq.mark_in.into_iter().chain(seq.mark_out).chain(playhead));
    out.sort();
    out.dedup();
    out
}

/// The point nearest to `t` that is at most `reach` away; `points` must be sorted.
pub fn snap(t: Time, points: &[Time], reach: Time) -> Option<Time> {
    let i = points.partition_point(|&p| p < t);
    let near = points[i.saturating_sub(1)..points.len().min(i + 1)].iter();
    near.copied().filter(|&p| (p - t).abs() <= reach).min_by_key(|&p| (p - t).abs())
}

/// Clip edges on tracks that are switched on.
fn cuts(seq: &Sequence) -> impl Iterator<Item = Time> {
    let on = seq.all_tracks().filter(|(_, t)| t.on);
    on.flat_map(|(_, t)| &t.clips).flat_map(|c| [c.start, c.end()])
}

/// The first clip edge after `t`.
pub fn next_cut(seq: &Sequence, t: Time) -> Option<Time> {
    cuts(seq).filter(|&c| c > t).min()
}

/// The last clip edge (or the start) before `t`.
pub fn prev_cut(seq: &Sequence, t: Time) -> Option<Time> {
    cuts(seq).chain([Time::ZERO]).filter(|&c| c < t).max()
}

/// The gap of a track at `t`, if there is a clip after it.
pub fn gap_at(seq: &Sequence, track: TrackRef, t: Time) -> Option<(Time, Time)> {
    let clips = &seq.track(track)?.clips;
    let i = clips.partition_point(|c| c.start <= t);
    let end = clips.get(i)?.start;
    let start = i.checked_sub(1).map_or(Time::ZERO, |i| clips[i].end());
    (start <= t && start < end).then_some((start, end))
}

/// How far the ends of a clip can be dragged (Trim::Normal, the clip alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub start_min: Time,
    pub start_max: Time,
    pub end_min: Time,
    /// Time::MAX when nothing stops it.
    pub end_max: Time,
}

/// The limits of a clip's ends, from its file and its neighbours.
pub fn clip_limits(p: &Project, id: ClipId) -> Option<Limits> {
    let seq = p.seq();
    let (r, i) = seq.find(id)?;
    let clips = &seq.track(r)?.clips;
    let (c, fps, lens) = (&clips[i], seq.fps, Lens::new(p));
    let (mut head, mut tail) = (Time::MAX, Time::MAX);
    if let Some(len) = lens.of(c) {
        let used = c.offset + c.dur.scale(c.speed);
        let (before, after) = if c.reversed { (len - used, c.offset) } else { (c.offset, len - used) };
        head = before.max(Time::ZERO).scale(1.0 / c.speed);
        tail = after.max(Time::ZERO).scale(1.0 / c.speed);
    }
    let wall = i.checked_sub(1).map_or(Time::ZERO, |i| clips[i].end());
    let first = (c.start - head).max(wall);
    let next = clips.get(i + 1).map_or(Time::MAX, |n| n.start);
    let last = (c.end() + tail).min(next);
    let mut start_min = fps.floor(first);
    if start_min + Time(2) < first {
        start_min = fps.time(fps.frame(first) + 1);
    }
    Some(Limits {
        start_min: start_min.min(c.start),
        start_max: fps.time(fps.frame(c.end()) - 1),
        end_min: fps.time(fps.frame(c.start) + 1),
        end_max: if last >= Time::MAX { Time::MAX } else { fps.floor(last + Time(2)).max(c.end()) },
    })
}
