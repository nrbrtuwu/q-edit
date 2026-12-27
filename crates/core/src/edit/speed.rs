//! Speed: the same for a whole clip, or changing within it.
use super::*;

/// Slowest and fastest a clip can play.
pub const MIN_SPEED: f64 = 0.01;
pub const MAX_SPEED: f64 = 100.0;

/// Plays clips faster or slower. The part of the file stays the same, so they get shorter or
/// longer; with `ripple` what follows moves along, else a longer clip stops at the next one.
/// Pictures and text are left alone. A clip with a ramp keeps it: all of it gets that much faster.
pub fn set_speed(p: &mut Project, ids: &[ClipId], speed: f64, keep_pitch: bool, ripple: bool) {
    let speed = if speed.is_finite() { speed.clamp(MIN_SPEED, MAX_SPEED) } else { 1.0 };
    retime(p, ids, ripple, |c| (c.speed, c.keep_pitch) = (speed, keep_pitch));
}

/// Clips that `f` makes slower than normal get their pictures in between made in this way, if nothing else was chosen.
pub fn smooth_when_slowed(p: &mut Project, ids: &[ClipId], way: Between, f: impl FnOnce(&mut Project)) {
    // also if only a part of its curve is slow
    let slow = |c: &Clip| match &c.ramp[..] {
        [] => c.speed < 1.0,
        r => r.iter().any(|k| k.speed * c.speed < 1.0),
    };
    let before: Vec<ClipId> =
        ids.iter().copied().filter(|&i| p.seq().clip(i).is_some_and(|c| !slow(c))).collect();
    f(p);
    if way == Between::Nearest {
        return;
    }
    for t in &mut p.seq_mut().video {
        for c in t.clips.iter_mut().filter(|c| before.contains(&c.id) && slow(c)) {
            if matches!(c.source, Source::Media { .. }) && c.between == Between::Nearest {
                c.between = way;
            }
        }
    }
}

/// Gives clips the speed points that `points` makes for each of them (none = no more changes). Lengths and what follows
/// are treated as in `set_speed`.
pub fn set_ramp(p: &mut Project, ids: &[ClipId], ripple: bool, points: impl Fn(&Clip) -> Vec<SpeedPoint>) {
    retime(p, ids, ripple, |c| {
        c.ramp = points(c);
        tidy_ramp(&mut c.ramp);
    });
}

/// Sorted, no two at the same time, no speed that can't be played.
pub(super) fn tidy_ramp(ramp: &mut Vec<SpeedPoint>) {
    ramp.retain(|k| k.speed.is_finite());
    ramp.iter_mut().for_each(|k| k.speed = k.speed.clamp(MIN_SPEED, MAX_SPEED));
    ramp.sort_by_key(|k| k.at);
    ramp.dedup_by_key(|k| k.at);
}

