//! Work on clips: split, delete, move, trim, speed, links, transitions.
use super::*;

/// Slowest and fastest a clip can play.
pub const MIN_SPEED: f64 = 0.01;
pub const MAX_SPEED: f64 = 100.0;

/// An end of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Start,
    End,
}

/// How a dragged edge treats the neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trim {
    /// Stops at the neighbour.
    Normal,
    /// What comes after moves along, no gap appears or is overwritten.
    Ripple,
    /// The cut moves: what one clip gains, the clip next to it loses.
    Roll,
}

pub(super) fn edge_time(c: &Clip, edge: Edge) -> Time {
    if edge == Edge::Start { c.start } else { c.end() }
}

/// Cuts clips in two at `t`: all of unlocked tracks, or only those in `only`. Each side of a linked
/// pair stays linked. Returns the right pieces.
pub fn split(p: &mut Project, t: Time, only: Option<&[ClipId]>) -> Vec<ClipId> {
    let mut c = cx(p);
    let t = c.q(t);
    let made = c.split_at(t, |clip| only.is_none_or(|ids| ids.contains(&clip.id)));
    c.tidy();
    made
}

/// Deletes clips. With `ripple` the time they took goes out too, unless other pictures use it.
pub fn delete(p: &mut Project, ids: &[ClipId], ripple: bool) {
    let mut c = cx(p);
    let mut spans: Vec<(Time, Time)> =
        c.open_clips().filter(|(_, c)| ids.contains(&c.id)).map(|(_, c)| (c.start, c.end())).collect();
    for (_, t) in c.seq.all_tracks_mut().filter(|(_, t)| !t.lock) {
        t.clips.retain(|c| !ids.contains(&c.id));
    }
    if ripple {
        spans.sort();
        let mut joined: Vec<(Time, Time)> = vec![];
        for (s, e) in spans {
            match joined.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => joined.push((s, e)),
            }
        }
        for (s, e) in joined.into_iter().rev() {
            c.close_span(s, e);
        }
    }
    c.tidy();
}

/// Takes clips off their tracks and returns them.
fn take(c: &mut Cx, ids: &[ClipId]) -> Vec<(TrackRef, Clip)> {
    let mut out = vec![];
    for (r, t) in c.seq.all_tracks_mut().filter(|(_, t)| !t.lock) {
        out.extend(t.clips.iter().filter(|c| ids.contains(&c.id)).map(|c| (r, c.clone())));
        t.clips.retain(|c| !ids.contains(&c.id));
    }
    out
}

/// Where clips go when moved by frames and by (video, audio) track numbers. Nothing goes before
/// the start or below the first track; a kind of which a target is locked stays on its tracks.
fn shifted(c: &Cx, clips: &mut [(TrackRef, Clip)], dt: Time, dtrack: (i32, i32)) {
    let Some(first) = clips.iter().map(|(_, c)| c.start).min() else { return };
    let n = c.amount(dt).max(-c.fr(first));
    let delta = |kind: TrackKind| {
        let d = if kind == TrackKind::Video { dtrack.0 } else { dtrack.1 } as i64;
        let low = clips.iter().filter(|(r, _)| r.kind == kind).map(|(r, _)| r.index as i64).min();
        let d = d.max(-low.unwrap_or(0));
        let locked = clips
            .iter()
            .filter(|(r, _)| r.kind == kind)
            .any(|(r, _)| c.locked(TrackRef { kind, index: (r.index as i64 + d) as usize }));
        if locked { 0 } else { d }
    };
    let (dv, da) = (delta(TrackKind::Video), delta(TrackKind::Audio));
    for (r, clip) in clips {
        r.index = (r.index as i64 + if r.kind == TrackKind::Video { dv } else { da }) as usize;
        c.shift_clip(clip, n);
    }
}

