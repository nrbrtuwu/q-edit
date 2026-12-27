//! Editing operations. All of them act on the active sequence of a project and keep its rules:
//! clips on a track are sorted and never overlap, they start and end on frames, a clip with a file
//! stays within that file, and locked tracks never change.
//!
//! Operations that take clip ids take exactly those clips: pass them through [`linked`] first when
//! a video and its sound should stay together (trim, slip and slide do that themselves).
//!
//! When time goes in or out (ripple), everything on unlocked tracks, the markers and the marked
//! part move together.
mod beats;
mod check;
mod clipboard;
mod clips;
mod find;
mod hits;
mod masks;
mod pace;
mod place;
mod range;
mod speed;
mod tracks;

pub use beats::*;
pub use check::check;
pub use clipboard::*;
pub use clips::*;
pub use find::*;
pub use hits::*;
pub use masks::*;
pub use pace::*;
pub use place::*;
pub use range::*;
pub use speed::*;
pub use tracks::*;

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// "As far as you like", in frames.
const FAR: i64 = 1 << 40;

/// How long the things are that clips are cut from.
struct Lens {
    media: HashMap<MediaId, Time>,
    seqs: HashMap<SeqId, Time>,
}

impl Lens {
    fn new(p: &Project) -> Lens {
        let media = p.media.iter().filter(|m| m.kind != MediaKind::Image && m.info.dur > Time::ZERO);
        Lens {
            media: media.map(|m| (m.id, m.info.dur)).collect(),
            seqs: p.sequences.iter().map(|s| (s.id, s.end())).collect(),
        }
    }
    /// None: the source has no beginning or end (pictures, text ...).
    fn of(&self, c: &Clip) -> Option<Time> {
        match c.source {
            Source::Media { id, .. } => self.media.get(&id).copied(),
            Source::Sequence { id } => self.seqs.get(&id).copied(),
            _ => None,
        }
    }
}

/// The active sequence while it is being edited.
struct Cx<'a> {
    seq: &'a mut Sequence,
    last: &'a mut u64,
    lens: Lens,
    fps: Fps,
    /// New links of the right pieces of cuts, by old link and place of the cut.
    cuts: HashMap<(LinkId, i64), LinkId>,
}

fn cx(p: &mut Project) -> Cx<'_> {
    let lens = Lens::new(p);
    let i = p.sequences.iter().position(|s| s.id == p.active).unwrap_or(0);
    let seq = &mut p.sequences[i];
    let fps = seq.fps;
    Cx { seq, last: &mut p.last_id, lens, fps, cuts: HashMap::new() }
}

/// Shown pictures, as opposed to text, blur boxes and adjustment layers that only go along.
pub fn is_picture(c: &Clip) -> bool {
    matches!(c.source, Source::Media { .. } | Source::Sequence { .. } | Source::Solid { .. })
}