/// Changes how clips run through their files and gives them the length that this part of the file takes then.
fn retime(p: &mut Project, ids: &[ClipId], ripple: bool, change: impl Fn(&mut Clip)) {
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
        // the clip as it will be, but for its length, and that in frames
        let new = |c: &Cx, clip: &Clip| {
            let to = clip.source_end();
            let mut new = clip.clone();
            change(&mut new);
            let frames = |t: Time| t.secs() / c.fps.frame_dur().secs();
            // to the nearest frame, but not past the end of the file
            let most = c
                .lens
                .of(clip)
                .map_or(f64::MAX, |len| (frames(new.timeline_len(new.offset, len)) + 1e-3).floor());
            let n = frames(new.timeline_len(new.offset, to)).round().min(most).max(1.0) as i64;
            (new, n)
        };
        let new_end =
            group.iter().filter_map(|&i| c.clip(i)).map(|x| c.fr(x.start) + new(&c, x).1).max().unwrap();
        let grow = new_end - c.fr(old_end);
        if ripple && grow > 0 {
            let after = c.clips_from(old_end);
            c.push_right(after, grow, old_end);
            c.move_marks(c.fr(old_end), grow);
        }
        for &i in &group {
            let Some((r, k)) = c.seq.find(i) else { continue };
            let clips = &c.seq.track(r).unwrap().clips;
            let (mut clip, n) = new(&c, &clips[k]);
            let mut end = c.fr(clip.start) + n;
            if let Some(next) = clips.get(k + 1) {
                end = end.min(c.fr(next.start));
            }
            (clip.dur, clip.fill) = (c.at(end) - clip.start, false);
            // a rounded up last frame must not run out of the file
            if let Some(len) = c.lens.of(&clip) {
                clip.offset = clip.offset.min(clip.source_after(len, -clip.dur).max(Time::ZERO));
            }
            c.seq.track_mut(r).unwrap().clips[k] = clip;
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

/// The speed points of a clip with one more at source time `at`, which changes nothing by itself. Returns its place.
pub fn with_point(clip: &Clip, at: Time) -> (Vec<SpeedPoint>, usize) {
    let mut ramp = clip.ramp.clone();
    let i = ramp.partition_point(|k| k.at < at);
    if ramp.get(i).is_none_or(|k| k.at != at) {
        let to = i.checked_sub(1).map_or(Glide::Smooth, |i| ramp[i].to);
        let speed = Warp::new(&ramp, 1.0).speed(at.0 as f64);
        ramp.insert(i, SpeedPoint { at, speed, to });
    }
    (ramp, i)
}

/// Ready-made ways through a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RampShape {
    SpeedUp,
    SlowDown,
    SlowMiddle,
    FastMiddle,
    Bullet,
    Hero,
    Beats,
    FlashIn,
    FlashOut,
}

impl RampShape {
    pub const ALL: [(RampShape, &str, &str); 9] = [
        (RampShape::SpeedUp, "Speed up", "Begins slowly and gets faster and faster"),
        (RampShape::SlowDown, "Slow down", "Begins fast and ends in slow motion"),
        (RampShape::SlowMiddle, "Slow middle", "Slow motion for the best moment in the middle"),
        (RampShape::FastMiddle, "Fast middle", "Hurries through the middle"),
        (RampShape::Bullet, "Bullet time", "Fast, nearly stops, and shoots off again"),
        (RampShape::Hero, "Hero", "Rushes in, then a long moment in slow motion"),
        (RampShape::Beats, "Beats", "Fast and slow in turns, for cuts to music"),
        (RampShape::FlashIn, "Flash in", "Starts very fast and settles to normal"),
        (RampShape::FlashOut, "Flash out", "Normal, and very fast at the end"),
    ];

    /// Where (0 to 1 of the clip) it is how fast.
    pub fn points(self) -> &'static [(f64, f64)] {
        match self {
            RampShape::SpeedUp => &[(0.0, 0.5), (1.0, 3.0)],
            RampShape::SlowDown => &[(0.0, 3.0), (1.0, 0.5)],
            RampShape::SlowMiddle => {
                &[(0.0, 1.0), (0.25, 1.0), (0.42, 0.35), (0.58, 0.35), (0.75, 1.0), (1.0, 1.0)]
            }
            RampShape::FastMiddle => {
                &[(0.0, 1.0), (0.2, 1.0), (0.4, 4.0), (0.6, 4.0), (0.8, 1.0), (1.0, 1.0)]
            }
            RampShape::Bullet => {
                &[(0.0, 4.0), (0.35, 4.0), (0.46, 0.25), (0.54, 0.25), (0.65, 4.0), (1.0, 4.0)]
            }
            RampShape::Hero => &[(0.0, 4.0), (0.3, 4.0), (0.45, 0.4), (0.75, 0.4), (0.9, 2.0), (1.0, 2.0)],
            RampShape::Beats => &[(0.0, 3.0), (0.2, 0.5), (0.4, 3.0), (0.6, 0.5), (0.8, 3.0), (1.0, 0.5)],
            RampShape::FlashIn => &[(0.0, 6.0), (0.35, 6.0), (0.55, 1.0), (1.0, 1.0)],
            RampShape::FlashOut => &[(0.0, 1.0), (0.45, 1.0), (0.65, 6.0), (1.0, 6.0)],
        }
    }

    /// The same for the part of the file that a clip shows; a reversed one goes through it from its end.
    pub fn for_clip(self, clip: &Clip) -> Vec<SpeedPoint> {
        let (from, len) = (clip.offset, clip.source_end() - clip.offset);
        let place = |x: f64| from + len.scale(if clip.reversed { 1.0 - x } else { x });
        let mut ramp: Vec<SpeedPoint> =
            self.points().iter().map(|&(x, v)| SpeedPoint::new(place(x), v)).collect();
        ramp.sort_by_key(|k| k.at);
        ramp
    }
}
