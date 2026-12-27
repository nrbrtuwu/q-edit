use super::clips::edge_time;
use super::*;

pub(super) fn s(x: f64) -> Time {
    Time::from_secs(x)
}

const V1: TrackRef = TrackRef::video(0);
const V2: TrackRef = TrackRef::video(1);
const A1: TrackRef = TrackRef::audio(0);
const A2: TrackRef = TrackRef::audio(1);
pub(super) const VIDEO: MediaId = MediaId(901);
const IMAGE: MediaId = MediaId(902);
pub(super) const MUSIC: MediaId = MediaId(903);

pub(super) fn project(fps: Fps) -> Project {
    let mut p = Project::new(1920, 1080, fps, 3, 3);
    for (id, kind, dur, streams) in [
        (VIDEO, MediaKind::Video, 10.0, 1),
        (IMAGE, MediaKind::Image, 0.0, 0),
        (MUSIC, MediaKind::Audio, 60.0, 1),
    ] {
        let info = MediaInfo {
            dur: s(dur),
            width: 1920,
            height: 1080,
            fps: (kind == MediaKind::Video).then_some(fps),
            audio: vec![AudioStream::default(); streams],
            ..MediaInfo::default()
        };
        p.media.push(Media {
            id,
            path: format!("{}.bin", id.0).into(),
            rel: None,
            name: id.0.to_string(),
            kind,
            info,
            bin: None,
            label: Label::None,
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        });
    }
    p.last_id = 1000;
    p
}

fn add(p: &mut Project, m: MediaId, at: f64, track: TrackRef, mode: Place) -> Vec<ClipId> {
    add_media(p, &[m], s(at), Some(track), mode, s(5.0))
}

/// Three 10 s videos in a row on V1 / A1 and music under them on A2.
fn timeline() -> (Project, Vec<Vec<ClipId>>) {
    let mut p = project(Fps::new(30, 1));
    let clips = (0..3).map(|i| add(&mut p, VIDEO, 10.0 * i as f64, V1, Place::Overwrite)).collect();
    add(&mut p, MUSIC, 0.0, A2, Place::Overwrite);
    (p, clips)
}

/// (start, end, offset) of the clips of a track, in seconds.
fn spans(p: &Project, r: TrackRef) -> Vec<(f64, f64, f64)> {
    let round = |t: Time| (t.secs() * 1000.0).round() / 1000.0;
    let clips = &p.seq().track(r).unwrap().clips;
    clips.iter().map(|c| (round(c.start), round(c.end()), round(c.offset))).collect()
}

fn clip(p: &Project, id: ClipId) -> &Clip {
    p.seq().clip(id).unwrap()
}

#[test]
fn media_go_on_their_tracks_and_set_the_frame_rate() {
    let mut p = project(Fps::new(30, 1));
    p.media_mut(VIDEO).unwrap().info.fps = Some(Fps::new(60, 1));
    p.media_mut(VIDEO).unwrap().info.audio = vec![AudioStream::default(); 2];
    let ids = add_media(&mut p, &[IMAGE, VIDEO], Time::ZERO, None, Place::Append, s(5.0));
    assert_eq!((ids.len(), p.seq().fps, p.seq().fps_open), (4, Fps::new(60, 1), false));
    assert_eq!(spans(&p, V1), [(0.0, 5.0, 0.0), (5.0, 15.0, 0.0)]);
    assert_eq!(spans(&p, A2), [(5.0, 15.0, 0.0)]);
    assert_eq!(linked(p.seq(), &[ids[1]]).len(), 3);
    assert_eq!(clip(&p, ids[0]).link, None);
    // the marks of the source viewer are used
    let m = p.media_mut(VIDEO).unwrap();
    (m.mark_in, m.mark_out) = (Some(s(2.0)), Some(s(4.0)));
    add(&mut p, VIDEO, 0.0, V1, Place::Insert);
    assert_eq!(spans(&p, V1), [(0.0, 2.0, 2.0), (2.0, 7.0, 0.0), (7.0, 17.0, 0.0)]);
}

#[test]
fn overwrite_cuts_what_is_there_and_locked_tracks_stay() {
    let (mut p, _) = timeline();
    let music = p.seq().track(A2).unwrap().clone();
    p.seq_mut().track_mut(A2).unwrap().lock = true;
    add(&mut p, IMAGE, 4.0, V1, Place::Overwrite);
    assert_eq!(spans(&p, V1)[..3], [(0.0, 4.0, 0.0), (4.0, 9.0, 0.0), (9.0, 10.0, 9.0)]);
    assert!(add(&mut p, MUSIC, 0.0, A2, Place::Overwrite).is_empty());
    insert_time(&mut p, s(1.0), s(1.0));
    delete(&mut p, &[music.clips[0].id], true);
    clear_range(&mut p, Time::ZERO, s(99.0), None);
    assert_eq!(p.seq().track(A2).unwrap().clips, music.clips);
}

