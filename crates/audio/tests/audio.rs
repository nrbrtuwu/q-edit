use qedit_audio::*;
use qedit_core::*;
use qedit_media::{PcmKey, Sound};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Fun = fn(i64) -> f32;

/// A made-up sound: the path of the media says which.
struct Fake(Fun);
impl Sound for Fake {
    fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool {
        for (i, o) in out.iter_mut().enumerate() {
            let n = at + i as i64;
            *o = [if (0..480_000).contains(&n) { (self.0)(n) } else { 0.0 }; 2];
        }
        true
    }
    fn wait(&self, _: i64) {}
    fn len(&self) -> Option<i64> {
        Some(480_000)
    }
}

fn wave(n: i64) -> f32 {
    (n as f32 * 0.0577).sin() * 0.4
}

fn mixer(p: &Project) -> Mixer {
    let mut m = Mixer::new(Arc::new(|k: &PcmKey| {
        let f: Fun = match k.path.to_str().unwrap() {
            "quiet" => |_| 0.1,
            "voice" => |_| 0.3,
            "loud" => |n| (n as f32 * 0.0131).sin() * if n % 9000 < 3000 { 3.0 } else { 0.5 },
            _ => wave,
        };
        Arc::new(Fake(f)) as Arc<dyn Sound>
    }));
    m.set(Arc::new(p.clone()), p.active);
    m
}

fn secs(s: f64) -> Time {
    Time::from_secs(s)
}

/// Puts a clip of the made-up sound `name` on audio track `track`.
fn put(p: &mut Project, track: usize, name: &str, start: f64, dur: f64) -> ClipId {
    let id = MediaId(p.new_id());
    let info = MediaInfo { dur: secs(10.0), audio: vec![AudioStream::default()], ..Default::default() };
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
        beats: None,
        offline: false,
    });
    let clip = ClipId(p.new_id());
    let c = Clip::new(clip, Source::Media { id, stream: 0 }, secs(start), secs(dur));
    p.seq_mut().audio[track].clips.push(c);
    clip
}

fn project() -> Project {
    Project::new(1920, 1080, Fps::new(30, 1), 1, 3)
}

fn render(m: &mut Mixer, at: i64, len: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; len];
    for (i, part) in out.chunks_mut(block).enumerate() {
        assert!(m.mix(at + (i * block) as i64, part, None));
    }
    out
}

fn at(p: &Project, second: f64) -> [f32; 2] {
    render(&mut mixer(p), (second * 48000.0) as i64, 1, 1)[0]
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.002, "{a} != {b}");
}

#[test]
fn volume_pan_fades_mute_and_solo() {
    let mut p = project();
    let id = put(&mut p, 0, "quiet", 1.0, 4.0);
    near(at(&p, 2.0)[0], 0.1);
    near(at(&p, 0.5)[0], 0.0);
    p.seq_mut().clip_mut(id).unwrap().props.set(Prop::Gain, Time::ZERO, -6.0);
    p.seq_mut().audio[0].gain = 12.0;
    near(at(&p, 2.0)[1], 0.1 * 10f32.powf(6.0 / 20.0));
    p.seq_mut().audio[0].gain = 0.0;
    p.seq_mut().clip_mut(id).unwrap().props.set(Prop::Gain, Time::ZERO, 0.0);
    p.seq_mut().audio[0].pan = -100.0;
    let x = at(&p, 2.0);
    near(x[0], 0.1 * std::f32::consts::SQRT_2);
    near(x[1], 0.0);
    p.seq_mut().audio[0].pan = 0.0;
    p.seq_mut().clip_mut(id).unwrap().fade_in = secs(2.0);
    p.seq_mut().clip_mut(id).unwrap().fade_out = secs(1.0);
    near(at(&p, 1.5)[0], 0.025);
    near(at(&p, 4.75)[0], 0.025);
    p.seq_mut().audio[1].solo = true;
    near(at(&p, 3.5)[0], 0.0);
    p.seq_mut().audio[1].solo = false;
    p.seq_mut().audio[0].on = false;
    near(at(&p, 3.5)[0], 0.0);
}

