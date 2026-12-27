//! Repairing a project, e.g. one edited by hand or made by an older version.
use super::*;

/// Whether sequence `from` shows `to`, directly or through others.
fn shows(p: &Project, from: SeqId, to: SeqId, seen: &mut HashSet<SeqId>) -> bool {
    if from == to {
        return true;
    }
    if !seen.insert(from) {
        return false;
    }
    let Some(s) = p.sequence(from) else { return false };
    s.clips().any(|(_, c)| matches!(c.source, Source::Sequence { id } if shows(p, id, to, seen)))
}

/// An id used a second time is replaced.
fn unique(seen: &mut HashSet<u64>, last: &mut u64, id: &mut u64) {
    if *id == 0 || !seen.insert(*id) {
        *last += 1;
        *id = *last;
        seen.insert(*id);
    }
}

/// Makes any project keep the rules of editing: tracks sorted without overlaps, clips on frames and
/// within their files, no references to things that don't exist, every id used once. A project that
/// is in order is not changed.
pub fn check(p: &mut Project) {
    let mut last = p.last_id;
    for s in &p.sequences {
        let ids = s.clips().flat_map(|(_, c)| [c.id.0, c.link.map_or(0, |l| l.0)]);
        let ids = ids.chain(s.all_tracks().map(|(_, t)| t.id.0)).chain(s.markers.iter().map(|m| m.id.0));
        let ids = ids.chain(s.clips().flat_map(|(_, c)| c.masks.iter().map(|m| m.id.0)));
        last = ids.chain([s.id.0]).fold(last, u64::max);
    }
    let files = p.media.iter().map(|m| m.id.0).chain(p.bins.iter().map(|b| b.id.0));
    p.last_id = files.fold(last, u64::max);
    if p.sequences.is_empty() {
        p.add_sequence("Timeline 1", 1920, 1080, Fps::default(), 2, 2);
    }
    let bins: HashSet<BinId> = p.bins.iter().map(|b| b.id).collect();
    for m in &mut p.media {
        m.bin = m.bin.filter(|b| bins.contains(b));
    }
    if p.sequence(p.active).is_none() {
        p.active = p.sequences[0].id;
    }
    // broken references, one at a time so that a ring of sequences loses only one link
    for i in 0..p.sequences.len() {
        let me = p.sequences[i].id;
        let bad: Vec<Source> = p.sequences[i]
            .clips()
            .map(|(_, c)| &c.source)
            .filter(|source| match **source {
                Source::Media { id, .. } => p.media(id).is_none(),
                Source::Sequence { id } => p.sequence(id).is_none() || shows(p, id, me, &mut HashSet::new()),
                _ => false,
            })
            .cloned()
            .collect();
        for (_, t) in p.sequences[i].all_tracks_mut() {
            t.clips.retain(|c| !bad.contains(&c.source));
        }
    }
    let lens = Lens::new(p);
    let mut seen = HashSet::new();
    let mut last = p.last_id;
    for s in &mut p.sequences {
        if s.fps.num == 0 || s.fps.den == 0 {
            s.fps = Fps::default();
        }
        s.width = s.width.clamp(16, 16384);
        s.height = s.height.clamp(16, 16384);
        let fps = s.fps;
        for tracks in [&mut s.video, &mut s.audio] {
            if tracks.is_empty() {
                tracks.push(Track::default());
            }
            for t in tracks {
                unique(&mut seen, &mut last, &mut t.id.0);
                t.clips.sort_by_key(|c| c.start);
                let mut end = 0;
                t.clips.retain_mut(|c| {
                    if !(c.speed.is_finite() && c.speed > 0.0) {
                        c.speed = 1.0;
                    }
                    c.speed = c.speed.clamp(MIN_SPEED, MAX_SPEED);
                    tidy_ramp(&mut c.ramp);
                    let a = fps.frame(fps.round(c.start.max(Time::ZERO)));
                    let b = fps.frame(fps.round(c.start + c.dur.max(Time::ZERO))).max(a + 1);
                    let from = a.max(end);
                    let mut to = b;
                    if from >= to {
                        return false;
                    }
                    if from > a && !c.reversed {
                        c.offset = c.source_after(c.offset, fps.time(from) - fps.time(a));
                    }
                    let start = fps.time(from);
                    if let Some(len) = lens.of(c) {
                        c.offset = c.offset.clamp(Time::ZERO, len);
                        // a frame is the least a clip can be, even of a shorter file
                        let room = |offset: Time| c.timeline_len(offset, len);
                        if fps.time(to) - start > room(c.offset) + fps.frame_dur() {
                            to = fps.frame(start + room(c.offset) + Time(2)).max(from + 1);
                        }
                    }
                    (c.start, c.dur) = (start, fps.time(to) - start);
                    c.fade_in = c.fade_in.clamp(Time::ZERO, c.dur);
                    c.fade_out = c.fade_out.clamp(Time::ZERO, c.dur);
                    for x in [&mut c.trans_in, &mut c.trans_out].into_iter().flatten() {
                        x.dur = x.dur.clamp(Time::ZERO, c.dur);
                    }
                    end = to;
                    unique(&mut seen, &mut last, &mut c.id.0);
                    // copies of a clip may have the same masks, so these only have to differ within it
                    c.masks.retain_mut(Mask::repair);
                    let mut mine = HashSet::new();
                    c.masks.iter_mut().for_each(|m| unique(&mut mine, &mut last, &mut m.id.0));
                    true
                });
            }
        }
        let mut links: HashMap<LinkId, usize> = HashMap::new();
        for (_, t) in s.all_tracks() {
            for l in t.clips.iter().filter_map(|c| c.link) {
                *links.entry(l).or_default() += 1;
            }
        }
        for (_, t) in s.all_tracks_mut() {
            for c in &mut t.clips {
                c.link = c.link.filter(|l| links[l] > 1);
            }
        }
        for m in &mut s.markers {
            unique(&mut seen, &mut last, &mut m.id.0);
            m.t = m.t.max(Time::ZERO);
            m.dur = m.dur.max(Time::ZERO);
        }
        s.markers.sort_by_key(|m| m.t);
        s.mark_in = s.mark_in.map(|t| t.max(Time::ZERO));
        s.mark_out = s.mark_out.map(|t| t.max(Time::ZERO));
        if s.mark_in.zip(s.mark_out).is_some_and(|(a, b)| b <= a) {
            s.mark_out = None;
        }
    }
    p.last_id = last;
}
