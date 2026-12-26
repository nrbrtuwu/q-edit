//! Editing to music: beats on the timeline, speed that breathes with them, and whole edits cut to a song.
use super::*;

/// The beats of the sound a clip plays, if they were looked for.
pub fn known_beats<'a>(p: &'a Project, c: &Clip) -> Option<&'a Beats> {
    let Source::Media { id, stream } = c.source else { return None };
    p.media(id)?.beats.as_ref().filter(|b| b.stream == stream && !b.beats.is_empty())
}

/// The beats of a sound as they are heard on the timeline, in order; not moved to frames.
pub fn clip_beats(p: &Project, c: &Clip, which: Rhythm) -> Vec<Beat> {
    let Some(b) = known_beats(p, c) else { return vec![] };
    let mut all: Vec<Beat> = b
        .pick(which)
        .into_iter()
        .map(|b| Beat { t: c.timeline_time(b.t), ..b })
        .filter(|b| c.covers(b.t))
        .collect();
    all.sort_by_key(|b| b.t);
    all
}

/// The sound between from and to that is most likely the music: one whose beats are known, else on a track that makes room
/// for voices, else one that doesn't belong to a picture; the longest of those.
pub fn song(p: &Project, from: Time, to: Time) -> Option<&Clip> {
    let seq = p.seq();
    let pictures: HashSet<LinkId> = seq.video.iter().flat_map(|t| &t.clips).filter_map(|c| c.link).collect();
    let tracks = seq.audio.iter().enumerate().filter(|(i, _)| seq.audible(TrackRef::audio(*i)));
    let clips = tracks.flat_map(|(_, t)| t.clips.iter().map(move |c| (t.duck, c)));
    clips
        .filter(|(_, c)| c.on && c.start < to && c.end() > from)
        .filter(|(_, c)| p.media_of(c).is_some_and(|m| !m.offline && !m.info.audio.is_empty()))
        .max_by_key(|(duck, c)| {
            let own = c.link.is_none_or(|l| !pictures.contains(&l));
            (known_beats(p, c).is_some(), *duck, own, c.end().min(to) - c.start.max(from))
        })
        .map(|(_, c)| c)
}

/// The beats from..to of a clip on the timeline (or the markers there), each on the nearest frame.
pub fn beat_times(p: &Project, which: Rhythm, song: Option<ClipId>, from: Time, to: Time) -> Vec<Beat> {
    let (seq, fps) = (p.seq(), p.seq().fps);
    let all = match (which, song.and_then(|id| seq.clip(id))) {
        (Rhythm::Marker, _) => seq.markers.iter().map(|m| Beat { t: m.t, strength: 1.0 }).collect(),
        (_, Some(c)) => clip_beats(p, c, which),
        _ => vec![],
    };
    let mut out: Vec<Beat> = vec![];
    for b in all {
        let t = fps.round(b.t);
        if t >= from && t < to && out.last().is_none_or(|l| fps.frame(t) - fps.frame(l.t) > 1) {
            out.push(Beat { t, ..b });
        }
    }
    out
}

/// Remembers the beats of a file, or forgets them.
pub fn set_beats(p: &mut Project, media: MediaId, beats: Option<Beats>) {
    if let Some(m) = p.media_mut(media) {
        m.beats = beats;
    }
}

/// How fast clips go on a beat, and half way to the next one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Velocity {
    pub on_beat: f64,
    pub between: f64,
    /// The sound that belongs to the pictures changes its speed as well.
    pub sound: bool,
}

impl Default for Velocity {
    fn default() -> Velocity {
        Velocity { on_beat: 0.4, between: 2.0, sound: true }
    }
}

