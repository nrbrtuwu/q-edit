//! Muffled, echo, reverb and the like in the mix: the same wherever playing starts, across cuts, and without clicks.
use qedit_audio::*;
use qedit_core::*;
use qedit_media::{PcmKey, Sound};
use std::sync::Arc;

type Fun = fn(i64) -> f32;

struct Fake(Fun);
impl Sound for Fake {
    fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool {
        for (i, o) in out.iter_mut().enumerate() {
            let n = at + i as i64;
            *o = [if (0..1_440_000).contains(&n) { (self.0)(n) } else { 0.0 }; 2];
        }
        true
    }
    fn wait(&self, _: i64) {}
    fn len(&self) -> Option<i64> {
        Some(1_440_000)
    }
}

fn mixer(p: &Project) -> Mixer {
    let mut m = Mixer::new(Arc::new(|k: &PcmKey| {
        let f: Fun = match k.path.to_str().unwrap() {
            "low" => |n| ((n % 48_000) as f32 * std::f32::consts::TAU * 60.0 / 48_000.0).sin() * 0.2,
            "mid" => |n| ((n % 48_000) as f32 * std::f32::consts::TAU * 1000.0 / 48_000.0).sin() * 0.2,
            "high" => |n| ((n % 48_000) as f32 * std::f32::consts::TAU * 9000.0 / 48_000.0).sin() * 0.2,
            // short notes with pauses, as in music
            _ => |n| {
                let t = (n % 12_000) as f32;
                let hz = [220.0, 330.0, 277.0, 440.0][(n / 12_000 % 4) as usize];
                (t * std::f32::consts::TAU * hz / 48_000.0).sin()
                    * 0.3
                    * (-t / 3000.0).exp()
                    * (t / 200.0).min(1.0)
            },
        };
        Arc::new(Fake(f)) as Arc<dyn Sound>
    }));
    m.set(Arc::new(p.clone()), p.active);
    m
}

fn secs(s: f64) -> Time {
    Time::from_secs(s)
}

fn put(p: &mut Project, name: &str, start: f64, dur: f64, props: &[(Prop, f64)]) -> ClipId {
    let id = MediaId(p.new_id());
    let info = MediaInfo { dur: secs(30.0), audio: vec![AudioStream::default()], ..Default::default() };
    p.media.push(Media {
        id,
        path: name.into(),
        rel: None,
        name: name.into(),
        kind: MediaKind::Audio,
        info,
        bin: None,
        label: Label::None,
        mark_in: None,
        mark_out: None,
        proxy: None,
        offline: false,
        beats: None,
    });
    let clip = ClipId(p.new_id());
    let mut c = Clip::new(clip, Source::Media { id, stream: 0 }, secs(start), secs(dur));
    for (prop, v) in props {
        c.props.set(*prop, Time::ZERO, *v);
    }
    p.seq_mut().audio[0].clips.push(c);
    clip
}

fn project() -> Project {
    Project::new(1920, 1080, Fps::new(30, 1), 1, 2)
}

fn render(m: &mut Mixer, from: f64, len: f64) -> Vec<[f32; 2]> {
    let at = (from * 48_000.0) as i64;
    let mut out = vec![[0.0; 2]; (len * 48_000.0) as usize];
    for (i, part) in out.chunks_mut(480).enumerate() {
        assert!(m.mix(at + i as i64 * 480, part, None));
    }
    out
}

fn rms(x: &[[f32; 2]]) -> f32 {
    (x.iter().flatten().map(|v| v * v).sum::<f32>() / x.len() as f32 / 2.0).sqrt()
}
fn off(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs())).fold(0.0, f32::max)
}

const SPACE: &[(Prop, f64)] = &[
    (Prop::Reverb, 60.0),
    (Prop::Room, 60.0),
    (Prop::Echo, 60.0),
    (Prop::EchoTime, 0.35),
    (Prop::Bass, 40.0),
];

#[test]
fn filters_take_away_what_they_say() {
    let level = |name: &str, props: &[(Prop, f64)]| {
        let mut p = project();
        put(&mut p, name, 0.0, 10.0, props);
        20.0 * (rms(&render(&mut mixer(&p), 3.0, 1.0)) / (0.2 / 2f32.sqrt())).log10()
    };
    let muffled = &[(Prop::Muffle, 68.0)];
    let got = ["low", "mid", "high"].map(|n| level(n, muffled));
    assert!(got[0].abs() < 0.5 && got[1] < -8.0 && got[2] < -60.0, "{got:?}");
    let thin = &[(Prop::Thin, 64.0)];
    assert!(level("low", thin) < -45.0 && level("mid", thin).abs() < 1.0 && level("high", thin).abs() < 0.5);
    let bass = &[(Prop::Bass, 100.0)];
    let (low, mid) = (level("low", bass), level("mid", bass));
    assert!((6.0..12.5).contains(&low) && mid.abs() < 1.5, "{low} {mid}");
}

#[test]
fn sounds_the_same_wherever_playing_starts() {
    let mut p = project();
    let id = put(&mut p, "notes", 0.5, 12.0, SPACE);
    edit::add_marker(&mut p, secs(6.0), "");
    clear_at(&mut p, &[id], secs(6.0), secs(0.5));
    let whole = render(&mut mixer(&p), 0.0, 14.0);
    for from in [3.0, 5.8, 9.0, 12.7] {
        let part = render(&mut mixer(&p), from, 1.0);
        let a = (from * 48_000.0) as usize;
        let d = off(&part, &whole[a..a + 48_000]);
        assert!(d < 0.002, "from {from}: {d}");
    }
    // and after a jump in the same mixer
    let mut m = mixer(&p);
    render(&mut m, 9.0, 0.5);
    assert!(off(&render(&mut m, 3.0, 1.0), &whole[144_000..192_000]) < 0.002);
}