#[test]
fn put_over_goes_above_the_picture() {
    let (mut p, _) = timeline();
    let solid = |dur| Clip::new(ClipId(0), Source::Adjustment, Time::ZERO, s(dur));
    let a = put_over(&mut p, solid(5.0), s(2.0)).unwrap();
    let b = put_over(&mut p, solid(5.0), s(2.0)).unwrap();
    let c = put_over(&mut p, solid(5.0), s(40.0)).unwrap();
    let track = |p: &Project, id| p.seq().find(id).unwrap().0.index;
    assert_eq!((track(&p, a), track(&p, b), track(&p, c)), (1, 2, 0));
}

#[test]
fn split_keeps_pairs_and_ends() {
    let (mut p, ids) = timeline();
    let c = p.seq_mut().clip_mut(ids[0][0]).unwrap();
    (c.fade_in, c.fade_out) = (s(1.0), s(1.0));
    let right = split(&mut p, s(4.0), Some(&ids[0]));
    assert_eq!(right.len(), 2);
    assert_eq!(linked(p.seq(), &[right[0]]).len(), 2);
    assert_eq!(linked(p.seq(), &ids[0][..1]).len(), 2);
    assert_eq!((clip(&p, ids[0][0]).fade_in, clip(&p, ids[0][0]).fade_out), (s(1.0), Time::ZERO));
    assert_eq!((clip(&p, right[0]).fade_in, clip(&p, right[0]).fade_out), (Time::ZERO, s(1.0)));
    assert_eq!(clip(&p, right[0]).offset, s(4.0));
    // without a list: everything under the playhead
    assert_eq!(split(&mut p, s(15.0), None).len(), 3);
}

#[test]
fn ripple_delete_takes_the_time_out_of_every_track() {
    let (mut p, ids) = timeline();
    add_marker(&mut p, s(25.0), "end");
    delete(&mut p, &ids[1], true);
    assert_eq!(spans(&p, V1), [(0.0, 10.0, 0.0), (10.0, 20.0, 0.0)]);
    assert_eq!(spans(&p, A2), [(0.0, 60.0, 0.0)], "music that plays on stays whole");
    assert_eq!(p.seq().markers[0].t, s(15.0));
    // a title over another picture goes, but the picture under it stays
    let (mut p, _) = timeline();
    let top = add(&mut p, IMAGE, 2.0, V2, Place::Overwrite);
    delete(&mut p, &top, true);
    assert_eq!(spans(&p, V1).len(), 3);
    assert_eq!(p.seq().end(), s(60.0));
}

#[test]
fn lift_extract_keep_and_gaps() {
    let (mut p, _) = timeline();
    (p.seq_mut().mark_in, p.seq_mut().mark_out) = (Some(s(5.0)), Some(s(15.0)));
    let mut q = p.clone();
    assert!(lift(&mut q));
    assert_eq!(spans(&q, V1), [(0.0, 5.0, 0.0), (15.0, 20.0, 5.0), (20.0, 30.0, 0.0)]);
    assert!(close_gap(&mut q, V1, s(7.0)));
    assert_eq!(spans(&q, V1)[1], (5.0, 10.0, 5.0));
    assert!(!lift(&mut q));
    let mut q = p.clone();
    assert!(keep_only(&mut q));
    assert_eq!(spans(&q, V1), [(0.0, 5.0, 5.0), (5.0, 10.0, 0.0)]);
    assert!(extract(&mut p));
    assert_eq!(spans(&p, V1), [(0.0, 5.0, 0.0), (5.0, 10.0, 5.0), (10.0, 20.0, 0.0)]);
    let mut p = project(Fps::new(30, 1));
    add(&mut p, IMAGE, 2.0, V1, Place::Overwrite);
    add(&mut p, IMAGE, 20.0, V2, Place::Overwrite);
    close_all_gaps(&mut p);
    assert_eq!((spans(&p, V1)[0].0, spans(&p, V2)[0].0), (0.0, 5.0));
}

#[test]
fn trims_stop_at_files_and_neighbours() {
    let (mut p, ids) = timeline();
    let first = ids[0][0];
    // normal: the neighbour is in the way, the file has no more
    assert_eq!(trim(&mut p, first, Edge::End, s(14.0), Trim::Normal, false), Some(s(10.0)));
    trim(&mut p, first, Edge::Start, s(3.0), Trim::Normal, false);
    assert_eq!((spans(&p, V1)[0], spans(&p, A1)[0]), ((3.0, 10.0, 3.0), (3.0, 10.0, 3.0)));
    trim(&mut p, first, Edge::Start, Time::ZERO, Trim::Normal, true);
    assert_eq!((spans(&p, V1)[0].0, spans(&p, A1)[0].0), (0.0, 3.0));
    let limits = clip_limits(&p, first).unwrap();
    assert_eq!((limits.start_min, limits.end_max), (Time::ZERO, s(10.0)));
}

