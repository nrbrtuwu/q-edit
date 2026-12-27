//! Hits, speed on the beat and edits cut to a song.
use super::tests::{MUSIC, VIDEO, project, s};
use super::*;

const FPS: Fps = Fps::new(30, 1);

fn beats(at: &[f64]) -> Vec<Beat> {
    at.iter().map(|&t| Beat { t: s(t), strength: 1.0 }).collect()
}

fn one(speed: f64) -> (Project, ClipId) {
    let mut p = project(FPS);
    let id = add_media(&mut p, &[VIDEO], Time::ZERO, None, Place::Overwrite, s(5.0))[0];
    set_speed(&mut p, &[id], speed, true, false);
    (p, id)
}

fn zoom(p: &Project, id: ClipId) -> Vec<f64> {
    let c = p.seq().clip(id).unwrap();
    (0..FPS.frame(c.dur)).map(|f| c.get(Prop::Zoom, FPS.time(f))).collect()
}

#[test]
fn a_hit_jumps_on_its_frame_and_leaves_nothing_behind() {
    for reversed in [false, true] {
        let (mut p, id) = one(2.0);
        if reversed {
            reverse(&mut p, &[id]);
        }
        p.seq_mut().clip_mut(id).unwrap().props.set(Prop::Zoom, Time::ZERO, 110.0);
        assert_eq!(add_hit(&mut p, &[id], s(1.0), Hit::Zoom, 1.0, s(0.4)), 1);
        let z = zoom(&p, id);
        assert!((z[30] - 143.0).abs() < 1e-9, "{}", z[30]);
        assert!(z[31] < z[30] && z[36] > z[37] && z[36] < 120.0, "{:?}", &z[28..44]);
        for f in (0..30).chain(42..z.len()) {
            assert!((z[f] - 110.0).abs() < 1e-9, "{reversed} {f}: {}", z[f]);
        }
        // again at the same place: on top
        add_hit(&mut p, &[id], s(1.0), Hit::Zoom, 1.0, s(0.4));
        assert!((zoom(&p, id)[30] - 185.9).abs() < 1e-6);
        assert!((zoom(&p, id)[42] - 110.0).abs() < 1e-9);
    }
}

#[test]
fn hits_in_any_order_keep_their_height() {
    let (mut p, id) = one(1.0);
    for t in [2.0, 1.0, 1.5, 2.5] {
        add_hit(&mut p, &[id], s(t), Hit::Zoom, 1.0, s(0.8));
    }
    let z = zoom(&p, id);
    for f in [30, 45, 60, 75] {
        assert!((129.99..150.0).contains(&z[f]), "{f}: {}", z[f]);
        assert!(z[f] > z[f - 1] + 15.0 && z[f] > z[f + 1], "{f}: {:?}", &z[f - 2..f + 3]);
    }
    assert_eq!((z[28], z[99], z[200]), (100.0, 100.0, 100.0));
}

#[test]
fn what_was_animated_stays_animated() {
    use Ease::*;
    for ease in [Linear, In, Out, InOut, Bezier([0.7, 0.1, 0.2, 1.4])] {
        let (mut p, id) = one(1.0);
        let param = p.seq_mut().clip_mut(id).unwrap().props.param_mut(Prop::Zoom);
        param.keys = vec![Key { t: s(0.5), v: 100.0, ease }, Key { t: s(4.0), v: 200.0, ease }];
        let before = zoom(&p, id);
        add_hit(&mut p, &[id], s(2.0), Hit::Zoom, 1.0, s(0.5));
        add_hit(&mut p, &[id], s(3.0), Hit::Zoom, 1.0, s(0.2));
        let after = zoom(&p, id);
        for f in 0..before.len() {
            let hit = (60..75).contains(&f) || (90..96).contains(&f);
            assert!(hit || (before[f] - after[f]).abs() < 1e-3, "{ease:?} {f}: {} {}", before[f], after[f]);
        }
        assert!((after[60] - before[60] * 1.3).abs() < 1e-6);
    }
}

