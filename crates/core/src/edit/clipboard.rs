//! Copy, paste and paste attributes.
use super::*;
use serde::{Deserialize, Serialize};

/// Copied clips. Their starts count from the earliest one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clipboard {
    pub clips: Vec<Copied>,
    /// The files the clips use, so that they can be pasted into another project.
    pub media: Vec<Media>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Copied {
    pub kind: TrackKind,
    pub track: usize,
    pub clip: Clip,
}

/// Which settings paste_attributes() takes over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attributes {
    /// Position, zoom, rotation, flipping.
    pub transform: bool,
    pub crop: bool,
    /// Opacity, blend mode, backdrop.
    pub composite: bool,
    pub color: bool,
    pub effects: bool,
    pub masks: bool,
    pub speed: bool,
    /// Volume, pan, equalizer, voice cleaning.
    pub sound: bool,
    /// Fades and transitions.
    pub fades: bool,
    /// Everything about text but the words.
    pub text_style: bool,
    /// Smooth slow motion and motion blur.
    pub motion: bool,
}

impl Attributes {
    pub const ALL: Attributes = Attributes {
        transform: true,
        crop: true,
        composite: true,
        color: true,
        effects: true,
        masks: true,
        speed: true,
        sound: true,
        fades: true,
        text_style: true,
        motion: true,
    };
}

/// Copies clips of the active sequence.
pub fn copy(p: &Project, ids: &[ClipId]) -> Clipboard {
    let picked: Vec<(TrackRef, &Clip)> = p.seq().clips().filter(|(_, c)| ids.contains(&c.id)).collect();
    let first = picked.iter().map(|(_, c)| c.start).min().unwrap_or_default();
    let mut out = Clipboard::default();
    for (r, c) in picked {
        let mut clip = c.clone();
        clip.start -= first;
        clip.fill = false;
        if let Some(m) = p.media_of(c)
            && !out.media.iter().any(|o| o.id == m.id)
        {
            out.media.push(m.clone());
        }
        out.clips.push(Copied { kind: r.kind, track: r.index, clip });
    }
    out
}

/// Puts copied clips in at `at`, on the tracks they came from; `track` moves those of its kind so
/// that the lowest of them lands there. Files the project lacks are added to its media.
pub fn paste(
    p: &mut Project,
    from: &Clipboard,
    at: Time,
    mode: Place,
    track: Option<TrackRef>,
) -> Vec<ClipId> {
    let mut ids = HashMap::new();
    for m in &from.media {
        let have = match p.media(m.id) {
            Some(o) if o.path == m.path => Some(m.id),
            _ => p.media.iter().find(|o| o.path == m.path).map(|o| o.id),
        };
        let id = have.unwrap_or_else(|| {
            let id = MediaId(p.new_id());
            p.media.push(Media { id, bin: None, ..m.clone() });
            id
        });
        ids.insert(m.id, id);
    }
    let low = track.and_then(|t| from.clips.iter().filter(|c| c.kind == t.kind).map(|c| c.track).min());
    let mut new = vec![];
    let active = p.active;
    let at = p.seq().fps.round(at.max(Time::ZERO));
    for copied in &from.clips {
        let mut clip = copied.clip.clone();
        match &mut clip.source {
            Source::Media { id, .. } => match ids.get(id) {
                Some(new) => *id = *new,
                None if p.media(*id).is_none() => continue,
                None => {}
            },
            Source::Sequence { id } if *id == active || p.sequence(*id).is_none() => continue,
            _ => {}
        }
        let mut index = copied.track;
        if let (Some(t), Some(low)) = (track, low)
            && t.kind == copied.kind
        {
            index = index - low + t.index;
        }
        clip.start += at;
        new.push((TrackRef { kind: copied.kind, index }, clip));
    }
    cx(p).place(new, mode)
}

/// Gives the target clips the chosen settings of `from`. Picture settings go to clips on video
/// tracks, sound settings to clips on audio tracks. Keyframes keep their distance from the start.
pub fn paste_attributes(p: &mut Project, from: &Clip, targets: &[ClipId], which: &Attributes) {
    if which.speed {
        set_speed(p, targets, from.speed, from.keep_pitch, false);
        // the points keep their distance from the clip's start, as keyframes do
        set_ramp(p, targets, false, |c| {
            let by = c.offset - from.offset;
            from.ramp.iter().map(|k| SpeedPoint { at: k.at + by, ..*k }).collect()
        });
    }
    let mut c = cx(p);
    for (r, clip) in c.open_clips_mut().filter(|(_, c)| targets.contains(&c.id)) {
        let video = r.kind == TrackKind::Video;
        let shift = clip.offset - from.offset;
        let groups: [(bool, &[Group]); 6] = [
            (video && which.transform, &[Group::Transform]),
            (video && which.crop, &[Group::Crop]),
            (video && which.composite, &[Group::Composite]),
            (video && which.color, &[Group::Color, Group::Wheels, Group::Detail]),
            (!video && which.sound, &[Group::Sound, Group::Equalizer, Group::Treat]),
            (video && which.motion, &[Group::Motion]),
        ];
        for (_, groups) in groups.iter().filter(|g| g.0) {
            clip.props.0.retain(|p, _| !groups.contains(&p.group()));
            for (prop, param) in from.props.0.iter().filter(|(p, _)| groups.contains(&p.group())) {
                let mut param = param.clone();
                for k in &mut param.keys {
                    k.t += shift;
                }
                clip.props.0.insert(*prop, param);
            }
        }
        if video && which.transform {
            (clip.flip_h, clip.flip_v) = (from.flip_h, from.flip_v);
        }
        if video && which.composite {
            (clip.blend, clip.backdrop) = (from.blend, from.backdrop);
        }
        if video && which.effects {
            clip.effects = from.effects.clone();
            for k in clip.effects.iter_mut().flat_map(|e| &mut e.params).flat_map(|p| &mut p.keys) {
                k.t += shift;
            }
        }
        if video && which.motion {
            (clip.between, clip.blur_of) = (from.between, from.blur_of);
        }
        if video && which.masks {
            (clip.masks, clip.mask_effects) = (from.masks.clone(), from.mask_effects);
            clip.masks.iter_mut().for_each(|m| m.shift_keys(shift));
        }
        if !video && which.sound {
            (clip.clean_voice, clip.pitch) = (from.clean_voice, from.pitch);
        }
        if which.fades {
            (clip.fade_in, clip.fade_out) = (from.fade_in, from.fade_out);
            (clip.trans_in, clip.trans_out) = (from.trans_in, from.trans_out);
        }
        if which.text_style
            && let (Some(style), Some(text)) = (from.text(), clip.text_mut())
        {
            *text = Text {
                text: std::mem::take(&mut text.text),
                words: std::mem::take(&mut text.words),
                caption: text.caption,
                ..style.clone()
            };
        }
    }
    c.tidy();
}