#[test]
fn ripple_and_roll() {
    let (mut p, ids) = timeline();
    let second = ids[1][0];
    trim(&mut p, second, Edge::End, s(16.0), Trim::Ripple, false);
    assert_eq!(spans(&p, V1), [(0.0, 10.0, 0.0), (10.0, 16.0, 0.0), (16.0, 26.0, 0.0)]);
    assert_eq!(spans(&p, A1), spans(&p, V1));
    trim(&mut p, second, Edge::Start, s(12.0), Trim::Ripple, false);
    assert_eq!(spans(&p, V1), [(0.0, 10.0, 0.0), (10.0, 14.0, 2.0), (14.0, 24.0, 0.0)]);
    // growing again, at both ends, as far as the file goes
    trim(&mut p, second, Edge::Start, s(1.0), Trim::Ripple, false);
    trim(&mut p, second, Edge::End, s(99.0), Trim::Ripple, false);
    assert_eq!(spans(&p, V1), [(0.0, 10.0, 0.0), (10.0, 20.0, 0.0), (20.0, 30.0, 0.0)]);
    assert_eq!(spans(&p, A1), spans(&p, V1));
    // roll: the cut moves, the total doesn't, as far as both files have something to show
    trim(&mut p, second, Edge::End, s(17.0), Trim::Roll, false);
    assert_eq!(spans(&p, V1)[1], (10.0, 20.0, 0.0), "nothing before the start of the next file");
    trim(&mut p, ids[2][0], Edge::Start, s(23.0), Trim::Ripple, false);
    trim(&mut p, second, Edge::End, s(17.0), Trim::Roll, false);
    assert_eq!(spans(&p, V1)[1], (10.0, 17.0, 0.0));
    assert_eq!(spans(&p, V1)[2], (17.0, 27.0, 0.0));
    assert_eq!(spans(&p, A1), spans(&p, V1));
}

#[test]
fn slip_slide_and_trim_to_the_playhead() {
    let (mut p, ids) = timeline();
    for id in [ids[0][0], ids[1][0], ids[2][0]] {
        let (from, to) = (clip(&p, id).start + s(2.0), clip(&p, id).end() - s(2.0));
        trim(&mut p, id, Edge::Start, from, Trim::Normal, false);
        trim(&mut p, id, Edge::End, to, Trim::Normal, false);
    }
    slip(&mut p, ids[1][0], s(5.0), false);
    assert_eq!((spans(&p, V1)[1], spans(&p, A1)[1]), ((12.0, 18.0, 4.0), (12.0, 18.0, 4.0)));
    let (mut p, ids) = timeline();
    trim(&mut p, ids[0][0], Edge::End, s(8.0), Trim::Ripple, false);
    trim(&mut p, ids[2][0], Edge::Start, s(20.0), Trim::Ripple, false);
    assert_eq!(spans(&p, V1), [(0.0, 8.0, 0.0), (8.0, 18.0, 0.0), (18.0, 26.0, 2.0)]);
    slide(&mut p, ids[1][0], s(1.0), false);
    assert_eq!(spans(&p, V1), [(0.0, 9.0, 0.0), (9.0, 19.0, 0.0), (19.0, 26.0, 3.0)]);
    assert_eq!(spans(&p, A1), spans(&p, V1));
    let mut q = p.clone();
    assert_eq!(trim_to(&mut q, s(12.0), Edge::Start, Some(&ids[1]), false), Some(s(12.0)));
    assert_eq!(spans(&q, V1)[1], (12.0, 19.0, 3.0));
    assert_eq!(trim_to(&mut p, s(12.0), Edge::Start, Some(&ids[1]), true), Some(s(9.0)));
    assert_eq!(spans(&p, V1)[1], (9.0, 16.0, 3.0));
    assert_eq!(p.seq().track(A2).unwrap().clips.len(), 1);
}