/// Moves clips by `dt` and by `dtrack` = (video tracks, audio tracks) numbers, upwards being
/// positive for both. With Insert what is at the new place makes room, else it is overwritten.
pub fn move_clips(p: &mut Project, ids: &[ClipId], dt: Time, dtrack: (i32, i32), mode: Place) {
    let mut c = cx(p);
    let mut moved = take(&mut c, ids);
    shifted(&c, &mut moved, dt, dtrack);
    for (r, _) in &moved {
        c.ensure_track(*r);
    }
    if mode == Place::Insert
        && let Some(s) = moved.iter().map(|(_, c)| c.start).min()
    {
        let e = moved.iter().map(|(_, c)| c.end()).max().unwrap();
        c.insert_time(s, c.fr(e) - c.fr(s));
    }
    for (r, clip) in moved {
        c.clear(r, clip.start, clip.end());
        let clips = &mut c.seq.track_mut(r).unwrap().clips;
        let i = clips.partition_point(|o| o.start < clip.start);
        clips.insert(i, clip);
    }
    c.tidy();
}

/// Copies clips to another place (as Alt-dragging does); see move_clips for dt and dtrack.
pub fn duplicate(p: &mut Project, ids: &[ClipId], dt: Time, dtrack: (i32, i32), mode: Place) -> Vec<ClipId> {
    let mut c = cx(p);
    let mut copies: Vec<(TrackRef, Clip)> =
        c.seq.clips().filter(|(_, c)| ids.contains(&c.id)).map(|(r, c)| (r, c.clone())).collect();
    for (_, clip) in &mut copies {
        clip.fill = false;
    }
    shifted(&c, &mut copies, dt, dtrack);
    c.place(copies, mode)
}

/// Links clips so that they are selected and moved together.
pub fn link(p: &mut Project, ids: &[ClipId]) {
    let mut c = cx(p);
    let l = LinkId(c.id());
    for (_, clip) in c.open_clips_mut() {
        if ids.contains(&clip.id) {
            clip.link = (ids.len() > 1).then_some(l);
        }
    }
}

/// Takes clips out of their links.
pub fn unlink(p: &mut Project, ids: &[ClipId]) {
    for (_, clip) in cx(p).open_clips_mut() {
        if ids.contains(&clip.id) {
            clip.link = None;
        }
    }
}

/// Separates the sound of videos from their picture, so each can be edited on its own.
pub fn detach_audio(p: &mut Project, ids: &[ClipId]) {
    let all: Vec<ClipId> = cx(p).linked_set(ids.iter().copied()).into_iter().collect();
    unlink(p, &all);
}

/// Switches clips on or off.
pub fn set_on(p: &mut Project, ids: &[ClipId], on: bool) {
    for (_, clip) in cx(p).open_clips_mut() {
        if ids.contains(&clip.id) {
            clip.on = on;
        }
    }
}

/// One edge of one clip that moves along with a drag.
type Moves = Vec<(ClipId, Edge)>;

impl Cx<'_> {
    /// The clip and the linked ones whose edge is at the same place.
    fn edge_group(&self, id: ClipId, edge: Edge, alone: bool) -> Vec<ClipId> {
        let Some(c) = self.clip(id) else { return vec![] };
        let t = edge_time(c, edge);
        let mut out = vec![id];
        if !alone && let Some(l) = c.link {
            out.extend(
                self.open_clips()
                    .filter(|(_, o)| o.id != id && o.link == Some(l) && edge_time(o, edge) == t)
                    .map(|(_, o)| o.id),
            );
        }
        out
    }
    /// The clip right next to this edge, touching it.
    fn neighbour(&self, id: ClipId, edge: Edge) -> Option<ClipId> {
        let (r, i) = self.seq.find(id)?;
        let clips = &self.seq.track(r)?.clips;
        let c = &clips[i];
        match edge {
            Edge::Start => clips.get(i.checked_sub(1)?).filter(|o| o.end() == c.start).map(|o| o.id),
            Edge::End => clips.get(i + 1).filter(|o| o.start == c.end()).map(|o| o.id),
        }
    }
    /// How many frames an edge may move (negative = left) within its file, keeping a frame, and,
    /// with `space`, without running into the neighbour.
    fn edge_limits(&self, id: ClipId, edge: Edge, space: bool) -> (i64, i64) {
        let Some((r, i)) = self.seq.find(id) else { return (0, 0) };
        let clips = &self.seq.track(r).unwrap().clips;
        let c = &clips[i];
        let (s, e) = (self.fr(c.start), self.fr(c.end()));
        match edge {
            Edge::Start => {
                let mut left = self.head(c);
                if space {
                    let wall = i.checked_sub(1).map_or(0, |i| self.fr(clips[i].end()));
                    left = left.min(s - wall);
                }
                (-left, e - s - 1)
            }
            Edge::End => {
                let mut right = self.tail(c);
                if space && let Some(n) = clips.get(i + 1) {
                    right = right.min(self.fr(n.start) - e);
                }
                (-(e - s - 1), right)
            }
        }
    }
    /// The frames all of these edges can move together, nearest to `want`.
    fn limit(&self, moves: &Moves, want: i64, space: impl Fn(ClipId, Edge) -> bool) -> i64 {
        let (mut lo, mut hi) = (-FAR, FAR);
        for &(id, edge) in moves {
            let (a, b) = self.edge_limits(id, edge, space(id, edge));
            (lo, hi) = (lo.max(a), hi.min(b));
        }
        want.clamp(lo.min(0), hi.max(0))
    }
    fn move_edge(&mut self, id: ClipId, edge: Edge, n: i64) {
        let Some((r, i)) = self.seq.find(id) else { return };
        let mut c = self.seq.track(r).unwrap().clips[i].clone();
        let t = self.at(self.fr(edge_time(&c, edge)) + n);
        match edge {
            Edge::Start => self.set_start(&mut c, t),
            Edge::End => self.set_end(&mut c, t),
        }
        c.fill = false;
        self.seq.track_mut(r).unwrap().clips[i] = c;
    }
}