#[test]
fn a_cut_changes_nothing_and_the_end_rings_out() {
    let mut p = project();
    let mut props = SPACE.to_vec();
    props.push((Prop::Muffle, 40.0));
    put(&mut p, "notes", 0.0, 6.0, &props);
    let whole = render(&mut mixer(&p), 0.0, 8.0);
    let after = |t: f64| rms(&whole[(t * 48_000.0) as usize..][..4800]);
    assert!(after(6.05) > 0.01 && after(7.5) > 0.0005, "{} {}", after(6.05), after(7.5));
    edit::split(&mut p, secs(2.0), None);
    edit::split(&mut p, secs(3.1), None);
    assert_eq!(p.seq().audio[0].clips.len(), 3);
    // bass drives a little, which isn't the same for two halves as for the whole
    let d = off(&render(&mut mixer(&p), 0.0, 8.0), &whole);
    assert!(d < 0.004, "{d}");
    // nothing after the tail
    assert_eq!(rms(&render(&mut mixer(&p), 25.0, 0.5)), 0.0);
}

/// Sound styles go with a speed curve: filters and reverb come after it, wherever playing starts.
#[test]
fn a_changing_speed_keeps_its_style() {
    let point = |at: f64, speed: f64| SpeedPoint { at: secs(at), speed, to: Glide::Smooth };
    let make = |name: &str, keep: bool, props: &[(Prop, f64)]| {
        let mut p = project();
        let id = put(&mut p, name, 0.0, 6.0, props);
        let c = p.seq_mut().clip_mut(id).unwrap();
        (c.ramp, c.keep_pitch) = (vec![point(1.0, 2.0), point(4.0, 0.5), point(7.0, 1.0)], keep);
        p
    };
    let level = |p: &Project| rms(&render(&mut mixer(p), 2.0, 1.0));
    for keep in [true, false] {
        let muffled = &[(Prop::Muffle, 68.0)];
        let (low, high) = (level(&make("low", keep, muffled)), level(&make("high", keep, muffled)));
        assert!(low > 0.1 && high < low * 0.02, "{keep}: {low} {high}");
        let p = make("notes", keep, SPACE);
        let whole = render(&mut mixer(&p), 0.0, 8.0);
        assert!(rms(&whole[290_400..295_200]) > 0.002, "{keep}: rings out after its end");
        for from in [1.5, 4.2] {
            let part = render(&mut mixer(&p), from, 1.0);
            let same = &whole[(from * 48_000.0) as usize..][..48_000];
            // with the pitch kept, the pieces it is put together from may be others: as loud, not the same
            let (a, b) = (rms(&part), rms(same));
            assert!((a / b - 1.0).abs() < 0.2, "{keep} from {from}: {a} {b}");
            assert!(keep || off(&part, same) < 0.003, "from {from}: {}", off(&part, same));
        }
    }
}

/// The sharpest corner in a sound: clicks have much sharper ones than notes.
fn corner(x: &[[f32; 2]]) -> f32 {
    x.windows(3).map(|w| (w[0][0] - 2.0 * w[1][0] + w[2][0]).abs()).fold(0.0, f32::max)
}

#[test]
fn edits_and_keyframes_are_not_heard_as_clicks() {
    let mut p = project();
    let id = put(&mut p, "mid", 0.0, 20.0, &[]);
    let plain = corner(&render(&mut mixer(&p), 1.0, 0.5));
    let mut m = mixer(&p);
    let mut worst = 0.0f32;
    render(&mut m, 1.0, 0.5);
    let steps: &[(Prop, f64)] = &[
        (Prop::Reverb, 70.0),
        (Prop::Muffle, 60.0),
        (Prop::Room, 90.0),
        (Prop::Echo, 80.0),
        (Prop::EchoTime, 0.5),
        (Prop::Muffle, 0.0),
        (Prop::Bass, 80.0),
        (Prop::Thin, 70.0),
        (Prop::Reverb, 0.0),
        (Prop::Echo, 0.0),
    ];
    for (i, (prop, v)) in steps.iter().enumerate() {
        p.seq_mut().clip_mut(id).unwrap().props.set(*prop, Time::ZERO, *v);
        m.set(Arc::new(p.clone()), p.active);
        worst = worst.max(corner(&render(&mut m, 1.5 + i as f64 * 0.5, 0.5)));
    }
    p.seq_mut().clip_mut(id).unwrap().props = Props::default();
    m.set(Arc::new(p.clone()), p.active);
    worst = worst.max(corner(&render(&mut m, 6.5, 0.5)));
    assert!(worst < plain * 3.0, "{worst} {plain}");
    // from muffled to clear within a frame
    let mut p = project();
    let id = put(&mut p, "mid", 0.0, 20.0, &[]);
    clear_at(&mut p, &[id], secs(2.0), secs(0.03));
    let got = corner(&render(&mut mixer(&p), 1.5, 1.0));
    assert!(got < plain * 1.5, "{got} {plain}");
}

/// How long ten seconds take: `cargo test --release -p qedit-audio --test treat -- --ignored --nocapture`
#[test]
#[ignore]
fn speed() {
    for props in [&[][..], &[(Prop::Muffle, 50.0)], SPACE] {
        let mut p = project();
        put(&mut p, "low", 0.0, 20.0, props);
        let mut m = mixer(&p);
        let t = std::time::Instant::now();
        render(&mut m, 9.0, 0.01);
        let jump = t.elapsed();
        let t = std::time::Instant::now();
        render(&mut m, 9.01, 10.0);
        println!("{} numbers: jump {jump:?}, 10 s in {:?}", props.len(), t.elapsed());
    }
}