#[test]
fn crossfade_keeps_the_energy() {
    let mut p = project();
    put(&mut p, 0, "voice", 0.0, 2.0);
    let b = put(&mut p, 0, "voice", 2.0, 2.0);
    let t = Transition { kind: TransitionKind::Dissolve, dur: secs(1.0), ease: Ease::Linear };
    p.seq_mut().clip_mut(b).unwrap().trans_in = Some(t);
    near(at(&p, 1.5)[0], 0.3);
    // two equal signals: cos + sin of the same angle
    for s in [2.25, 2.5, 2.75] {
        let a = (s - 2.0) as f32 * std::f32::consts::FRAC_PI_2;
        near(at(&p, s)[0], 0.3 * (a.cos() + a.sin()));
    }
    near(at(&p, 3.5)[0], 0.3);
}

#[test]
fn limiter_never_goes_over_and_blocks_and_starts_agree() {
    let mut p = project();
    let id = put(&mut p, 0, "loud", 0.5, 5.0);
    put(&mut p, 1, "wave", 0.0, 4.0);
    p.seq_mut().audio[1].duck = true;
    let c = p.seq_mut().clip_mut(id).unwrap();
    c.props.set(Prop::EqLow, Time::ZERO, 9.0);
    c.props.set(Prop::EqHigh, Time::ZERO, -6.0);
    c.props.param_mut(Prop::Gain).set_key(secs(0.0), 0.0);
    c.props.param_mut(Prop::Gain).set_key(secs(3.0), -12.0);
    let whole = render(&mut mixer(&p), 0, 192_000, 192_000);
    assert!(whole.iter().all(|x| x[0].abs() <= CEILING && x[1].abs() <= CEILING));
    assert!(whole.iter().any(|x| x[0].abs() > 0.9));
    for block in [1000, 441] {
        assert_eq!(render(&mut mixer(&p), 0, 192_000, block), whole);
    }
    for start in [30_001, 100_000] {
        let part = render(&mut mixer(&p), start as i64, 20_000, 512);
        for (a, b) in part.iter().zip(&whole[start..]) {
            assert!((a[0] - b[0]).abs() < 1e-3, "{} {}", a[0], b[0]);
        }
    }
}

#[test]
fn music_ducks_under_a_voice() {
    let mut p = project();
    put(&mut p, 0, "voice", 1.0, 2.0);
    put(&mut p, 1, "quiet", 0.0, 8.0);
    p.seq_mut().audio[1].duck = true;
    let out = render(&mut mixer(&p), 0, 240_000, 4800);
    near(out[40_000][0], 0.1);
    // threshold 0.03, ratio 8: (0.03 / 0.3) ^ (7 / 8)
    near(out[120_000][0], 0.3 + 0.1 * 0.1f32.powf(0.875));
    let back = |s: f64| out[(s * 48000.0) as usize][0];
    assert!(back(3.02) < back(3.2) && back(3.2) < back(3.6));
    near(back(4.8), 0.1);
    // twice as much, in decibels
    p.seq_mut().audio[1].duck_by = 200.0;
    let out = render(&mut mixer(&p), 0, 240_000, 4800);
    near(out[120_000][0], 0.3 + 0.1 * 0.1f32.powf(1.75));
    near(out[40_000][0], 0.1);
}

#[test]
fn split_clips_sum_to_one_and_cuts_ramp() {
    let mut p = project();
    let a = put(&mut p, 0, "voice", 0.0, 1.0);
    let mut b = p.seq().clip(a).unwrap().clone();
    (b.id, b.start, b.offset) = (ClipId(999), secs(1.0), secs(1.0));
    p.seq_mut().audio[0].clips.push(b);
    let out = render(&mut mixer(&p), 0, 96_000, 4096);
    assert!(out[47_000..49_000].iter().all(|x| (x[0] - 0.3).abs() < 1e-4));
    assert!(out[95_999][0] < 0.01 && out[0][0] < 0.01);
}