/// Drags one end of a clip to `to`, as far as its file, its neighbours and the clips linked to it
/// (those ending or starting at the same place) allow; `alone` leaves the linked ones. With
/// Trim::Ripple the clip keeps its start and what follows moves; returns where the edge ended up
/// (for a ripple of the start: the new start of the content, counted from the old one).
pub fn trim(p: &mut Project, id: ClipId, edge: Edge, to: Time, kind: Trim, alone: bool) -> Option<Time> {
    let mut c = cx(p);
    let from = edge_time(c.clip(id)?, edge);
    let want = c.fr(to.max(Time::ZERO)) - c.fr(from);
    let group = c.edge_group(id, edge, alone);
    let mut moves: Moves = group.iter().map(|&i| (i, edge)).collect();
    if kind == Trim::Roll {
        let other = if edge == Edge::Start { Edge::End } else { Edge::Start };
        for &i in &group {
            if let Some(n) = c.neighbour(i, edge) {
                for n in c.edge_group(n, other, alone) {
                    if !moves.iter().any(|m| m.0 == n) {
                        moves.push((n, other));
                    }
                }
            }
        }
    }
    let touching: HashSet<(ClipId, Edge)> = moves
        .iter()
        .filter(|&&(i, e)| c.neighbour(i, e).is_some_and(|n| moves.iter().any(|m| m.0 == n)))
        .copied()
        .collect();
    let n = c.limit(&moves, want, |i, e| kind != Trim::Ripple && !touching.contains(&(i, e)));
    let result = c.at(c.fr(from) + n);
    if n == 0 {
        return Some(from);
    }
    if kind != Trim::Ripple {
        for &(i, e) in &moves {
            c.move_edge(i, e, n);
        }
        c.tidy();
        return Some(result);
    }
    let lead = c.clip(id)?.clone();
    let grow = if edge == Edge::End { n } else { -n };
    if grow > 0 {
        // make room after the clips, then let them into it
        let end = group.iter().filter_map(|&i| c.clip(i)).map(Clip::end).min()?;
        // what comes after moves; a linked group that reaches back before the edit stays in step by
        // staying, unless it is on a track of the trimmed clips
        let tracks: Vec<TrackRef> = group.iter().filter_map(|&i| c.seq.find(i)).map(|x| x.0).collect();
        let early: HashSet<LinkId> =
            c.open_clips().filter(|(_, o)| o.start < end).filter_map(|(_, o)| o.link).collect();
        let after = c
            .open_clips()
            .filter(|(r, o)| {
                o.start >= end && (tracks.contains(r) || !o.link.is_some_and(|l| early.contains(&l)))
            })
            .map(|(_, o)| o.id)
            .collect();
        c.push_right(after, grow, end);
        c.move_marks(c.fr(end), grow);
        for &(i, e) in &moves {
            c.move_edge(i, e, n);
            if e == Edge::Start {
                let fps = c.fps;
                if let Some(clip) = c.open_clips_mut().find(|(_, o)| o.id == i).map(|x| x.1) {
                    let (s, end) = (fps.frame(clip.start) + grow, fps.frame(clip.end()) + grow);
                    clip.start = fps.time(s);
                    clip.dur = fps.time(end) - clip.start;
                }
            }
        }
    } else {
        for &(i, e) in &moves {
            c.move_edge(i, e, n);
        }
        match edge {
            Edge::Start => c.close_span(lead.start, result),
            Edge::End => c.close_span(result, lead.end()),
        }
    }
    c.tidy();
    Some(result)
}