#[test]
fn speed_reverse_and_replace() {
    let (mut p, ids) = timeline();
    set_speed(&mut p, &ids[0], 2.0, false, true);
    assert_eq!(spans(&p, V1), [(0.0, 5.0, 0.0), (5.0, 15.0, 0.0), (15.0, 25.0, 0.0)]);
    set_speed(&mut p, &ids[0], 0.5, true, true);
    assert_eq!(spans(&p, V1)[0], (0.0, 20.0, 0.0));
    assert_eq!(spans(&p, A1)[1], (20.0, 30.0, 0.0));
    set_speed(&mut p, &ids[1], 0.5, true, false);
    assert_eq!(spans(&p, V1)[1], (20.0, 30.0, 0.0), "stops at the next clip");
    reverse(&mut p, &ids[2]);
    trim(&mut p, ids[2][0], Edge::End, s(36.0), Trim::Normal, false);
    assert_eq!(spans(&p, V1)[2], (30.0, 36.0, 4.0));
    replace_media(&mut p, &ids[2], MUSIC);
    assert_eq!(clip(&p, ids[2][0]).media(), Some(VIDEO));
    assert_eq!(clip(&p, ids[2][1]).media(), Some(MUSIC));
}

#[test]
fn speed_that_changes_within_a_clip() {
    let (mut p, ids) = timeline();
    let slow = |c: &Clip| vec![SpeedPoint::new(c.offset, 1.0), SpeedPoint::new(c.offset + s(10.0), 0.25)];
    set_ramp(&mut p, &ids[0], true, slow);
    // 10 s at 0.625 on average; what follows makes room, the sound goes along
    assert_eq!(spans(&p, V1), [(0.0, 16.0, 0.0), (16.0, 26.0, 0.0), (26.0, 36.0, 0.0)]);
    assert_eq!(spans(&p, A1), spans(&p, V1));
    let c = clip(&p, ids[0][0]).clone();
    assert_eq!(c.source_end(), s(10.0));
    assert!((c.speed_at(s(8.0)) - 0.625).abs() < 1e-6);
    // a point that is added changes nothing, wherever it is on an even change
    let even: Vec<SpeedPoint> = c.ramp.iter().map(|k| SpeedPoint { to: Glide::Linear, ..*k }).collect();
    let even = Clip { ramp: even, ..c.clone() };
    assert_eq!((even.source_end(), even.source_time(s(8.0))), (s(10.0), s(6.5)));
    let (ramp, i) = with_point(&even, s(4.0));
    assert_eq!((ramp.len(), i), (3, 1));
    let more = Clip { ramp, ..even.clone() };
    for n in 0..=160 {
        let t = s(n as f64 / 10.0);
        assert!((more.source_time(t) - even.source_time(t)).abs() <= Time(2), "{n}");
    }
    // cut in the middle of the change, both sides show what they showed
    let mut q = p.clone();
    let right = split(&mut q, s(7.0), None);
    trim(&mut q, ids[0][0], Edge::Start, s(2.0), Trim::Normal, false);
    for n in 20..160 {
        let t = s(n as f64 / 10.0);
        let now = q.seq().video[0].at(t).unwrap();
        assert!((now.source_time(t) - c.source_time(t)).abs() < Time(100), "{n}");
    }
    assert!(right.iter().any(|&i| clip(&q, i).offset == c.source_time(s(7.0))));
    // slipping stops at the ends of the file
    slip(&mut q, ids[0][0], s(-99.0), false);
    assert!(clip(&q, ids[0][0]).offset <= Time(2));
    // twice as fast, all of it
    set_speed(&mut p, &ids[0], 2.0, true, true);
    assert_eq!((spans(&p, V1)[0], clip(&p, ids[0][0]).source_end()), ((0.0, 8.0, 0.0), s(10.0)));
    let from = clip(&p, ids[0][0]).clone();
    paste_attributes(&mut p, &from, &ids[1], &Attributes::ALL);
    assert_eq!((spans(&p, V1)[1], clip(&p, ids[1][0]).ramp.len()), ((8.0, 16.0, 0.0), 2));
    set_ramp(&mut p, &ids[0], true, |_| vec![]);
    assert_eq!(spans(&p, V1)[0], (0.0, 5.0, 0.0));
    // backwards, "speed up" still begins slowly
    reverse(&mut p, &ids[2]);
    set_ramp(&mut p, &ids[2], true, |c| RampShape::SpeedUp.for_clip(c));
    let c = clip(&p, ids[2][0]);
    assert!(c.speed_at(c.start) < 0.51 && c.speed_at(c.end()) > 2.9);
}