#[test]
fn nested_sequences_and_other_speeds() {
    let mut p = project();
    let inner = p.active;
    put(&mut p, 0, "wave", 0.0, 4.0);
    let outer = p.add_sequence("Outer", 16, 16, Fps::new(30, 1), 0, 1);
    let id = ClipId(p.new_id());
    let c = Clip::new(id, Source::Sequence { id: inner }, secs(1.0), secs(2.0));
    p.active = outer;
    p.seq_mut().audio[0].clips.push(c);
    let out = render(&mut mixer(&p), 48_000, 9600, 700);
    near(out[5000][0], wave(5000));
    p.seq_mut().audio[0].clips[0].speed = 2.0;
    let out = render(&mut mixer(&p), 48_000, 9600, 700);
    near(out[5000][0], wave(10_000));

    p.active = inner;
    let mut m = mixer(&p);
    let mut fast = vec![[0.0; 2]; 9000];
    for rate in [2.0, 0.5, -1.0, 8.0] {
        m.mix_rate(96_000, rate, &mut fast, None);
        assert!(fast.iter().any(|x| x[0].abs() > 0.2) && fast.iter().all(|x| x[0].abs() <= CEILING));
    }
    m.scrub(96_000, &mut fast);
    assert!(fast[0][0].abs() < 0.01 && fast[SCRUB_LEN..].iter().all(|x| x[0] == 0.0));
    assert!(fast[1000..3000].iter().any(|x| x[0].abs() > 0.2));
}

#[test]
fn meters_and_loudness() {
    let mut p = project();
    put(&mut p, 0, "wave", 0.0, 8.0);
    let mut m = mixer(&p);
    let mut meters = Meters::default();
    let mut buf = vec![[0.0; 2]; 4800];
    for i in 0..40 {
        m.mix(i * 4800, &mut buf, Some(&mut meters));
    }
    let track = meters.track(p.seq().audio[0].id);
    near(meters.master.peak[0], 0.4);
    near(track.rms[1], 0.4 / std::f32::consts::SQRT_2);
    assert!(!meters.master.clipped);
    // a stereo sine of amplitude a is about 20 log10(a) LUFS
    let lufs = meters.lufs().unwrap();
    assert!((lufs + 8.0).abs() < 1.5, "{lufs}");
}

#[test]
fn the_clock_follows_the_device() {
    let mut f = Feed::default();
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    f.play(secs(5.0), 1.0);
    assert_eq!(f.position(t0), secs(5.0));
    f.push(&vec![[0.1; 2]; 48_000]);
    // a device at 44.1 kHz with 30 ms latency takes 10 ms at a time
    let mut out = vec![[0.0; 2]; 441];
    for i in 0..10 {
        f.fill(&mut out, 44_100, ms(30), t0 + ms(10 * i));
    }
    near(f.position(t0 + ms(20)).secs() as f32, 5.0);
    near(f.position(t0 + ms(100)).secs() as f32, 5.07);
    // it never runs past what the device was given
    near(f.position(t0 + ms(900)).secs() as f32, 5.1);
    f.stop(t0 + ms(100));
    near(f.position(t0 + ms(900)).secs() as f32, 5.07);
    f.play(secs(5.0), -2.0);
    f.push(&vec![[0.1; 2]; 48_000]);
    f.fill(&mut vec![[0.0; 2]; 4800], 48_000, ms(0), t0);
    near(f.position(t0 + ms(50)).secs() as f32, 4.9);
}

#[test]
fn silent_output_keeps_time() {
    let out = Output::silent().unwrap();
    out.set_mixer(mixer(&project()));
    out.play(secs(2.0), 1.0);
    std::thread::sleep(Duration::from_millis(200));
    let p = out.position().secs();
    assert!(out.playing() && out.device().is_none() && out.started_at().is_some());
    assert!((2.1..2.4).contains(&p), "{p}");
    out.stop();
    assert!(!out.playing());
}

/// Delivers a second of a constant at 44.1 kHz.
struct FakeMic;
impl Input for FakeMic {
    fn start(&mut self, sink: Sink) -> anyhow::Result<(u32, Box<dyn std::any::Any>)> {
        for _ in 0..100 {
            sink.sound(vec![0.5; 441], Instant::now());
        }
        Ok((44_100, Box::new(())))
    }
}

#[test]
fn records_to_wav() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rec/voice.wav");
    let rec = Recorder::with(&mut FakeMic, &path).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    near(rec.level(), 0.5);
    let done = rec.stop().unwrap();
    assert!(done.first_sample.is_some());
    assert!((done.dur.secs() - 1.0).abs() < 0.001, "{:?}", done.dur);
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(bytes.len(), 44 + done.dur.samples(RATE) as usize * 2);
    assert_eq!(i16::from_le_bytes([bytes[1000], bytes[1001]]), 16384);
}