/// Shows a later (dt > 0) or earlier part of the file in a clip that stays where it is; `dt` is in
/// timeline time. Linked clips of files slip along unless `alone`.
pub fn slip(p: &mut Project, id: ClipId, dt: Time, alone: bool) {
    let mut c = cx(p);
    let ids = if alone { HashSet::from([id]) } else { c.linked_set([id]) };
    let mut n = c.amount(dt);
    let dur = c.fps.frame_dur();
    for (_, clip) in c.open_clips().filter(|(_, o)| ids.contains(&o.id)) {
        let Some(len) = c.lens.of(clip) else { continue };
        let rate = dur.secs() * clip.speed;
        let down = (clip.offset.secs() / rate + 1e-6).floor() as i64;
        let up = ((len - clip.offset - clip.dur.scale(clip.speed)).secs() / rate + 1e-6).floor() as i64;
        let (lo, hi) = if clip.reversed { (-up, down) } else { (-down, up) };
        n = n.clamp(lo.min(0), hi.max(0));
    }
    let lens = ids.iter().filter(|&&i| c.clip(i).is_some_and(|x| c.bounded(x))).copied();
    let bounded: HashSet<ClipId> = lens.collect();
    for (_, clip) in c.open_clips_mut() {
        if bounded.contains(&clip.id) {
            let by = Time((dur.0 as f64 * n as f64 * clip.speed).round() as i64);
            clip.offset = if clip.reversed { clip.offset - by } else { clip.offset + by }.max(Time::ZERO);
        }
    }
}

/// Moves a clip between its neighbours: they grow and shrink to fill up, so nothing else moves.
/// Linked clips slide along unless `alone`.
pub fn slide(p: &mut Project, id: ClipId, dt: Time, alone: bool) {
    let mut c = cx(p);
    if c.clip(id).is_none() {
        return;
    }
    let ids = if alone { HashSet::from([id]) } else { c.linked_set([id]) };
    let mut n = c.amount(dt);
    let mut edges: Moves = vec![];
    for &i in &ids {
        let Some((r, k)) = c.seq.find(i) else { continue };
        let clips = &c.seq.track(r).unwrap().clips;
        let clip = &clips[k];
        match c.neighbour(i, Edge::Start) {
            Some(o) if !ids.contains(&o) => edges.push((o, Edge::End)),
            Some(_) => {}
            None => {
                let wall = k.checked_sub(1).map_or(0, |k| c.fr(clips[k].end()));
                n = n.max(wall - c.fr(clip.start));
            }
        }
        match c.neighbour(i, Edge::End) {
            Some(o) if !ids.contains(&o) => edges.push((o, Edge::Start)),
            Some(_) => {}
            None => {
                if let Some(next) = clips.get(k + 1) {
                    n = n.min(c.fr(next.start) - c.fr(clip.end()));
                }
            }
        }
    }
    let n = c.limit(&edges, n, |_, _| false);
    if n == 0 {
        return;
    }
    for (i, e) in edges {
        c.move_edge(i, e, n);
    }
    c.shift(&ids, n);
    c.tidy();
}

