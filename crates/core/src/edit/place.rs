//! Putting clips on the timeline.
use super::*;

/// What happens to what is already where new clips go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The new clips replace it.
    Overwrite,
    /// It moves back to make room.
    Insert,
    /// The new clips go after the last clip of their tracks.
    Append,
}

impl Cx<'_> {
    /// Places clips with fresh ids and links. Nothing happens if one of the tracks is locked.
    pub(super) fn place(&mut self, mut new: Vec<(TrackRef, Clip)>, mode: Place) -> Vec<ClipId> {
        if new.is_empty() || new.iter().any(|(r, _)| self.locked(*r)) {
            return vec![];
        }
        for (r, _) in &new {
            self.ensure_track(*r);
        }
        let first = new.iter().map(|(_, c)| self.fr(c.start)).min().unwrap().max(0);
        let low = new.iter().map(|(_, c)| self.fr(c.start)).min().unwrap();
        let shift = match mode {
            Place::Append => {
                let end = new.iter().map(|(r, _)| self.seq.track(*r).unwrap().end()).max().unwrap();
                self.fr(end) - low
            }
            _ => first - low,
        };
        let mut links = HashMap::new();
        for (_, c) in &mut new {
            let (s, e) = (self.fr(c.start), self.fr(c.end()).max(self.fr(c.start) + 1));
            c.start = self.at(s + shift);
            c.dur = self.at(e + shift) - c.start;
            c.id = ClipId(self.id());
            c.link = c.link.map(|l| *links.entry(l).or_insert_with(|| LinkId(self.id())));
        }
        if mode == Place::Insert {
            let s = new.iter().map(|(_, c)| c.start).min().unwrap();
            let e = new.iter().map(|(_, c)| c.end()).max().unwrap();
            self.insert_time(s, self.fr(e) - self.fr(s));
        }
        let ids: Vec<ClipId> = new.iter().map(|(_, c)| c.id).collect();
        for (r, c) in new {
            self.clear(r, c.start, c.end());
            let clips = &mut self.seq.track_mut(r).unwrap().clips;
            let i = clips.partition_point(|o| o.start < c.start);
            clips.insert(i, c);
        }
        self.tidy();
        ids.into_iter().filter(|&id| self.seq.clip(id).is_some()).collect()
    }

    fn apply_fills(&mut self) {
        let end = self.seq.clips().filter(|(_, c)| !c.fill).map(|(_, c)| c.end()).max();
        let Some(end) = end.filter(|&e| e > Time::ZERO) else { return };
        for r in self.open_tracks() {
            let n = self.seq.track(r).unwrap().clips.len();
            for i in 0..n {
                let clips = &self.seq.track(r).unwrap().clips;
                if !clips[i].fill {
                    continue;
                }
                let mut c = clips[i].clone();
                let mut to = self.fr(end);
                if let Some(next) = clips.get(i + 1) {
                    to = to.min(self.fr(next.start));
                }
                to = to.min(self.fr(c.end()).saturating_add(self.tail(&c)));
                if to > self.fr(c.start) {
                    self.set_end(&mut c, self.at(to));
                    self.seq.track_mut(r).unwrap().clips[i] = c;
                }
            }
        }
        self.tidy();
    }
}

/// Places ready-made clips; their start and dur say where. Ids and links are given anew (clips that
/// shared a link still do). With Insert and Append the group keeps its inner layout. Returns the new
/// ids, or nothing if one of the tracks is locked.
pub fn place(p: &mut Project, new: Vec<(TrackRef, Clip)>, mode: Place) -> Vec<ClipId> {
    cx(p).place(new, mode)
}

/// Stretches clips marked `fill` (from templates) to the end of all other clips, as far as their
/// files and the next clip on their track allow.
pub fn apply_fills(p: &mut Project) {
    cx(p).apply_fills();
}

/// The marked part of a media file: where it starts and how long it is.
fn marked(m: &Media, still: Time) -> (Time, Time) {
    if m.kind == MediaKind::Image {
        return (Time::ZERO, still);
    }
    let out = m.mark_out.unwrap_or(m.info.dur).min(m.info.dur).max(Time::ZERO);
    let from = m.mark_in.unwrap_or_default().clamp(Time::ZERO, out);
    (from, out - from)
}

/// Clips for one media file, starting at `at`: the picture on video track `v`, one clip per audio
/// stream on audio tracks `a`, `a` + 1 ..., all linked.
fn media_clips(fps: Fps, m: &Media, at: Time, v: usize, a: usize, still: Time) -> Vec<(TrackRef, Clip)> {
    let (offset, len) = marked(m, still);
    // a millisecond of slack: file lengths are rarely exact
    let frames = fps.frame(len + Time(TICKS / 1000)).max(1);
    let dur = fps.time(fps.frame(at) + frames) - at;
    let mut out = vec![];
    let mut add = |r: TrackRef, stream: u32| {
        let mut c = Clip::new(ClipId(0), Source::Media { id: m.id, stream }, at, dur);
        c.offset = offset;
        c.link = Some(LinkId(m.id.0));
        out.push((r, c));
    };
    if m.kind != MediaKind::Audio {
        add(TrackRef::video(v), 0);
    }
    if m.kind != MediaKind::Image {
        let streams = m.info.audio.len().max(usize::from(m.kind == MediaKind::Audio));
        for k in 0..streams {
            add(TrackRef::audio(a + k), k as u32);
        }
    }
    if out.len() == 1 {
        out[0].1.link = None;
    }
    out
}