#[test]
fn every_kind_uses_what_there_is() {
    let (mut p, id) = one(1.0);
    for (i, h) in HITS.iter().enumerate() {
        assert_eq!(h.hit as usize, i);
        for t in [1.0, 2.0] {
            assert_eq!(add_hit(&mut p, &[id], s(t), h.hit, 1.0, s(0.3)), 1);
        }
    }
    let c = p.seq().clip(id).unwrap();
    // one effect of a kind is enough for any number of hits, and it rests at nothing
    assert_eq!(c.effects.len(), 6);
    for e in &c.effects {
        assert_eq!((e.params[0].at(s(0.5)), e.params[0].at(s(1.5)), e.params[0].at(s(5.0))), (0.0, 0.0, 0.0));
        assert!(e.params[0].at(s(1.0)) > 0.0);
    }
    // an effect that somebody set up is left alone
    let (mut p, id) = one(1.0);
    let own = Effect::new(EffectKind::Glow);
    p.seq_mut().clip_mut(id).unwrap().effects.push(own.clone());
    add_hit(&mut p, &[id], s(1.0), Hit::Glow, 1.0, s(0.3));
    let c = p.seq().clip(id).unwrap();
    assert_eq!((c.effects.len(), &c.effects[0]), (2, &own));
    // nothing on locked tracks or beside the clip
    assert_eq!(add_hit(&mut p, &[id], s(11.0), Hit::Zoom, 1.0, s(0.3)), 0);
    p.seq_mut().video[0].lock = true;
    assert_eq!(add_hit(&mut p, &[id], s(1.0), Hit::Zoom, 1.0, s(0.3)), 0);
    assert_eq!(seen_at(&p, s(1.0)), None);
}

#[test]
fn slow_on_the_beat_and_fast_between() {
    let v = Velocity::default();
    for reversed in [false, true] {
        let (mut p, id) = one(1.0);
        let end = trim(&mut p, id, Edge::End, s(4.0), Trim::Normal, false);
        assert_eq!(end, Some(s(4.0)));
        if reversed {
            reverse(&mut p, &[id]);
        }
        let shown = p.seq().clip(id).unwrap().source_time(Time::ZERO);
        add_hit(&mut p, &[id], s(2.5), Hit::Zoom, 1.0, s(0.3));
        assert_eq!(speed_on_beats(&mut p, &[id], &beats(&[0.5, 1.5, 2.5, 3.5]), &v), 1);
        let c = p.seq().clip(id).unwrap().clone();
        assert_eq!((c.start, c.dur), (Time::ZERO, s(4.0)));
        for (t, speed) in [(0.0, 2.0), (0.5, 0.4), (1.0, 2.0), (1.5, 0.4), (2.0, 2.0), (3.5, 0.4), (4.0, 2.0)]
        {
            assert!((c.speed_at(s(t)) - speed).abs() < 0.01, "{reversed} {t}: {}", c.speed_at(s(t)));
        }
        if !reversed {
            assert_eq!(c.source_time(Time::ZERO), shown);
        }
        let (a, b) = (c.offset, c.source_end());
        assert!(a >= Time::ZERO && b <= s(10.0) && (b - a - s(4.8)).abs() < s(0.001), "{a:?} {b:?}");
        // the hit is still on its beat, and the sound does the same
        assert!((c.get(Prop::Zoom, s(2.5)) - 130.0).abs() < 0.1, "{}", c.get(Prop::Zoom, s(2.5)));
        let sound = &p.seq().audio[0].clips[0];
        assert_eq!((&sound.ramp, sound.offset, sound.dur), (&c.ramp, c.offset, c.dur));
        // once more changes nothing
        let was = p.clone();
        speed_on_beats(&mut p, &[id], &beats(&[0.5, 1.5, 2.5, 3.5]), &v);
        assert_eq!(p.seq().clip(id).unwrap().offset, was.seq().clip(id).unwrap().offset);
    }
}

#[test]
fn a_file_that_is_too_short_is_played_slower() {
    let (mut p, id) = one(1.0);
    let v = Velocity { on_beat: 2.0, between: 4.0, sound: false };
    let all: Vec<f64> = (0..20).map(|i| i as f64 * 0.5).collect();
    assert_eq!(speed_on_beats(&mut p, &[id], &beats(&all), &v), 1);
    let c = p.seq().clip(id).unwrap();
    assert_eq!((c.dur, c.offset), (s(10.0), Time::ZERO));
    assert!(c.source_end() <= s(10.0) && c.source_end() > s(9.99), "{:?}", c.source_end());
    assert!((c.speed_at(s(0.25)) / c.speed_at(s(0.5)) - 2.0).abs() < 0.01);
    assert!(p.seq().audio[0].clips[0].ramp.is_empty());
    assert_eq!(speed_on_beats(&mut p, &[id], &beats(&[20.0]), &v), 0);
}

/// 120 beats a minute from 0.25 s on, the drop at 8.25 s.
fn with_song() -> (Project, ClipId) {
    let mut p = project(FPS);
    let id = add_media(&mut p, &[MUSIC], Time::ZERO, None, Place::Overwrite, s(5.0))[0];
    let all = (0..119).map(|i| Beat { t: s(0.25 + i as f64 * 0.5), strength: 0.7 }).collect();
    let b = Beats { bpm: 120.0, beats: all, drops: vec![s(8.25)], ..Default::default() };
    set_beats(&mut p, MUSIC, Some(b));
    (p, id)
}