/// Cuts away the start (or end) of the clips at `t`, up to `t`: of `only`, or of all on unlocked
/// tracks. With `ripple` the time goes out of the whole timeline. Returns where the playhead
/// belongs afterwards.
pub fn trim_to(p: &mut Project, t: Time, edge: Edge, only: Option<&[ClipId]>, ripple: bool) -> Option<Time> {
    let mut c = cx(p);
    let t = c.q(t);
    let hit: Vec<Clip> = c
        .open_clips()
        .filter(|(_, o)| o.start < t && t < o.end() && only.is_none_or(|ids| ids.contains(&o.id)))
        .map(|(_, o)| o.clone())
        .collect();
    // captions don't decide how much goes
    let main = |f: &dyn Fn(&Clip) -> bool| {
        hit.iter().filter(|c| f(c)).map(|c| edge_time(c, edge)).collect::<Vec<_>>()
    };
    let mut edges = main(&|c| c.text().is_none());
    if edges.is_empty() {
        edges = main(&|_| true);
    }
    let other = match edge {
        Edge::Start => *edges.iter().max()?,
        Edge::End => *edges.iter().min()?,
    };
    if ripple {
        match edge {
            Edge::Start => c.remove_time(other, t, true),
            Edge::End => c.remove_time(t, other, true),
        };
        c.tidy();
        return Some(if edge == Edge::Start { other } else { t });
    }
    for clip in &hit {
        let n = c.fr(t) - c.fr(edge_time(clip, edge));
        c.move_edge(clip.id, edge, n);
    }
    c.tidy();
    Some(t)
}

/// Plays clips faster or slower. The part of the file stays the same, so they get shorter or
/// longer; with `ripple` what follows moves along, else a longer clip stops at the next one.
/// Pictures and text are left alone.
pub fn set_speed(p: &mut Project, ids: &[ClipId], speed: f64, keep_pitch: bool, ripple: bool) {
    let speed = if speed.is_finite() { speed.clamp(MIN_SPEED, MAX_SPEED) } else { 1.0 };
    let mut c = cx(p);
    let mut todo: Vec<ClipId> =
        c.open_clips().filter(|(_, o)| ids.contains(&o.id) && c.bounded(o)).map(|(_, o)| o.id).collect();
    todo.sort_by_key(|&i| c.clip(i).map(|c| c.start));
    while let Some(&first) = todo.first() {
        // clips that start together (a video and its sound) change length together
        let Some(start) = c.clip(first).map(|c| c.start) else { break };
        let group: Vec<ClipId> =
            todo.iter().copied().filter(|&i| c.clip(i).is_some_and(|c| c.start == start)).collect();
        todo.retain(|i| !group.contains(i));
        let old_end = group.iter().filter_map(|&i| c.clip(i)).map(Clip::end).max().unwrap();
        let length = |c: &Cx, clip: &Clip| {
            let src = clip.dur.scale(clip.speed);
            let frames = |t: Time| t.secs() / speed / c.fps.frame_dur().secs();
            // to the nearest frame, but not past the end of the file
            let most = c.lens.of(clip).map_or(f64::MAX, |len| (frames(len - clip.offset) + 1e-3).floor());
            frames(src).round().min(most).max(1.0) as i64
        };
        let new_end =
            group.iter().filter_map(|&i| c.clip(i)).map(|x| c.fr(x.start) + length(&c, x)).max().unwrap();
        let grow = new_end - c.fr(old_end);
        if ripple && grow > 0 {
            let after = c.clips_from(old_end);
            c.push_right(after, grow, old_end);
            c.move_marks(c.fr(old_end), grow);
        }
        for &i in &group {
            let Some((r, k)) = c.seq.find(i) else { continue };
            let clips = &c.seq.track(r).unwrap().clips;
            let clip = &clips[k];
            let mut end = c.fr(clip.start) + length(&c, clip);
            if let Some(next) = clips.get(k + 1) {
                end = end.min(c.fr(next.start));
            }
            let dur = c.at(end) - clip.start;
            let len = c.lens.of(clip).unwrap_or(Time::MAX);
            let clip = &mut c.seq.track_mut(r).unwrap().clips[k];
            (clip.speed, clip.keep_pitch, clip.dur, clip.fill) = (speed, keep_pitch, dur, false);
            // a rounded up last frame must not run out of the file
            clip.offset = clip.offset.min((len - dur.scale(speed)).max(Time::ZERO));
        }
        if ripple && grow < 0 {
            let after = c.clips_from(old_end);
            let n = c.room_left(&after, -grow);
            c.shift(&after, -n);
            c.move_marks(c.fr(old_end) - n, -n);
        }
    }
    c.tidy();
}