/// Lets clips breathe with the music: `on_beat` exactly on every beat in them, `between` in the middle of two, gliding from
/// one to the other. They keep their place and length and still begin with the same picture; where the file is too short for
/// that, they begin earlier in it, and if that isn't enough all of it gets slower. Keyframes stay where they are on the
/// timeline, since hits belong to the music. Returns how many pictures changed.
pub fn speed_on_beats(p: &mut Project, ids: &[ClipId], beats: &[Beat], v: &Velocity) -> usize {
    let mut c = cx(p);
    let frame = c.fps.frame_dur();
    let chosen = |r: TrackRef, x: &Clip| r.kind == TrackKind::Video && ids.contains(&x.id);
    let clips: Vec<Clip> =
        c.open_clips().filter(|(r, x)| chosen(*r, x) && c.bounded(x)).map(|(_, x)| x.clone()).collect();
    let mut n = 0;
    for old in clips {
        let (s, e) = (old.start, old.end());
        let on: Vec<Time> = beats.iter().map(|b| b.t).filter(|&t| t >= s && t <= e).collect();
        let (Some(&first), Some(&last)) = (on.first(), on.last()) else { continue };
        let mut points = vec![];
        if first - s > frame {
            points.push((s, v.between));
        }
        for (i, &t) in on.iter().enumerate() {
            points.push((t, v.on_beat));
            if let Some(&next) = on.get(i + 1) {
                points.push((t + (next - t).scale(0.5), v.between));
            }
        }
        if e - last > frame {
            points.push((e, v.between));
        }
        // an even change goes as far as its mean speed says, so the way through the file is a sum
        let mut way = vec![0.0];
        for w in points.windows(2) {
            way.push(way[way.len() - 1] + (w[1].0 - w[0].0).0 as f64 * (w[0].1 + w[1].1) / 2.0);
        }
        let head = (points[0].0 - s).0 as f64 * points[0].1;
        let tail = (e - points[points.len() - 1].0).0 as f64 * points[points.len() - 1].1;
        let all = head + way[way.len() - 1] + tail;
        let len = c.lens.of(&old).unwrap_or(Time::MAX).0 as f64;
        let k = (len / all).min(1.0);
        let all = all * k;
        let from = if old.reversed { old.source_end().0 as f64 - all } else { old.offset.0 as f64 };
        let from = from.clamp(0.0, (len - all).max(0.0));
        let mut new = old.clone();
        new.speed = 1.0;
        new.offset = Time(from as i64);
        new.ramp = points
            .iter()
            .zip(&way)
            .map(|(&(_, speed), &w)| {
                let at = (head + w) * k;
                let at = from + if old.reversed { all - at } else { at };
                SpeedPoint::new(Time(at.round() as i64), speed * k)
            })
            .collect();
        tidy_ramp(&mut new.ramp);
        if let Some(len) = c.lens.of(&old) {
            new.offset = (new.offset - (new.source_end() - len).max(Time::ZERO)).max(Time::ZERO);
        }
        let same = |r: TrackRef, x: &Clip| {
            x.id == old.id
                || v.sound
                    && r.kind == TrackKind::Audio
                    && old.link.is_some()
                    && (x.link, x.media(), x.start, x.dur) == (old.link, old.media(), old.start, old.dur)
        };
        for (_, x) in c.open_clips_mut().filter(|(r, x)| same(*r, x)) {
            let was = x.clone();
            (x.speed, x.offset, x.reversed) = (new.speed, new.offset, new.reversed);
            x.ramp.clone_from(&new.ramp);
            let to = x.clone();
            let props = x.props.0.values_mut();
            for param in props.chain(x.effects.iter_mut().flat_map(|e| &mut e.params)) {
                for key in &mut param.keys {
                    key.t = to.source_time(was.timeline_time(key.t));
                }
                param.keys.sort_by_key(|k| k.t);
                param.keys.dedup_by_key(|k| k.t);
            }
        }
        n += 1;
    }
    n
}

/// Where a video is worth seeing: how much moves in it, and where it cuts to something else.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lively {
    /// Values per second.
    pub rate: f64,
    /// From 0 to 1.
    pub moves: Vec<f32>,
    pub cuts: Vec<Time>,
}

/// Something an edit is made of: a clip that says how it looks, and the part of its file to choose from.
#[derive(Clone, Debug)]
pub struct Shot {
    pub look: Clip,
    pub from: Time,
    pub to: Time,
    /// None: from the middle.
    pub lively: Option<Lively>,
}