impl Cx<'_> {
    /// The number of the frame boundary nearest to t.
    fn fr(&self, t: Time) -> i64 {
        self.fps.frame(self.fps.round(t))
    }
    fn at(&self, frame: i64) -> Time {
        self.fps.time(frame)
    }
    fn q(&self, t: Time) -> Time {
        self.fps.round(t)
    }
    /// An amount of time in frames, the same size in both directions.
    fn amount(&self, d: Time) -> i64 {
        d.0.signum() * self.fr(d.abs())
    }
    fn id(&mut self) -> u64 {
        *self.last += 1;
        *self.last
    }
    fn locked(&self, r: TrackRef) -> bool {
        self.seq.track(r).is_some_and(|t| t.lock)
    }
    fn open_tracks(&self) -> Vec<TrackRef> {
        self.seq.all_tracks().filter(|(_, t)| !t.lock).map(|(r, _)| r).collect()
    }
    /// Clips of unlocked tracks.
    fn open_clips(&self) -> impl Iterator<Item = (TrackRef, &Clip)> {
        self.seq.all_tracks().filter(|(_, t)| !t.lock).flat_map(|(r, t)| t.clips.iter().map(move |c| (r, c)))
    }
    fn open_clips_mut(&mut self) -> impl Iterator<Item = (TrackRef, &mut Clip)> {
        let open = self.seq.all_tracks_mut().filter(|(_, t)| !t.lock);
        open.flat_map(|(r, t)| t.clips.iter_mut().map(move |c| (r, c)))
    }
    fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.open_clips().find(|(_, c)| c.id == id).map(|(_, c)| c)
    }

    // ---- one clip

    fn bounded(&self, c: &Clip) -> bool {
        self.lens.of(c).is_some()
    }
    /// Frames by which the start could move left before the source runs out.
    fn head(&self, c: &Clip) -> i64 {
        let Some(len) = self.lens.of(c) else { return FAR };
        let (a, b) = if c.reversed { (c.source_end(), len) } else { (Time::ZERO, c.offset) };
        let first = c.start - c.timeline_len(a, b) - Time(2);
        let mut f = self.fps.frame(first);
        if self.at(f) < first {
            f += 1;
        }
        (self.fr(c.start) - f).max(0)
    }
    /// Frames by which the end could move right before the source runs out.
    fn tail(&self, c: &Clip) -> i64 {
        let Some(len) = self.lens.of(c) else { return FAR };
        let (a, b) = if c.reversed { (Time::ZERO, c.offset) } else { (c.source_end(), len) };
        (self.fps.frame(c.end() + c.timeline_len(a, b) + Time(2)) - self.fr(c.end())).max(0)
    }
    /// Moves the start of a clip, its content stays where it is on the timeline.
    fn set_start(&self, c: &mut Clip, t: Time) {
        let d = t - c.start;
        if !c.reversed {
            c.offset = c.source_after(c.offset, d);
            if self.bounded(c) {
                c.offset = c.offset.max(Time::ZERO);
            }
        }
        c.dur -= d;
        c.start = t;
    }
    /// Moves the end of a clip.
    fn set_end(&self, c: &mut Clip, t: Time) {
        let d = t - c.end();
        if c.reversed {
            c.offset = c.source_after(c.offset, -d);
            if self.bounded(c) {
                c.offset = c.offset.max(Time::ZERO);
            }
        }
        c.dur += d;
    }
    /// Moves a whole clip by n frames.
    fn shift_clip(&self, c: &mut Clip, n: i64) {
        let (s, e) = (self.fr(c.start) + n, self.fr(c.end()) + n);
        c.start = self.at(s);
        c.dur = self.at(e) - c.start;
    }

    // ---- links

    /// The clips and everything on unlocked tracks that is linked to them.
    fn linked_set(&self, ids: impl IntoIterator<Item = ClipId>) -> HashSet<ClipId> {
        let ids: HashSet<ClipId> = ids.into_iter().collect();
        let links: HashSet<LinkId> =
            self.open_clips().filter(|(_, c)| ids.contains(&c.id)).filter_map(|(_, c)| c.link).collect();
        self.open_clips()
            .filter(|(_, c)| ids.contains(&c.id) || c.link.is_some_and(|l| links.contains(&l)))
            .map(|(_, c)| c.id)
            .collect()
    }

    // ---- cutting

    fn right_link(&mut self, link: Option<LinkId>, at: Time) -> Option<LinkId> {
        let key = (link?, self.fr(at));
        if let Some(&l) = self.cuts.get(&key) {
            return Some(l);
        }
        let l = LinkId(self.id());
        self.cuts.insert(key, l);
        Some(l)
    }
    /// The piece of c right of t, as a clip of its own.
    fn right_piece(&mut self, c: &Clip, t: Time) -> Clip {
        let mut r = c.clone();
        self.set_start(&mut r, t);
        r.id = ClipId(self.id());
        r.link = self.right_link(c.link, t);
        (r.fade_in, r.trans_in) = (Time::ZERO, None);
        r
    }
    fn left_piece(&self, c: &mut Clip, t: Time) {
        self.set_end(c, t);
        (c.fade_out, c.trans_out) = (Time::ZERO, None);
    }
    /// Cuts in two, at t (on a frame), the clips of unlocked tracks that `which` picks. Returns the
    /// right pieces.
    fn split_at(&mut self, t: Time, which: impl Fn(&Clip) -> bool) -> Vec<ClipId> {
        let mut made = vec![];
        for r in self.open_tracks() {
            let clips = &self.seq.track(r).unwrap().clips;
            let Some(i) = clips.iter().position(|c| c.start < t && t < c.end() && which(c)) else { continue };
            let c = clips[i].clone();
            let right = self.right_piece(&c, t);
            made.push(right.id);
            let mut left = c;
            self.left_piece(&mut left, t);
            let clips = &mut self.seq.track_mut(r).unwrap().clips;
            clips[i] = left;
            clips.insert(i + 1, right);
        }
        made
    }
    /// Empties the time s..e of a track.
    fn clear(&mut self, r: TrackRef, s: Time, e: Time) {
        if e <= s || self.seq.track(r).is_none_or(|t| t.lock) {
            return;
        }
        let clips = std::mem::take(&mut self.seq.track_mut(r).unwrap().clips);
        let mut keep = Vec::with_capacity(clips.len() + 1);
        for mut c in clips {
            if c.end() <= s || c.start >= e {
                keep.push(c);
            } else if c.start < s && c.end() > e {
                let right = self.right_piece(&c, e);
                self.left_piece(&mut c, s);
                keep.push(c);
                keep.push(right);
            } else if c.start < s {
                self.set_end(&mut c, s);
                keep.push(c);
            } else if c.end() > e {
                self.set_start(&mut c, e);
                keep.push(c);
            }
        }
        self.seq.track_mut(r).unwrap().clips = keep;
    }

    // ---- moving time

    /// How many frames (at most `want`) the clips of `set` can move left together.
    fn room_left(&self, set: &HashSet<ClipId>, want: i64) -> i64 {
        let mut room = want;
        for (_, t) in self.seq.all_tracks() {
            let mut wall = 0;
            for c in &t.clips {
                if set.contains(&c.id) {
                    room = room.min(self.fr(c.start) - wall);
                    // the ones after it move too or are stopped by it
                    wall = self.fr(c.end()) - room;
                } else {
                    wall = self.fr(c.end());
                }
            }
        }
        room.max(0)
    }
    fn shift(&mut self, set: &HashSet<ClipId>, n: i64) {
        let fps = self.fps;
        for (_, c) in self.open_clips_mut() {
            if set.contains(&c.id) {
                let s = fps.frame(fps.round(c.start)) + n;
                let e = fps.frame(fps.round(c.end())) + n;
                c.start = fps.time(s);
                c.dur = fps.time(e) - c.start;
            }
        }
        self.sort();
    }
    /// Moves the clips of `set` n frames right; what is in the way moves along. Linked clips that
    /// start before `floor` stay.
    fn push_right(&mut self, mut set: HashSet<ClipId>, n: i64, floor: Time) {
        loop {
            let mut more = vec![];
            for (_, t) in self.seq.all_tracks().filter(|(_, t)| !t.lock) {
                for w in t.clips.windows(2) {
                    if set.contains(&w[0].id)
                        && !set.contains(&w[1].id)
                        && self.fr(w[1].start) < self.fr(w[0].end()) + n
                    {
                        more.push(w[1].id);
                    }
                }
            }
            if more.is_empty() {
                break;
            }
            let linked = self.linked_set(more.iter().copied());
            set.extend(linked.into_iter().filter(|&i| self.clip(i).is_some_and(|c| c.start >= floor)));
            set.extend(more);
        }
        self.shift(&set, n);
    }
    /// Clips that start at or after t, with what is linked to them.
    fn clips_from(&self, t: Time) -> HashSet<ClipId> {
        self.linked_set(self.open_clips().filter(|(_, c)| c.start >= t).map(|(_, c)| c.id))
    }
    /// Markers and the marked part follow time that goes in (n > 0) or out (n < 0) at frame `at`.
    fn move_marks(&mut self, at: i64, n: i64) {
        let fps = self.fps;
        let map = |t: Time, end: bool| {
            let f = fps.frame(fps.round(t));
            let moves = if end || n < 0 { f > at } else { f >= at };
            if moves { fps.time((f + n).max(at)) } else { t }
        };
        for m in &mut self.seq.markers {
            let end = map(m.t + m.dur, true);
            let ranged = m.dur > Time::ZERO;
            m.t = map(m.t, false);
            if ranged {
                m.dur = (end - m.t).max(Time::ZERO);
            }
        }
        self.seq.mark_in = self.seq.mark_in.map(|t| map(t, false));
        self.seq.mark_out = self.seq.mark_out.map(|t| map(t, true));
    }
    /// Takes s..e out of all unlocked tracks and closes the gap. Returns the frames that closed.
    /// With `spare_beds`, music and the like that starts before, goes on after and has nothing
    /// following on its track is not cut.
    fn remove_time(&mut self, s: Time, e: Time, spare_beds: bool) -> i64 {
        if e <= s {
            return 0;
        }
        for r in self.open_tracks() {
            let last = self.seq.track(r).and_then(|t| t.clips.last());
            let bed = last.is_some_and(|c| c.link.is_none() && c.start <= s && c.end() > e);
            if !(spare_beds && r.kind == TrackKind::Audio && bed) {
                self.clear(r, s, e);
            }
        }
        let set = self.clips_from(e);
        let n = self.room_left(&set, self.fr(e) - self.fr(s));
        self.shift(&set, -n);
        self.move_marks(self.fr(s), -n);
        n
    }
    /// Makes n frames of room at t on all unlocked tracks; clips that go on past t are cut there.
    fn insert_time(&mut self, t: Time, n: i64) {
        if n <= 0 {
            return;
        }
        self.split_at(t, |_| true);
        let set = self.clips_from(t);
        self.push_right(set, n, Time::ZERO);
        self.move_marks(self.fr(t), n);
    }
    /// Closes s..e where clips were taken away: the parts of it that no other picture uses go out
    /// of the timeline, along with whatever sound, text and so on is there (music that plays on
    /// across the whole part stays whole).
    fn close_span(&mut self, s: Time, e: Time) {
        let mut used: Vec<(Time, Time)> = self
            .open_clips()
            .filter(|(r, c)| r.kind == TrackKind::Video && is_picture(c) && c.start < e && c.end() > s)
            .map(|(_, c)| (c.start.max(s), c.end().min(e)))
            .collect();
        used.sort();
        let mut free = vec![];
        let mut from = s;
        for (a, b) in used {
            if a > from {
                free.push((from, a));
            }
            from = from.max(b);
        }
        if e > from {
            free.push((from, e));
        }
        for (a, b) in free.into_iter().rev() {
            self.remove_time(a, b, true);
        }
    }

    // ---- housekeeping

    fn ensure_track(&mut self, r: TrackRef) {
        while self.seq.tracks(r.kind).len() <= r.index {
            let id = TrackId(self.id());
            self.seq.tracks_mut(r.kind).push(Track { id, ..Track::default() });
        }
    }
    fn sort(&mut self) {
        for (_, t) in self.seq.all_tracks_mut() {
            t.clips.sort_by_key(|c| c.start);
        }
    }
    /// Keeps fades and transitions no longer than their clips.
    fn tidy(&mut self) {
        self.sort();
        for (_, c) in self.open_clips_mut() {
            c.fade_in = c.fade_in.min(c.dur).max(Time::ZERO);
            c.fade_out = c.fade_out.min(c.dur).max(Time::ZERO);
            for t in [&mut c.trans_in, &mut c.trans_out].into_iter().flatten() {
                t.dur = t.dur.min(c.dur);
            }
        }
    }
}

#[cfg(test)]
mod beat_tests;
#[cfg(test)]
mod tests;