#[test]
fn move_duplicate_link() {
    let (mut p, ids) = timeline();
    move_clips(&mut p, &ids[0], s(40.0), (1, 0), Place::Overwrite);
    assert_eq!(spans(&p, V2), [(40.0, 50.0, 0.0)]);
    assert_eq!(spans(&p, A1).last(), Some(&(40.0, 50.0, 0.0)));
    move_clips(&mut p, &ids[0], s(-99.0), (-9, 0), Place::Overwrite);
    assert_eq!(spans(&p, V1)[0], (0.0, 10.0, 0.0));
    let copy = duplicate(&mut p, &ids[0], s(50.0), (0, 0), Place::Overwrite);
    assert_eq!((copy.len(), linked(p.seq(), &copy[..1]).len()), (2, 2));
    detach_audio(&mut p, &copy[..1]);
    assert_eq!(linked(p.seq(), &copy[..1]).len(), 1);
    link(&mut p, &copy);
    set_on(&mut p, &copy, false);
    assert!(!clip(&p, copy[1]).on && linked(p.seq(), &copy[..1]).len() == 2);
}

#[test]
fn clipboard_and_attributes() {
    let (mut p, ids) = timeline();
    let c = p.seq_mut().clip_mut(ids[0][0]).unwrap();
    c.props.set(Prop::Zoom, Time::ZERO, 150.0);
    c.fade_in = s(1.0);
    let board = copy(&p, &ids[0]);
    let json = serde_json::to_string(&board).unwrap();
    let board: Clipboard = serde_json::from_str(&json).unwrap();
    let new = paste(&mut p, &board, s(40.0), Place::Overwrite, Some(TrackRef::video(2)));
    assert_eq!(p.seq().find(new[0]).unwrap().0, TrackRef::video(2));
    let mut other = Project::new(1280, 720, Fps::new(25, 1), 1, 1);
    assert_eq!(paste(&mut other, &board, s(1.0), Place::Insert, None).len(), 2);
    assert_eq!(other.media.len(), 1);
    let from = clip(&p, ids[0][0]).clone();
    paste_attributes(&mut p, &from, &ids[1], &Attributes { transform: true, ..Attributes::default() });
    assert_eq!(clip(&p, ids[1][0]).props.at(Prop::Zoom, Time::ZERO), 150.0);
    assert_eq!(clip(&p, ids[1][0]).fade_in, Time::ZERO);
    assert!(clip(&p, ids[1][1]).props.0.is_empty());
}

#[test]
fn nest_and_unnest() {
    let (mut p, ids) = timeline();
    let before = (spans(&p, V1), spans(&p, A1));
    let all: Vec<ClipId> = ids[..2].concat();
    let n = nest(&mut p, &all, "Intro").unwrap();
    assert_eq!(spans(&p, V1), [(0.0, 20.0, 0.0), (20.0, 30.0, 0.0)]);
    assert_eq!(linked(p.seq(), &[n]).len(), 2);
    assert_eq!(p.sequences[1].video[0].clips.len(), 2);
    assert_eq!(unnest(&mut p, n).len(), 4);
    assert_eq!((spans(&p, V1), spans(&p, A1)), before);
}

#[test]
fn freeze_fit_transitions_and_frame() {
    let (mut p, ids) = timeline();
    let still = freeze(&mut p, ids[0][0], s(4.0), IMAGE, s(2.0)).unwrap();
    assert_eq!(spans(&p, V1)[..3], [(0.0, 4.0, 0.0), (4.0, 6.0, 0.0), (6.0, 12.0, 4.0)]);
    assert_eq!((clip(&p, still).media(), p.seq().end()), (Some(IMAGE), s(62.0)));
    let new = fit_to_fill(&mut p, VIDEO, None, s(40.0), s(45.0));
    assert_eq!((clip(&p, new[0]).speed, clip(&p, new[0]).dur), (2.0, s(5.0)));
    assert_eq!(add_transition_at(&mut p, s(11.9), Some(V1), TransitionKind::Iris, s(1.0)), 2);
    let cut: Vec<&Clip> = p.seq().clips().filter(|(_, c)| c.trans_in.is_some()).map(|x| x.1).collect();
    assert_eq!(cut.iter().map(|c| c.start).collect::<Vec<_>>(), [s(12.0), s(12.0)]);
    assert_eq!(cut[1].trans_in.unwrap().kind, TransitionKind::Dissolve);
    let first = cut[0].id;
    remove_transitions(&mut p, &[first]);
    assert_eq!(add_transition(&mut p, &ids[2], TransitionKind::Iris, s(99.0)), 2);
    assert_eq!(clip(&p, ids[2][0]).trans_in.unwrap().dur, s(10.0));
    p.seq_mut().clip_mut(still).unwrap().props.set(Prop::PosX, Time::ZERO, 100.0);
    set_frame(&mut p, 960, 540);
    assert_eq!(clip(&p, still).props.at(Prop::PosX, Time::ZERO), 50.0);
}