impl Shot {
    /// The marked part of a file, or all of it. None for sound.
    pub fn of(m: &Media) -> Option<Shot> {
        let (from, to) = (m.mark_in.unwrap_or_default(), m.mark_out.unwrap_or(m.info.dur));
        let look = Clip::new(ClipId(0), Source::Media { id: m.id, stream: 0 }, Time::ZERO, Time::SECOND);
        (m.kind != MediaKind::Audio).then_some(Shot { look, from, to, lively: None })
    }
    /// What a clip on the timeline shows.
    pub fn from_clip(c: &Clip) -> Shot {
        Shot { look: c.clone(), from: c.offset, to: c.source_end(), lively: None }
    }
    /// The best place for `need` of the file, away from the parts in `used`.
    fn best(&self, need: Time, used: &[(Time, Time)]) -> Time {
        let room = (self.to - self.from - need).secs();
        if room <= 0.0 {
            return self.from;
        }
        let steps = (room / 0.1).clamp(1.0, 2000.0) as usize;
        let score = |o: Time| {
            let e = o + need;
            let part = |a: Time, b: Time| (b.min(e) - a.max(o)).secs().max(0.0) / need.secs().max(1e-6);
            let taken: f64 = used.iter().map(|u| part(u.0, u.1)).sum();
            // without anything better to go by the middle is the safest place
            let middle = ((o + need.scale(0.5)) - (self.from + self.to).scale(0.5)).secs().abs()
                / (self.to - self.from).secs();
            let live = self.lively.as_ref().map_or(0.0, |l| {
                let i = |t: Time| ((t.secs() * l.rate).round().max(0.0) as usize).min(l.moves.len());
                let part = &l.moves[i(o)..i(e).max(i(o) + 1).min(l.moves.len()).max(i(o))];
                let mean = part.iter().sum::<f32>() / part.len().max(1) as f32;
                let near = Time::from_secs(0.06);
                let cut = l.cuts.iter().any(|&c| c > o + near && c < e - near);
                mean as f64 - if cut { 0.7 } else { 0.0 }
            });
            live - 1.5 * taken - 0.3 * middle
        };
        let places = (0..=steps).map(|i| self.from + Time::from_secs(room * i as f64 / steps as f64));
        places.map(|o| (score(o), o)).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(self.from, |x| x.1)
    }
}

/// How an edit is made, see [`cut_to_beat`].
#[derive(Clone, Debug, Default)]
pub struct BeatCut {
    /// Where one shot ends and the next begins, from the start to the end; sorted, on frames.
    pub cuts: Vec<Time>,
    /// The beats for speed and hits.
    pub beats: Vec<Beat>,
    /// The beats that get a hit.
    pub accents: Vec<Beat>,
    pub velocity: Option<Velocity>,
    pub hits: Vec<Hit>,
    pub strength: f64,
    /// Another order, by this number. None: one after the other as they are.
    pub shuffle: Option<u64>,
    /// Pictures of another shape fill the frame.
    pub fill: bool,
    /// The clips keep their own sound.
    pub sound: bool,
}

/// The times to cut at: the beats given, but no shot shorter than `least` (nor the last one).
pub fn cuts_at(beats: &[Beat], from: Time, to: Time, least: Time) -> Vec<Time> {
    let mut out = vec![from];
    for t in beats.iter().map(|b| b.t).filter(|&t| t < to) {
        if t - out[out.len() - 1] >= least {
            out.push(t);
        }
    }
    if out.len() > 1 && to - out[out.len() - 1] < least {
        out.pop();
    }
    out.push(to);
    out
}

/// The order in which n shots are used, `count` of them: round after round, mixed anew each time if there is a number to go
/// by, and never the same one twice in a row.
fn order(n: usize, count: usize, shuffle: Option<u64>) -> Vec<usize> {
    let mut seed = shuffle.unwrap_or_default().wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out: Vec<usize> = Vec::with_capacity(count + n);
    while out.len() < count && n > 0 {
        let mut round: Vec<usize> = (0..n).collect();
        if shuffle.is_some() {
            for i in (1..n).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                round.swap(i, (seed % (i as u64 + 1)) as usize);
            }
            if n > 1 && out.last() == round.first() {
                round.rotate_left(1);
            }
        }
        out.extend(round);
    }
    out.truncate(count);
    out
}