/// Plays clips of files backwards, or forwards again.
pub fn reverse(p: &mut Project, ids: &[ClipId]) {
    let mut c = cx(p);
    let files: HashSet<ClipId> =
        c.open_clips().filter(|(_, o)| ids.contains(&o.id) && c.bounded(o)).map(|(_, o)| o.id).collect();
    for (_, clip) in c.open_clips_mut() {
        if files.contains(&clip.id) {
            clip.reversed = !clip.reversed;
        }
    }
}

/// Puts another file into clips, keeping place, length and all settings (as far as the file is
/// long enough). Sound clips are left alone if the new file has no sound.
pub fn replace_media(p: &mut Project, ids: &[ClipId], media: MediaId) {
    let Some(m) = p.media(media).cloned() else { return };
    let mut c = cx(p);
    let fps = c.fps;
    for (r, clip) in c.open_clips_mut() {
        let Source::Media { stream, .. } = clip.source else { continue };
        let fits = match r.kind {
            TrackKind::Video => m.kind != MediaKind::Audio,
            TrackKind::Audio => m.kind == MediaKind::Audio || !m.info.audio.is_empty(),
        };
        if !fits || !ids.contains(&clip.id) {
            continue;
        }
        let stream = if (stream as usize) < m.info.audio.len() { stream } else { 0 };
        clip.source = Source::Media { id: m.id, stream };
        if m.kind != MediaKind::Image && m.info.dur > Time::ZERO {
            let most = m.info.dur.scale(1.0 / clip.speed);
            if clip.dur > most {
                let frames = fps.frame(most + Time(2)).max(1);
                clip.dur = fps.time(fps.frame(clip.start) + frames) - clip.start;
            }
            clip.offset = clip.offset.min(m.info.dur - clip.dur.scale(clip.speed)).max(Time::ZERO);
        }
    }
    c.tidy();
}

/// Moves clips into a new sequence and puts that in their place: a picture clip and, if there is
/// sound, a linked sound clip. Returns the first of them.
pub fn nest(p: &mut Project, ids: &[ClipId], name: &str) -> Option<ClipId> {
    let (w, h, fps) = (p.seq().width, p.seq().height, p.seq().fps);
    let mut c = cx(p);
    let taken = take(&mut c, ids);
    let start = taken.iter().map(|(_, c)| c.start).min()?;
    let end = taken.iter().map(|(_, c)| c.end()).max()?;
    let base = |kind| taken.iter().filter(|(r, _)| r.kind == kind).map(|(r, _)| r.index).min();
    let (v, a) = (base(TrackKind::Video), base(TrackKind::Audio));
    let count = |kind, base: Option<usize>| {
        let top = taken.iter().filter(|(r, _)| r.kind == kind).map(|(r, _)| r.index).max();
        base.map_or(1, |b| top.unwrap_or(b) - b + 1)
    };
    let (nv, na) = (count(TrackKind::Video, v), count(TrackKind::Audio, a));
    let inner = p.add_sequence(name, w, h, fps, nv, na);
    let n = fps.frame(start);
    let at = p.sequences.len() - 1;
    for (r, mut clip) in taken {
        let index = r.index - if r.kind == TrackKind::Video { v } else { a }.unwrap_or(0);
        let (s, e) = (fps.frame(clip.start) - n, fps.frame(clip.end()) - n);
        clip.start = fps.time(s);
        clip.dur = fps.time(e) - clip.start;
        let seq = &mut p.sequences[at];
        seq.tracks_mut(r.kind)[index].clips.push(clip);
    }
    p.sequences[at].fps_open = false;
    let mut c = cx(p);
    c.sort();
    let dur = c.at(c.fr(end) - c.fr(start));
    let link = (v.is_some() && a.is_some()).then(|| LinkId(c.id()));
    let mut new = vec![];
    for (kind, base) in [(TrackKind::Video, v), (TrackKind::Audio, a)] {
        let Some(base) = base else { continue };
        let free = (base..).find(|&index| {
            c.seq
                .track(TrackRef { kind, index })
                .is_none_or(|t| !t.lock && t.clips.iter().all(|o| o.end() <= start || o.start >= end))
        })?;
        let mut clip = Clip::new(ClipId(0), Source::Sequence { id: inner }, start, dur);
        clip.link = link;
        new.push((TrackRef { kind, index: free }, clip));
    }
    c.place(new, Place::Overwrite).first().copied()
}

