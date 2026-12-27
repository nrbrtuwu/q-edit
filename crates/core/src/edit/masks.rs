//! Masks on clips, and what is built with them.
use super::*;

/// What [`text_behind`] made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Behind {
    pub text: ClipId,
    /// The copy of the clip that only shows what its masks cut out, above the text.
    pub front: ClipId,
}

/// Adds a mask to a clip, below those it has. It gets a fresh id, a colour and a name that tells it from the others.
pub fn add_mask(p: &mut Project, clip: ClipId, mut mask: Mask) -> Option<MaskId> {
    mask.id = MaskId(p.new_id());
    let c = p.seq_mut().clip_mut(clip)?;
    if mask.name.is_empty() {
        let kind = mask.shape.name();
        let free = |n: &usize| !c.masks.iter().any(|m| m.name == format!("{kind} {n}"));
        mask.name = format!("{kind} {}", (1..).find(free).unwrap_or(1));
    }
    mask.color = MASK_COLORS[c.masks.len() % MASK_COLORS.len()];
    let id = mask.id;
    c.masks.push(mask);
    Some(id)
}

/// Puts a text behind what the masks of a clip cut out: the clip loses its masks and shows all of its picture, above it is
/// the text, and above that a copy of the clip with the masks. `text`: one that is already there, above the clip; else
/// `new` is placed for as long as the clip. The three stay together when the clip is moved. A clip with a green screen needs
/// no copy: the text goes right below it.
pub fn text_behind(p: &mut Project, id: ClipId, text: Option<ClipId>, new: Clip) -> Option<Behind> {
    let (at, _) = p.seq().find(id)?;
    let clip = p.seq().clip(id)?.clone();
    let track = |p: &Project, r: TrackRef| p.seq().track(r).cloned();
    let keyed = clip.effects.iter().any(|e| e.on && e.kind == EffectKind::ChromaKey);
    if at.kind != TrackKind::Video || track(p, at)?.lock || !(keyed || clip.masks.iter().any(|m| m.on)) {
        return None;
    }
    if keyed {
        // it is see-through as it is, the text only has to be under it
        let r = insert_track(p, at);
        let old = text.and_then(|t| Some((t, p.seq().clip(t)?.clone())));
        let new = old.map_or(Clip { start: clip.start, dur: clip.dur, ..new }, |(t, c)| {
            delete(p, &[t], false);
            c
        });
        let text = *place(p, vec![(r, new)], Place::Overwrite).first()?;
        return Some(Behind { text, front: id });
    }
    // the track right above, or a new one there if it is taken
    let above = |p: &mut Project, r: TrackRef| {
        let r = TrackRef::video(r.index + 1);
        let taken =
            |t: &Track| t.lock || t.clips.iter().any(|c| c.start < clip.end() && c.end() > clip.start);
        if p.seq().track(r).is_some_and(taken) { insert_track(p, r) } else { r }
    };
    let there = text
        .and_then(|t| Some((t, p.seq().find(t)?.0)))
        .filter(|(_, r)| r.kind == at.kind && r.index > at.index);
    let (text, under) = match there {
        Some(x) => x,
        None => {
            let r = above(p, at);
            let new = Clip { start: clip.start, dur: clip.dur, ..new };
            (*place(p, vec![(r, new)], Place::Overwrite).first()?, r)
        }
    };
    let r = above(p, under);
    let name = format!("{} (cut out)", p.clip_name(&clip));
    let copy = Clip { mask_effects: false, backdrop: Backdrop::None, name: Some(name), ..clip.clone() };
    let front = *place(p, vec![(r, copy)], Place::Overwrite).first()?;
    let link = clip.link.unwrap_or_else(|| LinkId(p.new_id()));
    for i in [id, front, text] {
        let c = p.seq_mut().clip_mut(i)?;
        if i != text || c.link.is_none() {
            c.link = Some(link);
        }
    }
    p.seq_mut().clip_mut(id)?.masks.clear();
    Some(Behind { text, front })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: f64) -> Time {
        Time::from_secs(x)
    }

    /// V1: a colour from 1 to 5 s with a keyframed mask.
    fn project() -> (Project, ClipId) {
        let mut p = Project::new(1920, 1080, Fps::new(25, 1), 2, 1);
        let c = Clip::new(ClipId(0), Source::Solid { color: Color::WHITE }, s(1.0), s(4.0));
        let id = place(&mut p, vec![(TrackRef::video(0), c)], Place::Overwrite)[0];
        let corner = |x, y| MaskPoint::corner((x, y));
        let points = vec![corner(-0.2, -0.2), corner(0.2, -0.2), corner(0.0, 0.3)];
        let mut m = Mask::path(MaskId(0), points.clone());
        for (t, v) in [(0.0, 0.0), (4.0, 40.0)] {
            m.props.param_mut(Prop::MaskX).set_key(s(t), v);
            m.outline_mut()
                .unwrap()
                .set_key(s(t), points.iter().map(|q| q.map(|q| (q.0 + v / 100.0, q.1))).collect());
        }
        add_mask(&mut p, id, m).unwrap();
        (p, id)
    }
    /// Where the mask of the clip at t on a track is.
    fn at(p: &Project, track: usize, t: f64) -> (f64, f64) {
        let c = p.seq().video[track].at(s(t)).unwrap();
        let now = c.masks[0].now(c.source_time(s(t)));
        let MaskForm::Path(points) = &now.form else { panic!() };
        ((now.center.0 * 100.0).round(), (points[2].at.0 * 100.0).round())
    }

    #[test]
    fn masks_stay_with_the_picture_when_clips_are_cut_trimmed_and_sped_up() {
        let (mut p, id) = project();
        assert_eq!(p.seq().clip(id).unwrap().masks[0].name, "Path 1");
        assert_eq!((at(&p, 0, 2.0), at(&p, 0, 4.0)), ((10.0, 10.0), (30.0, 30.0)));
        let right = split(&mut p, s(3.0), None)[0];
        trim(&mut p, id, Edge::Start, s(1.6), Trim::Normal, false);
        assert_eq!((at(&p, 0, 2.0), at(&p, 0, 4.0)), ((10.0, 10.0), (30.0, 30.0)));
        move_clips(&mut p, &[right], s(1.0), (0, 0), Place::Overwrite);
        assert_eq!(at(&p, 0, 5.0), (30.0, 30.0));
        // half as fast: a second later in it is half a second further in the source
        p.seq_mut().clip_mut(right).unwrap().speed = 0.5;
        assert_eq!(at(&p, 0, 5.0), (25.0, 25.0));
    }

    #[test]
    fn attributes_and_names() {
        let (mut p, id) = project();
        let from = p.seq().clip(id).unwrap().clone();
        let mut c = Clip::new(ClipId(0), Source::Adjustment, s(6.0), s(2.0));
        c.offset = s(10.0);
        let to = place(&mut p, vec![(TrackRef::video(1), c)], Place::Overwrite)[0];
        paste_attributes(&mut p, &from, &[to], &Attributes { masks: true, ..Attributes::default() });
        assert_eq!(at(&p, 1, 7.0), (10.0, 10.0));
        add_mask(&mut p, to, Mask::new(MaskId(0), MaskShape::Ellipse));
        add_mask(&mut p, to, Mask::new(MaskId(0), MaskShape::Ellipse));
        let names: Vec<_> = p.seq().clip(to).unwrap().masks.iter().map(|m| m.name.clone()).collect();
        assert_eq!(names, ["Path 1", "Ellipse 1", "Ellipse 2"]);
    }

    #[test]
    fn text_goes_between_a_clip_and_its_cut_out() {
        let (mut p, id) = project();
        let title = Clip::new(ClipId(0), Source::Text(Box::default()), s(0.0), s(1.0));
        // V2 is taken, so the text gets a track of its own
        let other = Clip::new(ClipId(0), Source::Solid { color: Color::BLACK }, s(4.0), s(4.0));
        let other = place(&mut p, vec![(TrackRef::video(1), other)], Place::Overwrite)[0];
        let b = text_behind(&mut p, id, None, title.clone()).unwrap();
        let s1 = p.seq();
        let row = |id| s1.find(id).unwrap().0.index;
        assert_eq!([row(id), row(b.text), row(b.front), row(other)], [0, 1, 2, 3]);
        let (c, front) = (s1.clip(id).unwrap(), s1.clip(b.front).unwrap());
        assert_eq!((c.masks.len(), front.masks.len(), front.start, front.dur), (0, 1, s(1.0), s(4.0)));
        assert!(c.link.is_some() && c.link == front.link && c.link == s1.clip(b.text).unwrap().link);
        // without masks there is nothing to cut out
        assert_eq!(text_behind(&mut p, id, None, title), None);
        let mut q = p.clone();
        check(&mut q);
        assert_eq!(p, q);
    }

    #[test]
    fn a_text_that_is_there_already_is_used() {
        let (mut p, id) = project();
        let title = Clip::new(ClipId(0), Source::Text(Box::default()), s(2.0), s(1.0));
        let text = place(&mut p, vec![(TrackRef::video(1), title.clone())], Place::Overwrite)[0];
        let b = text_behind(&mut p, id, Some(text), title).unwrap();
        assert_eq!((b.text, p.seq().video.len()), (text, 3));
        assert_eq!(p.seq().clip(text).unwrap().start, s(2.0));
    }

    #[test]
    fn a_green_screen_gets_the_text_below_it() {
        let (mut p, id) = project();
        let c = p.seq_mut().clip_mut(id).unwrap();
        c.masks.clear();
        c.effects.push(Effect::new(EffectKind::ChromaKey));
        let text = Clip::new(ClipId(0), Source::Text(Box::default()), Time::ZERO, s(1.0));
        let b = text_behind(&mut p, id, None, text).unwrap();
        assert_eq!(b.front, id);
        let (below, above) = (p.seq().find(b.text).unwrap().0, p.seq().find(id).unwrap().0);
        assert_eq!((below.index + 1, p.seq().clip(b.text).unwrap().dur), (above.index, s(4.0)));
    }
}