/// Makes an edit: the shots one after the other, each from one of `cuts` to the next, with the part of every file in which the
/// most happens. They go on `track` if it is free there, else on another one; nothing that is there gets lost. Returns the
/// new pictures.
pub fn cut_to_beat(p: &mut Project, shots: &[Shot], how: &BeatCut, track: usize) -> Vec<ClipId> {
    let (Some(&from), Some(&to), false) = (how.cuts.first(), how.cuts.last(), shots.is_empty()) else {
        return vec![];
    };
    let frame = (p.seq().width as f64, p.seq().height as f64);
    let lens = Lens::new(p);
    let free = |t: &Track| !t.lock && !t.clips.iter().any(|c| c.start < to && c.end() > from);
    let spot = |tracks: &[Track], first: usize| {
        let mut all = (first..tracks.len()).chain(0..first.min(tracks.len()));
        all.find(|&i| free(&tracks[i])).unwrap_or(tracks.len())
    };
    let (v, a) = (spot(&p.seq().video, track), spot(&p.seq().audio, track));
    // speeds are chosen later; this is about as much of the file as they will need
    let pace = how.velocity.map_or(1.0, |v| (v.on_beat + v.between) / 2.0);
    let mut used: Vec<Vec<(Time, Time)>> = vec![vec![]; shots.len()];
    let mut new = vec![];
    for (i, w) in order(shots.len(), how.cuts.len() - 1, how.shuffle).into_iter().zip(how.cuts.windows(2)) {
        let mut shot = shots[i].clone();
        let mut c = shot.look.clone();
        (c.start, c.dur, c.speed, c.reversed, c.fill) = (w[0], w[1] - w[0], 1.0, false, false);
        (c.link, c.on, c.offset) = (None, true, Time::ZERO);
        c.ramp.clear();
        (c.fade_in, c.fade_out, c.trans_in, c.trans_out) = (Time::ZERO, Time::ZERO, None, None);
        if let Some(len) = lens.of(&c) {
            (shot.from, shot.to) = (shot.from.clamp(Time::ZERO, len), shot.to.clamp(Time::ZERO, len));
            let need = c.dur.scale(pace);
            if shot.to - shot.from < c.dur {
                // the chosen part is too short: what is around it helps out
                let missing = c.dur - (shot.to - shot.from);
                shot.from = (shot.from - missing.scale(0.5)).max(Time::ZERO);
                shot.to = (shot.from + c.dur).min(len);
                shot.from = (shot.to - c.dur).max(Time::ZERO);
            }
            let need = need.min(shot.to - shot.from).max(Time(1));
            c.offset = shot.best(need, &used[i]);
            used[i].push((c.offset, c.offset + need));
            let rest = len - c.offset;
            if rest < c.dur {
                c.speed = (rest.0 as f64 / c.dur.0 as f64).max(MIN_SPEED);
            }
        }
        let media = p.media_of(&c);
        if let Some(m) = media.filter(|m| how.fill && m.info.width > 0 && c.props.is_default(Prop::Zoom)) {
            let (x, y) = (frame.0 / m.info.width as f64, frame.1 / m.info.height.max(1) as f64);
            c.props.set(Prop::Zoom, Time::ZERO, x.max(y) / x.min(y) * 100.0);
        }
        if how.sound && media.is_some_and(|m| m.kind == MediaKind::Video && !m.info.audio.is_empty()) {
            c.link = Some(LinkId(new.len() as u64 + 1));
            let mut sound = Clip::new(ClipId(0), c.source.clone(), c.start, c.dur);
            (sound.offset, sound.speed, sound.link) = (c.offset, c.speed, c.link);
            new.push((TrackRef::audio(a), sound));
        }
        new.push((TrackRef::video(v), c));
    }
    let made = place(p, new, Place::Overwrite);
    let pictures: Vec<ClipId> = made
        .into_iter()
        .filter(|&id| p.seq().find(id).is_some_and(|x| x.0.kind == TrackKind::Video))
        .collect();
    if let Some(v) = &how.velocity {
        // a cut is a beat too, also where the song has none
        let mut beats = how.beats.clone();
        beats.extend(how.cuts.iter().map(|&t| Beat { t, strength: 1.0 }));
        beats.sort_by_key(|b| b.t);
        let least = p.seq().fps.frame_dur().scale(2.5);
        beats.dedup_by(|b, a| b.t - a.t < least);
        speed_on_beats(p, &pictures, &beats, v);
    }
    add_hits(p, Some(&pictures), &how.accents, &how.hits, (how.strength, Time::from_secs(0.35), true));
    pictures
}
