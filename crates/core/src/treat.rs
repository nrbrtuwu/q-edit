//! Ready-made sounds for edits: slowed + reverb, sped up, muffled and so on. Each sets the numbers of the group `Treat`,
//! the pitch and, where that is the point of it, the speed.
use crate::{Clip, ClipId, Ease, Group, Key, Param, Project, Prop, Time, TrackKind, edit};

/// One of them.
#[derive(Debug)]
pub struct Treatment {
    pub name: &'static str,
    pub help: &'static str,
    /// Played at this speed like a tape: the pitch changes, too.
    pub speed: Option<f64>,
    pub props: &'static [(Prop, f64)],
}

/// The first one takes everything off again.
pub const TREATMENTS: &[Treatment] = &[
    Treatment { name: "None", help: "The sound as it is in the file.", speed: None, props: &[] },
    Treatment {
        name: "Slowed + reverb",
        help: "Slower and deeper, in a big room. The clip gets longer.",
        speed: Some(0.85),
        props: &[(Prop::Reverb, 38.0), (Prop::Room, 66.0), (Prop::Muffle, 10.0), (Prop::Bass, 20.0)],
    },
    Treatment {
        name: "Sped up",
        help: "Faster and higher, as in nightcore. The clip gets shorter.",
        speed: Some(1.25),
        props: &[],
    },
    Treatment {
        name: "Muffled",
        help: "As if it came from the next room.",
        speed: None,
        props: &[(Prop::Muffle, 68.0)],
    },
    Treatment {
        name: "Phone",
        help: "Like a voice on the phone or an old radio.",
        speed: None,
        props: &[(Prop::Muffle, 36.0), (Prop::Thin, 64.0)],
    },
    Treatment { name: "Bass boosted", help: "Heavy lows.", speed: None, props: &[(Prop::Bass, 65.0)] },
    Treatment {
        name: "Big hall",
        help: "Far away in a very large room.",
        speed: None,
        props: &[(Prop::Reverb, 55.0), (Prop::Room, 85.0)],
    },
    Treatment {
        name: "Echo",
        help: "Repeats itself, each time quieter.",
        speed: None,
        props: &[(Prop::Echo, 50.0), (Prop::EchoTime, 0.33), (Prop::EchoBack, 45.0)],
    },
];

/// Which of TREATMENTS the clip has; None if its numbers are its own.
pub fn treatment_of(clip: &Clip) -> Option<usize> {
    let own = |p: &Prop| p.group() == Group::Treat;
    TREATMENTS.iter().position(|t| {
        clip.pitch == 0.0
            && clip.props.0.keys().filter(|p| own(p)).count() == t.props.len()
            && t.props.iter().all(|(p, v)| clip.props.param(*p) == Param::new(*v))
            && t.speed.map_or(!taped(clip), |s| clip.speed == s && !clip.keep_pitch)
    })
}

/// It has the speed of one of the treatments.
fn taped(clip: &Clip) -> bool {
    !clip.keep_pitch && TREATMENTS.iter().any(|t| t.speed == Some(clip.speed))
}

/// Gives sounds one of TREATMENTS instead of what they had. Where the speed changes, linked pictures change along and
/// what follows moves; a sound of its own (music) leaves everything else where it is.
pub fn treat(p: &mut Project, ids: &[ClipId], t: &Treatment) {
    let of =
        |p: &Project, id: ClipId| p.seq().find(id).filter(|(r, _)| r.kind == TrackKind::Audio).map(|_| id);
    let ids: Vec<ClipId> = ids.iter().filter_map(|&id| of(p, id)).collect();
    for &id in &ids {
        let Some(c) = p.seq_mut().clip_mut(id) else { continue };
        c.props.0.retain(|p, _| p.group() != Group::Treat);
        c.props.0.extend(t.props.iter().map(|&(p, v)| (p, Param::new(v))));
        c.pitch = 0.0;
        let speed = match t.speed {
            Some(s) => Some((s, false)),
            None if taped(c) => Some((1.0, true)),
            None => None,
        };
        if let Some((speed, keep)) = speed {
            let all = edit::linked(p.seq(), &[id]);
            edit::set_speed(p, &all, speed, keep, all.len() > 1);
        }
    }
}