#[test]
fn templates_fill() {
    let mut p = project(Fps::new(30, 1));
    let logo = add(&mut p, IMAGE, 0.0, V2, Place::Overwrite);
    p.seq_mut().clip_mut(logo[0]).unwrap().fill = true;
    add(&mut p, VIDEO, 0.0, V1, Place::Overwrite);
    assert_eq!(spans(&p, V2), [(0.0, 10.0, 0.0)]);
    trim(&mut p, logo[0], Edge::End, s(3.0), Trim::Normal, false);
    assert!(!clip(&p, logo[0]).fill);
}

#[test]
fn tracks_markers_and_finding() {
    let (mut p, ids) = timeline();
    assert_eq!(add_track(&mut p, TrackKind::Video), TrackRef::video(3));
    insert_track(&mut p, V1);
    assert_eq!(p.seq().find(ids[0][0]).unwrap().0, V2);
    move_track(&mut p, V2, 0);
    rename_track(&mut p, V1, Some(" Main "));
    assert_eq!(p.seq().video[0].name.as_deref(), Some("Main"));
    assert!(remove_track(&mut p, V2));
    let m = add_marker(&mut p, s(65.0), "");
    add_marker(&mut p, s(12.0), "Middle");
    assert_eq!(add_marker(&mut p, s(12.0), "again").0, p.seq().markers[0].id.0);
    assert_eq!(next_marker(p.seq(), s(12.0)).unwrap().id, m);
    assert_eq!(prev_marker(p.seq(), s(12.0)), None);
    change_marker(&mut p, m, |m| m.t = s(3.0));
    p.seq_mut().mark_in = Some(s(2.0));
    assert_eq!(chapters(p.seq()), "0:00 Start\n0:01 Part 2\n0:10 Middle");
    remove_marker(&mut p, m);
    remove_all_markers(&mut p);
    let points = snap_points(p.seq(), Some(s(7.0)), &ids[1]);
    assert_eq!(snap(s(7.1), &points, s(0.2)), Some(s(7.0)));
    assert_eq!(snap(s(15.0), &points, s(0.2)), None);
    assert_eq!((next_cut(p.seq(), s(10.0)), prev_cut(p.seq(), s(10.0))), (Some(s(20.0)), Some(Time::ZERO)));
    delete(&mut p, &ids[1], false);
    assert_eq!(gap_at(p.seq(), V1, s(11.0)), Some((s(10.0), s(20.0))));
    assert_eq!(gap_at(p.seq(), V1, s(21.0)), None);
}

#[test]
fn check_repairs() {
    let (mut p, ids) = timeline();
    let good = p.clone();
    check(&mut p);
    assert_eq!(p.seq(), good.seq());
    let seq = p.active;
    let t = &mut p.seq_mut().video[0];
    t.clips[0].dur = s(12.5);
    t.clips[1].start += Time(7);
    t.clips[2].source = Source::Sequence { id: seq };
    let mut extra = t.clips[1].clone();
    extra.source = Source::Media { id: MediaId(5), stream: 0 };
    t.clips.push(extra);
    t.clips.reverse();
    p.seq_mut().audio[0].clips[0].id = ids[0][0];
    p.last_id = 0;
    check(&mut p);
    assert_eq!(spans(&p, V1), [(0.0, 10.0, 0.0), (10.0, 20.0, 0.0)]);
    invariants(&p, "check");
}

// ---------------------------------------------------------------- random operations

fn invariants(p: &Project, what: &str) {
    let lens = Lens::new(p);
    let mut ids = HashSet::new();
    for seq in &p.sequences {
        let fps = seq.fps;
        for (r, t) in seq.all_tracks() {
            let mut end = Time::ZERO;
            for c in &t.clips {
                let at = format!("{what}: {} {c:?}", r.code());
                assert!(ids.insert(c.id), "id twice, {at}");
                assert!(c.start >= end, "overlap or unsorted, {at}");
                assert!((fps.round(c.start) - c.start).abs() <= Time(1), "start off the frames, {at}");
                assert!((fps.round(c.end()) - c.end()).abs() <= Time(1), "end off the frames, {at}");
                assert!(c.dur >= fps.frame_dur() - Time(1), "shorter than a frame, {at}");
                assert!(c.fade_in <= c.dur && c.fade_out <= c.dur, "fade, {at}");
                if let Some(len) = lens.of(c)
                    && !matches!(c.source, Source::Sequence { .. })
                {
                    let used = c.source_end();
                    let most = len + c.source_after(len, fps.frame_dur()) - len;
                    assert!(c.offset >= Time::ZERO, "before the file, {at}");
                    assert!(used <= most + Time(1000), "past the file, {at}");
                }
                end = c.end();
            }
        }
    }
}