/// Puts media on the timeline, one file after another: the marked part of each (`still`: how long
/// pictures are), picture on Vn and sound on An, An+1 ... where n is the number of `track` (or 1).
/// `at` is ignored for Append. While the sequence has no frame rate of its own yet, the first video
/// sets it. Returns the new clips.
pub fn add_media(
    p: &mut Project,
    media: &[MediaId],
    at: Time,
    track: Option<TrackRef>,
    mode: Place,
    still: Time,
) -> Vec<ClipId> {
    let parts: Vec<MediaPart> = media.iter().map(|&id| (id, None)).collect();
    add_parts(p, &parts, at, track, mode, still)
}

/// A file of the project and from where to where in it; None = between its own marks.
pub type MediaPart = (MediaId, Option<(Time, Time)>);

/// Like [`add_media`], with a part of each file.
pub fn add_parts(
    p: &mut Project,
    parts: &[MediaPart],
    at: Time,
    track: Option<TrackRef>,
    mode: Place,
    still: Time,
) -> Vec<ClipId> {
    let part = |&(id, part): &MediaPart| {
        let mut m = p.media(id)?.clone();
        if let Some((from, to)) = part {
            (m.mark_in, m.mark_out) = (Some(from), Some(to));
        }
        Some(m)
    };
    let files: Vec<Media> = parts.iter().filter_map(part).collect();
    if p.seq().fps_open
        && let Some(fps) = files.iter().find(|m| m.kind == MediaKind::Video).and_then(|m| m.info.fps)
    {
        let seq = p.seq_mut();
        seq.fps_open = false;
        if seq.fps != fps {
            seq.fps = fps;
            check(p);
        }
    }
    let n = track.map_or(0, |t| t.index);
    let fps = p.seq().fps;
    let mut c = cx(p);
    let mut new = vec![];
    let mut cursor = fps.round(at.max(Time::ZERO));
    for (i, m) in files.iter().enumerate() {
        let mut clips = media_clips(fps, m, cursor, n, n, still);
        for (_, clip) in &mut clips {
            // one link per file, also when the same file comes twice
            clip.link = clip.link.map(|_| LinkId(i as u64 + 1));
        }
        cursor = clips.first().map_or(cursor, |(_, clip)| clip.end());
        new.extend(clips);
    }
    let ids = c.place(new, mode);
    if !ids.is_empty() {
        c.apply_fills();
    }
    ids
}

/// Puts a clip (a title, a blur box ...) at `at` on top of the picture: on the lowest video track
/// above all pictures shown during it that is free there, or on a new one. `clip.dur` says how long.
pub fn put_over(p: &mut Project, mut clip: Clip, at: Time) -> Option<ClipId> {
    let mut c = cx(p);
    let s = c.q(at.max(Time::ZERO));
    let e = c.at(c.fr(s + clip.dur).max(c.fr(s) + 1));
    (clip.start, clip.dur) = (s, e - s);
    let busy = |t: &Track| t.clips.iter().any(|o| o.start < e && o.end() > s);
    let pictured = |t: &Track| t.clips.iter().any(|o| is_picture(o) && o.start < e && o.end() > s);
    let above = c.seq.video.iter().rposition(pictured).map_or(0, |i| i + 1);
    let free = (above..c.seq.video.len()).find(|&i| !c.seq.video[i].lock && !busy(&c.seq.video[i]));
    let track = free.unwrap_or(c.seq.video.len().max(above));
    c.place(vec![(TrackRef::video(track), clip)], Place::Overwrite).first().copied()
}

/// Puts the marked part of a file into from..to by changing its speed. Returns the new clips.
pub fn fit_to_fill(
    p: &mut Project,
    media: MediaId,
    track: Option<TrackRef>,
    from: Time,
    to: Time,
) -> Vec<ClipId> {
    let Some(m) = p.media(media).cloned() else { return vec![] };
    let fps = p.seq().fps;
    let (from, to) = (fps.round(from.max(Time::ZERO)), fps.round(to));
    if to <= from {
        return vec![];
    }
    let n = track.map_or(0, |t| t.index);
    let mut clips = media_clips(fps, &m, from, n, n, to - from);
    let len = marked(&m, to - from).1;
    for (_, c) in &mut clips {
        c.dur = to - from;
        if m.kind != MediaKind::Image {
            c.speed = (len.0 as f64 / c.dur.0 as f64).clamp(MIN_SPEED, MAX_SPEED);
        }
    }
    cx(p).place(clips, Place::Overwrite)
}