/// Muffled up to `t` and clear from there on, within `over`: what makes the drop of a song hit.
pub fn clear_at(p: &mut Project, ids: &[ClipId], t: Time, over: Time) {
    for &id in ids {
        let Some(c) = p.seq_mut().clip_mut(id).filter(|c| c.start < t && t < c.end()) else { continue };
        let now = c.get(Prop::Muffle, c.start);
        let v = if now > 0.0 { now } else { 68.0 };
        let (from, to) = (c.source_time((t - over).max(c.start)), c.source_time(t));
        let key = |t: Time, v: f64| Key { t, v, ease: Ease::Linear };
        let mut keys = vec![key(from, v), key(to, 0.0)];
        keys.sort_by_key(|k| k.t); // played backwards, the drop comes first in the file
        c.props.0.insert(Prop::Muffle, Param { value: v, keys });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LinkId, Media, MediaId, MediaInfo, MediaKind, Source, TrackRef};

    fn project() -> Project {
        let mut p = Project::new(1920, 1080, Default::default(), 1, 2);
        let info =
            MediaInfo { dur: Time::from_secs(60.0), audio: vec![Default::default()], ..Default::default() };
        p.media.push(Media {
            id: MediaId(900),
            path: "a.mp4".into(),
            rel: None,
            name: "a".into(),
            kind: MediaKind::Video,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            offline: false,
            beats: None,
        });
        for (r, start, link) in [
            (TrackRef::video(0), 0.0, true),
            (TrackRef::audio(0), 0.0, true),
            (TrackRef::video(0), 20.0, false),
            (TrackRef::audio(1), 0.0, false),
        ] {
            let id = ClipId(p.new_id());
            let source = Source::Media { id: MediaId(900), stream: 0 };
            let mut c = Clip::new(id, source, Time::from_secs(start), Time::from_secs(17.0));
            c.link = link.then_some(LinkId(7));
            p.seq_mut().track_mut(r).unwrap().clips.push(c);
        }
        p
    }

    #[test]
    fn a_treatment_is_put_on_and_taken_off() {
        let mut p = project();
        let id = |p: &Project, r: TrackRef, i: usize| p.seq().track(r).unwrap().clips[i].id;
        let (sound, music) = (id(&p, TrackRef::audio(0), 0), id(&p, TrackRef::audio(1), 0));
        let slowed = TREATMENTS.iter().find(|t| t.name == "Slowed + reverb").unwrap();
        treat(&mut p, &[music], slowed);
        let c = p.seq().clip(music).unwrap();
        assert_eq!((c.dur, c.speed, c.keep_pitch), (Time::from_secs(20.0), 0.85, false));
        assert_eq!(TREATMENTS[treatment_of(c).unwrap()].name, slowed.name);
        assert_eq!(p.seq().video[0].clips[1].start, Time::from_secs(20.0), "music pushes nothing away");
        // with its picture: both, and what follows makes room
        treat(&mut p, &[sound], slowed);
        assert_eq!(p.seq().video[0].clips[0].dur, Time::from_secs(20.0));
        assert_eq!(p.seq().video[0].clips[1].start, Time::from_secs(23.0));
        treat(&mut p, &[sound, music], &TREATMENTS[0]);
        assert!(p.seq().clips().all(|(_, c)| c.dur == Time::from_secs(17.0) && c.props.0.is_empty()));
        // a speed of one's own stays
        edit::set_speed(&mut p, &[music], 2.0, true, false);
        treat(&mut p, &[music], &TREATMENTS[3]);
        assert_eq!(p.seq().clip(music).unwrap().speed, 2.0);
        assert_eq!(treatment_of(p.seq().clip(music).unwrap()), Some(3));
    }

    #[test]
    fn muffled_until_the_drop() {
        let mut p = project();
        let id = p.seq().audio[1].clips[0].id;
        clear_at(&mut p, &[id], Time::from_secs(8.0), Time::from_secs(0.1));
        let at = |p: &Project, t: f64| p.seq().clip(id).unwrap().get(Prop::Muffle, Time::from_secs(t));
        assert_eq!((at(&p, 0.0), at(&p, 7.8), at(&p, 8.0), at(&p, 12.0)), (68.0, 68.0, 0.0, 0.0));
        p.seq_mut().clip_mut(id).unwrap().reversed = true;
        clear_at(&mut p, &[id], Time::from_secs(5.0), Time::from_secs(0.1));
        assert_eq!((at(&p, 4.8), at(&p, 5.1)), (68.0, 0.0));
    }
}
