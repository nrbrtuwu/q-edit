//! Work on stretches of time: the marked part, gaps, inserting time.
use super::*;

/// Empties from..to on the given tracks (None: all unlocked ones), leaving a gap.
pub fn clear_range(p: &mut Project, from: Time, to: Time, tracks: Option<&[TrackRef]>) {
    let mut c = cx(p);
    let (s, e) = (c.q(from.max(Time::ZERO)), c.q(to));
    for r in tracks.map_or_else(|| c.open_tracks(), <[TrackRef]>::to_vec) {
        c.clear(r, s, e);
    }
    c.tidy();
}

/// Puts `dur` of empty time in at `at`; clips that go on past it are cut in two.
pub fn insert_time(p: &mut Project, at: Time, dur: Time) {
    let mut c = cx(p);
    let (t, n) = (c.q(at.max(Time::ZERO)), c.fr(dur));
    c.insert_time(t, n);
    c.tidy();
}

/// The marked part, on frames. None if nothing is marked or the marks hold nothing.
fn marked_part(c: &Cx) -> Option<(Time, Time)> {
    if c.seq.mark_in.is_none() && c.seq.mark_out.is_none() {
        return None;
    }
    let (s, e) = c.seq.range();
    let (s, e) = (c.q(s), c.q(e));
    (e > s).then_some((s, e))
}

/// Removes the marked part from all unlocked tracks and leaves a gap. False if nothing is marked.
pub fn lift(p: &mut Project) -> bool {
    let mut c = cx(p);
    let Some((s, e)) = marked_part(&c) else { return false };
    for r in c.open_tracks() {
        c.clear(r, s, e);
    }
    (c.seq.mark_in, c.seq.mark_out) = (None, None);
    c.tidy();
    true
}

/// Removes the marked part and closes the gap. False if nothing is marked.
pub fn extract(p: &mut Project) -> bool {
    let mut c = cx(p);
    let Some((s, e)) = marked_part(&c) else { return false };
    c.remove_time(s, e, false);
    (c.seq.mark_in, c.seq.mark_out) = (None, None);
    c.tidy();
    true
}

/// Removes everything but the marked part, which moves to the start. False if nothing is marked.
pub fn keep_only(p: &mut Project) -> bool {
    let mut c = cx(p);
    let Some((s, e)) = marked_part(&c) else { return false };
    let end = c.seq.end();
    c.remove_time(e, end, false);
    c.remove_time(Time::ZERO, s, false);
    (c.seq.mark_in, c.seq.mark_out) = (None, None);
    c.tidy();
    true
}

/// Closes the gap of a track at `at`: what comes after it, on all unlocked tracks, moves up as far
/// as it can without running into anything. False if nothing moved.
pub fn close_gap(p: &mut Project, track: TrackRef, at: Time) -> bool {
    let mut c = cx(p);
    if c.locked(track) {
        return false;
    }
    let Some((s, e)) = gap_at(c.seq, track, at) else { return false };
    let set = c.clips_from(e);
    let n = c.room_left(&set, c.fr(e) - c.fr(s));
    c.shift(&set, -n);
    c.move_marks(c.fr(s), -n);
    c.tidy();
    n > 0
}

/// Removes every stretch of time in which no unlocked track has a clip.
pub fn close_all_gaps(p: &mut Project) {
    let mut c = cx(p);
    let mut used: Vec<(Time, Time)> = c.open_clips().map(|(_, c)| (c.start, c.end())).collect();
    used.sort();
    let mut gaps = vec![];
    let mut from = Time::ZERO;
    for (a, b) in used {
        if a > from {
            gaps.push((from, a));
        }
        from = from.max(b);
    }
    for (s, e) in gaps.into_iter().rev() {
        c.remove_time(s, e, false);
    }
    c.tidy();
}