/// Puts the clips of a nested sequence back in place of the clip that shows it (and of the ones
/// linked to it). Only for clips at normal speed. Returns the new clips.
pub fn unnest(p: &mut Project, id: ClipId) -> Vec<ClipId> {
    let Some(clip) = p.seq().clip(id).cloned() else { return vec![] };
    let Source::Sequence { id: inner } = clip.source else { return vec![] };
    let Some(inner) = p.sequence(inner).cloned() else { return vec![] };
    let mut c = cx(p);
    if clip.speed != 1.0 || clip.reversed || c.clip(id).is_none() {
        return vec![];
    }
    let shells: Vec<ClipId> = c
        .linked_set([id])
        .into_iter()
        .filter(|&i| c.clip(i).is_some_and(|o| o.source == clip.source))
        .collect();
    let taken = take(&mut c, &shells);
    let (from, to) = (clip.offset, clip.offset + clip.dur);
    let mut new = vec![];
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let Some(base) = taken.iter().find(|(r, _)| r.kind == kind).map(|(r, _)| r.index) else { continue };
        let mut next = base;
        for track in inner.tracks(kind) {
            let inside: Vec<Clip> =
                track.clips.iter().filter(|o| o.start < to && o.end() > from).cloned().collect();
            if inside.is_empty() {
                continue;
            }
            let index = (next..)
                .find(|&index| {
                    c.seq.track(TrackRef { kind, index }).is_none_or(|t| {
                        !t.lock && t.clips.iter().all(|o| o.end() <= clip.start || o.start >= clip.end())
                    })
                })
                .unwrap();
            next = index + 1;
            for mut o in inside {
                if o.start < from {
                    c.set_start(&mut o, from);
                }
                if o.end() > to {
                    c.set_end(&mut o, to);
                }
                o.start = o.start - from + clip.start;
                new.push((TrackRef { kind, index }, o));
            }
        }
    }
    c.place(new, Place::Overwrite)
}

/// Holds the picture of a video clip still for `dur`: the clip is cut at `t`, everything after
/// moves back, and `image` (a picture of that frame) goes in with the clip's look.
pub fn freeze(p: &mut Project, id: ClipId, t: Time, image: MediaId, dur: Time) -> Option<ClipId> {
    let mut c = cx(p);
    let (r, _) = c.seq.find(id)?;
    let clip = c.clip(id)?.clone();
    let t = c.q(t);
    if r.kind != TrackKind::Video || t < clip.start || t >= clip.end() {
        return None;
    }
    let n = c.fr(dur).max(1);
    let mut still = clip.clone();
    let src = clip.source_time(t);
    for param in still.props.0.values_mut() {
        *param = Param::new(param.at(src));
    }
    still.source = Source::Media { id: image, stream: 0 };
    still.start = t;
    still.dur = c.at(c.fr(t) + n) - t;
    still.offset = Time::ZERO;
    (still.speed, still.reversed, still.link, still.fill) = (1.0, false, None, false);
    (still.fade_in, still.fade_out, still.trans_in, still.trans_out) = (Time::ZERO, Time::ZERO, None, None);
    c.insert_time(t, n);
    c.place(vec![(r, still)], Place::Overwrite).first().copied()
}

fn transition(c: &Cx, clip: &Clip, before: Option<&Clip>, kind: TransitionKind, dur: Time) -> Transition {
    let mut most = clip.dur;
    if let Some(b) = before {
        most = most.min(b.dur);
    }
    Transition { kind, dur: c.q(dur).max(c.fps.frame_dur()).min(most), ease: Ease::InOut }
}

