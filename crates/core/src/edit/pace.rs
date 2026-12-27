//! How fast transitions and animations go.
use super::*;

/// Changes the transitions of these clips and of the sound linked to them, or all there are (None). Each stays as long as
/// its clips allow, and sound keeps its crossfade whatever kind the picture gets. Returns how many there are.
pub fn change_transitions(p: &mut Project, ids: Option<&[ClipId]>, f: impl Fn(&mut Transition)) -> usize {
    let c = cx(p);
    let ids = ids.map(|ids| c.linked_set(ids.iter().copied()));
    let frame = c.fps.frame_dur();
    let mut n = 0;
    for (r, t) in c.seq.all_tracks_mut().filter(|(_, t)| !t.lock) {
        // how long the clip is that each one follows on
        let mut before: Option<(Time, Time)> = None;
        for clip in &mut t.clips {
            let follows = before.filter(|b| b.0 == clip.start).map(|b| b.1);
            before = Some((clip.end(), clip.dur));
            if ids.as_ref().is_some_and(|ids| !ids.contains(&clip.id)) {
                continue;
            }
            for (x, most) in [
                (&mut clip.trans_in, follows.unwrap_or(clip.dur).min(clip.dur)),
                (&mut clip.trans_out, clip.dur),
            ] {
                let Some(x) = x else { continue };
                let kind = x.kind;
                f(x);
                x.dur = x.dur.clamp(frame, most.max(frame));
                if r.kind == TrackKind::Audio {
                    x.kind = kind;
                }
                n += 1;
            }
        }
    }
    n
}

/// Makes the animations of clips faster (above 1) or slower: their keyframes move closer to the first one or away from
/// it. Returns for how many clips there was something to do.
pub fn stretch_keys(p: &mut Project, ids: &[ClipId], speed: f64) -> usize {
    if !(speed.is_finite() && speed > 0.0) {
        return 0;
    }
    let mut c = cx(p);
    let mut n = 0;
    for (_, clip) in c.open_clips_mut().filter(|(_, c)| ids.contains(&c.id)) {
        let turned = clip.reversed;
        let effects = clip.effects.iter_mut().flat_map(|e| &mut e.params);
        let mut params: Vec<&mut Param> =
            clip.props.0.values_mut().chain(effects).filter(|p| p.keys.len() > 1).collect();
        let times = params.iter().flat_map(|p| &p.keys).map(|k| k.t);
        // a clip that runs backwards meets the last one first
        let Some(first) = (if turned { times.max() } else { times.min() }) else { continue };
        for p in &mut params {
            p.keys.iter_mut().for_each(|k| k.t = first + (k.t - first).scale(1.0 / speed));
            p.keys.dedup_by_key(|k| k.t);
        }
        n += 1;
    }
    n
}