/// Linked clips of the same file show the same moment of it at the same time.
fn in_step(p: &Project, what: &str) {
    let mut seen: HashMap<(LinkId, MediaId), Time> = HashMap::new();
    for (_, c) in p.seq().clips() {
        if let (Some(l), Some(m)) = (c.link, c.media()) {
            let zero = c.start - c.offset;
            let other = *seen.entry((l, m)).or_insert(zero);
            assert!((zero - other).abs() < Time(1000), "{what}: out of step {c:?}");
        }
    }
}

struct Random(u64);
impl Random {
    fn n(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
    fn time(&mut self, from: i64, to: i64) -> Time {
        Time((from * 100 + self.n((to - from) as u64 * 100) as i64) * TICKS / 100)
    }
}

/// `sync`: leave out what may rightly put a video and its sound out of step.
fn random_run(seed: u64, fps: Fps, steps: usize, sync: bool) {
    let mut r = Random(seed);
    let mut p = project(fps);
    p.seq_mut().fps_open = false;
    let mut log = String::new();
    for step in 0..steps {
        if step % 300 == 0 {
            p = project(fps);
            p.seq_mut().fps_open = false;
        }
        let all: Vec<ClipId> = p.seq().clips().map(|x| x.1.id).collect();
        let one = all.get(r.n(all.len() as u64) as usize).copied().unwrap_or_default();
        let two = all.get(r.n(all.len() as u64) as usize).copied().unwrap_or_default();
        let ids = linked(p.seq(), &[one]);
        let mut pair = linked(p.seq(), &[one, two]);
        pair.sort();
        let end = p.seq().end().secs() as i64 + 5;
        let t = r.time(0, end);
        let kind = [Trim::Normal, Trim::Ripple, Trim::Roll][r.n(3) as usize];
        let edge = [Edge::Start, Edge::End][r.n(2) as usize];
        let mode = [Place::Overwrite, Place::Insert, Place::Append][r.n(3) as usize];
        let track =
            TrackRef { kind: [TrackKind::Video, TrackKind::Audio][r.n(2) as usize], index: r.n(3) as usize };
        let media = [VIDEO, VIDEO, IMAGE, MUSIC][r.n(4) as usize];
        if r.n(40) == 0 {
            let t = r.n(3) as usize;
            if let Some(t) = p.seq_mut().video.get_mut(t) {
                t.lock = !t.lock && !sync;
            }
        }
        let locked: Vec<Track> = p.seq().all_tracks().filter(|x| x.1.lock).map(|x| x.1.clone()).collect();
        let many = all.len() > 60;
        let op = if many { 2 } else { r.n(if sync { 20 } else { 24 }) };
        log = format!("seed {seed} step {step} op {op} {kind:?} {edge:?} {mode:?} {track:?} after [{log}]");
        log.truncate(150);
        match op {
            0 | 1 => drop(add_media(&mut p, &[media], t, Some(track), mode, r.time(1, 8))),
            2 => {
                let extra = all.iter().copied().filter(|_| many && r.n(3) == 0).collect::<Vec<_>>();
                let ids = linked(p.seq(), &[ids, extra].concat());
                delete(&mut p, &ids, r.n(2) == 0);
            }
            3 => drop(split(&mut p, t, (r.n(2) == 0).then_some(&ids[..]))),
            4 => move_clips(&mut p, &pair, r.time(-10, 10), (r.n(3) as i32 - 1, r.n(3) as i32 - 1), mode),
            5 => drop(duplicate(&mut p, &pair, r.time(-10, 10), (r.n(3) as i32 - 1, 0), mode)),
            6 | 7 => {
                let to = p.seq().clip(one).map_or(t, |c| edge_time(c, edge)) + r.time(-8, 8);
                // where linked clips don't start and end together, a ripple can't always keep them in step
                let mut at = HashMap::new();
                let ragged = p.seq().clips().any(|(_, c)| {
                    c.link.is_some_and(|l| *at.entry(l).or_insert((c.start, c.end())) != (c.start, c.end()))
                });
                let kind = if sync && ragged && kind == Trim::Ripple { Trim::Normal } else { kind };
                trim(&mut p, one, edge, to, kind, false);
            }
            8 => slip(&mut p, one, r.time(-8, 8), false),
            9 => slide(&mut p, one, r.time(-8, 8), false),
            10 => drop(trim_to(&mut p, t, edge, (r.n(2) == 0).then_some(&ids[..]), r.n(2) == 0)),
            11 => insert_time(&mut p, t, r.time(0, 4)),
            12 => {
                p.seq_mut().mark_in = Some(t);
                p.seq_mut().mark_out = Some(t + r.time(0, 6));
                [lift, extract, keep_only][if r.n(10) == 0 { 2 } else { r.n(2) as usize }](&mut p);
            }
            13 => drop(close_gap(&mut p, track, t)),
            14 => close_all_gaps(&mut p),
            15 => {
                let board = copy(&p, &pair);
                paste(&mut p, &board, t, mode, (r.n(2) == 0).then_some(track));
            }
            16 => drop(freeze(&mut p, one, t, IMAGE, r.time(1, 3))),
            17 => drop(add_transition(&mut p, &ids, TransitionKind::Dissolve, r.time(0, 2))),
            18 => {
                if r.n(3) == 0 {
                    nest(&mut p, &pair, "Nest");
                } else {
                    unnest(&mut p, one);
                }
            }
            19 => {
                add_marker(&mut p, t, "m");
            }
            20 => {
                set_speed(&mut p, &ids, [0.25, 0.5, 1.0, 1.5, 2.0, 7.3][r.n(6) as usize], true, r.n(2) == 0);
                if r.n(3) > 0 {
                    let shape = RampShape::ALL[r.n(9) as usize].0;
                    set_ramp(&mut p, &ids, r.n(2) == 0, |c| shape.for_clip(c));
                }
            }
            21 => reverse(&mut p, &ids),
            22 => replace_media(&mut p, &ids, media),
            _ => {
                let a = r.n(2) == 0;
                trim(&mut p, one, edge, t, kind, a);
                slip(&mut p, two, t, true);
                slide(&mut p, one, r.time(-5, 5), true);
            }
        }
        invariants(&p, &log);
        for t in &locked {
            let now = p.seq().all_tracks().find(|x| x.1.id == t.id).map(|x| x.1);
            assert_eq!(now, Some(t), "locked track changed, {log}");
        }
        if sync {
            in_step(&p, &log);
        }
    }
}

#[test]
fn random_operations_keep_the_rules() {
    random_run(1, Fps::new(30, 1), 4000, false);
    random_run(2, Fps::new(30000, 1001), 4000, false);
    random_run(3, Fps::new(60, 1), 3000, true);
    random_run(4, Fps::new(25, 1), 3000, true);
}

#[test]
fn transitions_and_keyframes_get_another_speed() {
    let (mut p, ids) = timeline();
    for id in &ids {
        add_transition(&mut p, id, TransitionKind::Iris, s(1.0));
    }
    set_speed(&mut p, &ids[1], 20.0, true, false); // half a second is left of it
    let ins = |p: &Project| -> Vec<(f64, TransitionKind)> {
        let clips = p.seq().clips().filter_map(|(_, c)| c.trans_in);
        clips.map(|t| ((t.dur.secs() * 100.0).round() / 100.0, t.kind)).collect()
    };
    let n = change_transitions(&mut p, None, |t| (t.dur, t.kind) = (s(2.0), TransitionKind::DipWhite));
    assert_eq!(n, 6);
    let kinds: HashSet<TransitionKind> =
        p.seq().audio[0].clips.iter().filter_map(|c| Some(c.trans_in?.kind)).collect();
    assert!(!kinds.contains(&TransitionKind::DipWhite), "sound keeps its crossfade");
    let all = ins(&p);
    assert!(all.iter().any(|x| x.0 == 0.5) && all.iter().any(|x| x.0 == 2.0), "as long as fits: {all:?}");
    change_transitions(&mut p, Some(&ids[0][..1]), |t| t.dur = s(0.1));
    let first = |p: &Project, r: TrackRef| p.seq().track(r).unwrap().clips[0].trans_in.unwrap().dur;
    assert_eq!((first(&p, V1), first(&p, A1)), (s(0.1), s(0.1)), "with its sound");
    assert_eq!(ins(&p).iter().filter(|x| x.0 == 0.1).count(), 2);

    // twice as fast, from the first keyframe on
    let id = ids[0][0];
    let c = p.seq_mut().clip_mut(id).unwrap();
    let zoom = c.props.param_mut(Prop::Zoom);
    [(1.0, 100.0), (2.0, 150.0), (5.0, 120.0)].iter().for_each(|k| zoom.set_key(s(k.0), k.1));
    c.props.param_mut(Prop::Rotation).set_key(s(3.0), 10.0);
    let times = |p: &Project| -> Vec<Time> {
        p.seq().clip(id).unwrap().props.param(Prop::Zoom).keys.iter().map(|k| k.t).collect()
    };
    assert_eq!(stretch_keys(&mut p, &ids[0], 2.0), 1);
    assert_eq!(times(&p), [s(1.0), s(1.5), s(3.0)]);
    p.seq_mut().clip_mut(id).unwrap().reversed = true;
    stretch_keys(&mut p, &ids[0], 0.5);
    assert_eq!(times(&p), [s(-1.0), s(0.0), s(3.0)], "backwards the last one comes first");
}