impl Cx<'_> {
    /// Gives clips a transition at their start (or end); sound always cross-fades.
    fn transition_on(&mut self, ids: &HashSet<ClipId>, edge: Edge, kind: TransitionKind, dur: Time) -> usize {
        let mut made = vec![];
        for (r, t) in self.seq.all_tracks().filter(|(_, t)| !t.lock) {
            for (i, clip) in t.clips.iter().enumerate().filter(|(_, c)| ids.contains(&c.id)) {
                let before = i.checked_sub(1).map(|i| &t.clips[i]).filter(|b| b.end() == clip.start);
                let kind = if r.kind == TrackKind::Audio { TransitionKind::Dissolve } else { kind };
                let before = before.filter(|_| edge == Edge::Start);
                made.push((clip.id, transition(self, clip, before, kind, dur)));
            }
        }
        for (_, clip) in self.open_clips_mut() {
            if let Some((_, t)) = made.iter().find(|m| m.0 == clip.id) {
                let slot = if edge == Edge::Start { &mut clip.trans_in } else { &mut clip.trans_out };
                *slot = Some(*t);
            }
        }
        made.len()
    }
}

/// Gives these clips, and the sound linked to them, a transition at their start: over the clip
/// before where one touches, else from nothing. Returns how many clips got one.
pub fn add_transition(p: &mut Project, ids: &[ClipId], kind: TransitionKind, dur: Time) -> usize {
    let mut c = cx(p);
    let ids = c.linked_set(ids.iter().copied());
    c.transition_on(&ids, Edge::Start, kind, dur)
}

/// Adds a transition at the cut (or clip end) nearest to `t`, on the given track or on any.
/// Linked sound cross-fades along.
pub fn add_transition_at(
    p: &mut Project,
    t: Time,
    track: Option<TrackRef>,
    kind: TransitionKind,
    dur: Time,
) -> usize {
    let mut c = cx(p);
    // nearest first; at the same place a clip that starts beats one that ends, video beats audio
    let best = c
        .open_clips()
        .filter(|(r, _)| track.is_none_or(|x| x == *r))
        .flat_map(|(r, clip)| {
            [(clip, Edge::Start), (clip, Edge::End)]
                .map(|(clip, e)| (((edge_time(clip, e) - t).abs(), e == Edge::End, r), clip.id, e))
        })
        .min_by_key(|x| x.0);
    let Some((_, id, edge)) = best else { return 0 };
    let ids = c.linked_set([id]);
    c.transition_on(&ids, edge, kind, dur)
}

/// Takes the transitions off these clips and the sound linked to them.
pub fn remove_transitions(p: &mut Project, ids: &[ClipId]) {
    let mut c = cx(p);
    let ids = c.linked_set(ids.iter().copied());
    for (_, clip) in c.open_clips_mut() {
        if ids.contains(&clip.id) {
            (clip.trans_in, clip.trans_out) = (None, None);
        }
    }
}

/// Sets the size of the picture. Positions and the export crop scale along, so a layout stays.
pub fn set_frame(p: &mut Project, width: u32, height: u32) {
    let s = p.seq_mut();
    let (width, height) = (width.clamp(16, 16384), height.clamp(16, 16384));
    if (s.width, s.height) == (width, height) {
        return;
    }
    let (sx, sy) = (width as f64 / s.width as f64, height as f64 / s.height as f64);
    for (_, t) in s.all_tracks_mut() {
        for c in &mut t.clips {
            for (prop, k) in [(Prop::PosX, sx), (Prop::PosY, sy)] {
                if let Some(v) = c.props.0.get_mut(&prop) {
                    v.value = (v.value * k).round();
                    for key in &mut v.keys {
                        key.v = (key.v * k).round();
                    }
                }
            }
        }
    }
    s.crop = s.crop.and_then(|r| {
        let r = Rect { x: r.x * sx, y: r.y * sy, w: r.w * sx, h: r.h * sy };
        let full = r.x < 1.0 && r.y < 1.0 && r.w > width as f64 - 2.0 && r.h > height as f64 - 2.0;
        (!full).then_some(r)
    });
    if (sx - sy).abs() > 1e-3 {
        s.out_size = None;
    }
    (s.width, s.height) = (width, height);
}