#[test]
fn beats_follow_their_clip() {
    let (mut p, id) = with_song();
    assert_eq!(song(&p, s(0.0), s(10.0)).map(|c| c.id), Some(id));
    let at = |p: &Project, r, a: f64, b: f64| -> Vec<f64> {
        beat_times(p, r, p.seq().clip(id), s(a), s(b))
            .iter()
            .map(|b| (b.t.secs() * 100.0).round() / 100.0)
            .collect()
    };
    assert_eq!(at(&p, Rhythm::Every, 1.0, 2.5), [1.27, 1.77, 2.27]);
    move_clips(&mut p, &[id], s(1.0), (0, 0), Place::Overwrite);
    assert_eq!(at(&p, Rhythm::Fourth, 0.0, 4.0), [1.27, 3.27]);
    set_speed(&mut p, &[id], 2.0, true, false);
    assert_eq!(at(&p, Rhythm::Every, 0.0, 2.0), [1.13, 1.37, 1.63, 1.87]);
    // twice as fast is where they are heard now, and the drop too
    assert_eq!(at(&p, Rhythm::Drop, 0.0, 9.0), [5.13]);
    add_marker(&mut p, s(3.0), "");
    assert_eq!(at(&p, Rhythm::Marker, 0.0, 9.0), [3.0]);
}

#[test]
fn an_edit_is_cut_on_the_beat() {
    let (mut p, song) = with_song();
    let lively = Lively {
        rate: 10.0,
        moves: (0..100).map(|i| if (60..80).contains(&i) { 1.0 } else { 0.1 }).collect(),
        cuts: vec![s(7.0)],
    };
    let other = MediaId(904);
    p.media.push(Media {
        id: other,
        info: MediaInfo { dur: s(1.0), ..p.media[0].info.clone() },
        ..p.media[0].clone()
    });
    let shots: Vec<Shot> =
        [VIDEO, other, MediaId(902)].iter().map(|&m| Shot::of(p.media(m).unwrap()).unwrap()).collect();
    let mut shots = shots;
    shots[0].lively = Some(lively);
    let (from, to) = (Time::ZERO, s(15.0));
    let picked = beat_times(&p, Rhythm::Mixed, p.seq().clip(song), from, to);
    let how = BeatCut {
        cuts: cuts_at(&picked, from, to, s(0.3)),
        beats: beat_times(&p, Rhythm::Every, p.seq().clip(song), from, to),
        accents: beat_times(&p, Rhythm::Strong, p.seq().clip(song), from, to),
        velocity: Some(Velocity::default()),
        hits: vec![Hit::Zoom, Hit::Shake],
        strength: 1.0,
        shuffle: Some(7),
        sound: true,
        fill: true,
    };
    // something is on the first track already
    put_over(&mut p, Clip::new(ClipId(0), Source::Solid { color: Color::BLACK }, from, s(1.0)), s(3.0));
    let ids = cut_to_beat(&mut p, &shots, &how, 0);
    assert_eq!(p.seq().video[0].clips.len(), 1);
    let clips = &p.seq().video[1].clips;
    assert_eq!((clips.len(), ids.len()), (how.cuts.len() - 1, how.cuts.len() - 1));
    assert_eq!((clips[0].start, clips[clips.len() - 1].end()), (from, to));
    for (w, cut) in clips.windows(2).zip(&how.cuts[1..]) {
        assert_eq!((w[0].end(), w[1].start), (*cut, *cut));
        assert_ne!(w[0].source, w[1].source);
        if let Some(len) = p.media_of(&w[1]).map(|m| m.info.dur).filter(|d| *d > Time::ZERO) {
            assert!(w[1].offset >= Time::ZERO && w[1].source_end() <= len, "{:?}", w[1]);
            assert!((w[1].speed_at(w[1].start) - w[1].speed_at(w[1].end())).abs() < 0.02);
        }
        // hits are on the first of each bar, which here is always a cut
        let z = w[1].get(Prop::Zoom, w[1].start);
        assert!(z > 100.0 || how.accents.iter().all(|a| a.t != w[1].start), "{z}");
    }
    // the first shot of the long file is where the most happens, but not across the cut in it
    let first = clips.iter().find(|c| c.media() == Some(VIDEO)).unwrap();
    assert!((6.5..7.3).contains(&first.source_end().secs()), "{:?}", first.source_end());
    assert_eq!(
        p.seq().audio[1].clips.iter().filter(|c| c.link.is_some()).count(),
        clips.iter().filter(|c| c.link.is_some()).count()
    );
    let mut q = p.clone();
    check(&mut q);
    assert_eq!(p, q, "it keeps all rules of editing");
}
