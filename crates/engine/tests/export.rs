//! Exports small timelines and checks every picture and every sample of the files.
use qedit_audio::Mixer;
use qedit_core::*;
use qedit_engine::export::*;
use qedit_media::{Cancel, Effort, PcmStore, Program, VideoCodec, ffmpeg, probe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

const S: Time = Time::SECOND;

struct Media {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn run(args: &[&str], out: &Path) {
    let mut c = ffmpeg(false).unwrap();
    c.arg("-y").args(args).arg(out);
    Program::start(c, &Cancel::new()).unwrap().output().unwrap();
}

/// Pictures whose brightness is their number: 16 + 2 * (n mod 100). The sound beeps once a second.
fn media() -> &'static Media {
    static M: OnceLock<Media> = OnceLock::new();
    M.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let grey = "format=yuv420p,geq=lum='16+2*mod(N,100)':cb=128:cr=128";
        let beep = "aevalsrc='if(lt(mod(t,1),0.05),0.5*sin(2*PI*1000*t),0)':s=48000:d=6";
        let v = |fps: u32| format!("color=black:s=320x180:r={fps}:d=6,{grey}");
        let x264 = ["-c:v", "libx264", "-crf", "4", "-g", "48", "-bf", "3", "-pix_fmt", "yuv420p"];
        let mut a = vec!["-f", "lavfi", "-i"];
        let (v30, v60) = (v(30), v(60));
        a.extend([&v30, "-f", "lavfi", "-i", beep]);
        a.extend(x264);
        run(&[&a[..], &["-c:a", "pcm_s16le"]].concat(), &root.join("a.mov"));
        let b = ["-f", "lavfi", "-i", &v60];
        run(&[&b[..], &x264].concat(), &root.join("b.mp4"));
        // every third picture is missing: 0 1 3 4 6 7 ...
        let c = ["-f", "lavfi", "-i", &v30, "-vf", "select='mod(n,3)-2'", "-fps_mode", "vfr"];
        run(&[&c[..], &x264].concat(), &root.join("vfr.mkv"));
        Media { _dir: dir, root }
    })
}

struct Stage(Project);

impl Stage {
    fn new() -> Stage {
        Stage(Project::new(320, 180, Fps::new(30, 1), 2, 2))
    }
    fn add(&mut self, name: &str) -> MediaId {
        let path = media().root.join(name);
        let (kind, info) = probe(&path).unwrap();
        let id = MediaId(self.0.new_id());
        self.0.media.push(Media2 { id, path, kind, info, name: name.into(), ..blank() });
        id
    }
    /// A clip on V1 (and its sound on A1): source time, start and length in frames of the timeline.
    fn clip(
        &mut self,
        media: MediaId,
        from: i64,
        start: i64,
        dur: i64,
        change: impl Fn(&mut Clip),
    ) -> ClipId {
        let f = self.0.seq().fps;
        let sound = !self.0.media(media).unwrap().info.audio.is_empty();
        let make = |p: &mut Project| {
            let id = ClipId(p.new_id());
            let mut c = Clip::new(id, Source::Media { id: media, stream: 0 }, f.time(start), f.time(dur));
            c.offset = f.time(from);
            change(&mut c);
            c
        };
        let c = make(&mut self.0);
        let id = c.id;
        self.0.seq_mut().video[0].clips.push(c);
        if sound {
            let c = make(&mut self.0);
            self.0.seq_mut().audio[0].clips.push(c);
        }
        id
    }
    fn task(&self, name: &str, settings: Settings) -> Task {
        let (from, to) = self.0.seq().range();
        Task {
            project: Arc::new(self.0.clone()),
            sequence: self.0.active,
            from,
            to,
            settings,
            path: media().root.join(name),
            prefer: String::new(),
            background: false,
            sounds: None,
        }
    }
    fn export(&self, name: &str, settings: Settings) -> Done {
        let done = export(&self.task(name, settings), &Control::new()).unwrap();
        assert!(done.path.exists());
        done
    }
}

use qedit_core::Media as Media2;
fn blank() -> Media2 {
    serde_json::from_value(serde_json::json!({
        "id": 0, "path": "", "name": "", "kind": "video", "info": {}
    }))
    .unwrap()
}

/// Lossless, so that the pictures can be told apart.
fn exact() -> Settings {
    Settings {
        format: Format::Mkv,
        codec: VideoCodec::Ffv1,
        sound_codec: Some(qedit_media::AudioCodec::Pcm24),
        ..Default::default()
    }
}

/// The number each picture of a file shows (its brightness in the middle).
fn numbers(path: &Path) -> Vec<i64> {
    let mut c = ffmpeg(false).unwrap();
    c.arg("-i").arg(path).args([
        "-map",
        "0:v:0",
        "-fps_mode",
        "passthrough",
        "-vf",
        "extractplanes=y,crop=2:2:160:90",
    ]);
    c.args(["-f", "rawvideo", "-pix_fmt", "gray", "pipe:1"]);
    let all = Program::start(c, &Cancel::new()).unwrap().output().unwrap();
    all.chunks(4).map(|p| (p[0] as f64 - 16.0) / 2.0).map(|v| v.round() as i64).collect()
}

fn samples(path: &Path) -> Vec<[f32; 2]> {
    let mut c = ffmpeg(false).unwrap();
    c.arg("-i").arg(path).args(["-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"]);
    let all = Program::start(c, &Cancel::new()).unwrap().output().unwrap();
    all.as_chunks::<8>()
        .0
        .iter()
        .map(|b| [0, 4].map(|i| f32::from_le_bytes(b[i..i + 4].try_into().unwrap())))
        .collect()
}

#[track_caller]
fn same(got: &[i64], want: impl IntoIterator<Item = i64>) {
    let want: Vec<i64> = want.into_iter().map(|n| n.rem_euclid(100)).collect();
    let wrong: Vec<_> =
        (0..got.len().max(want.len())).filter(|&i| got.get(i) != want.get(i)).take(8).collect();
    let show: Vec<_> = wrong.iter().map(|&i| (i, got.get(i), want.get(i))).collect();
    assert!(wrong.is_empty(), "{} pictures, {} wanted; (at, is, should be): {show:?}", got.len(), want.len());
}

#[test]
fn every_picture_is_the_right_one() {
    let mut s = Stage::new();
    let (a, b, v) = (s.add("a.mov"), s.add("b.mp4"), s.add("vfr.mkv"));
    s.clip(a, 10, 0, 40, |_| {});
    s.clip(a, 60, 40, 20, |_| {}); // a jump in the same file
    s.clip(b, 5, 60, 30, |_| {}); // 60 fps on a timeline of 30
    s.clip(a, 20, 90, 30, |c| c.reversed = true);
    s.clip(a, 30, 120, 30, |c| c.speed = 2.0);
    s.clip(a, 30, 150, 30, |c| c.speed = 0.5);
    s.clip(v, 3, 180, 40, |_| {});
    let done = s.export("all.mkv", exact());
    assert_eq!(done.frames, 220);
    let mut want: Vec<i64> = (10..50).chain(60..80).chain((0..30).map(|i| 10 + 2 * i)).collect();
    want.extend((20..50).rev());
    want.extend((0..30).map(|i| 30 + 2 * i));
    want.extend((0..30).map(|i| 30 + i / 2));
    want.extend((3..43).map(|n| if n % 3 == 2 { n - 1 } else { n }));
    same(&numbers(&done.path), want);
}

/// Colours, effects and places: what is in the file is what the renderer shows, on both ways to the encoder.
#[test]
fn files_look_like_the_preview() {
    let mut s = Stage::new();
    let path = media().root.join("colours.mp4");
    let bars =
        ["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=4,scale=out_color_matrix=bt709:flags=accurate_rnd"];
    let tags = [
        "-c:v",
        "libx264",
        "-crf",
        "8",
        "-pix_fmt",
        "yuv420p",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
    ];
    run(&[&bars[..], &tags].concat(), &path);
    let id = s.add("colours.mp4");
    s.clip(id, 0, 0, 40, |c| c.props.set(Prop::Zoom, Time::ZERO, 130.0));
    s.clip(id, 70, 40, 40, |c| {
        c.trans_in =
            Some(Transition { kind: TransitionKind::ALL[0].0, dur: S.scale(0.5), ease: Ease::Linear });
        c.props.set(Prop::Saturation, Time::ZERO, 40.0);
    });
    let text = Text { text: "Hello".into(), size: 30.0, ..Default::default() };
    let clip = ClipId(s.0.new_id());
    s.0.seq_mut().video[1].clips.push(Clip::new(
        clip,
        Source::Text(Box::new(text)),
        Time::ZERO,
        S.scale(2.0),
    ));
    let crisp = Settings {
        size: Size::Short(360),
        goal: Goal::Quality(100),
        encoder: "libx264".into(),
        ..Default::default()
    };
    let master = Settings {
        size: Size::Short(360),
        ..presets().iter().find(|p| p.id == "prores").unwrap().settings.clone()
    };
    for (name, set) in [("look.mp4", crisp), ("look.mov", master)] {
        let done = s.export(name, set.clone());
        let (kind, info) = probe(&done.path).unwrap();
        assert_eq!((info.width, info.height), (640, 360));
        let out = Media2 { path: done.path, kind, info, ..blank() };
        for n in [0, 20, 45, 79] {
            let t = s.0.seq().fps.time(n);
            let want = still(&s.0, s.0.active, t, &set.frame(s.0.seq(), S), false).unwrap();
            let spec = qedit_media::FrameSpec::of(&out, false, t, s.0.seq().fps, (640, 360));
            let got = qedit_media::still(&spec).unwrap().rgba();
            // brightness exactly, colours on the whole: files have them at half the size
            let luma = |p: &[u8]| 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
            let pairs = || got.chunks(4).zip(want.rgba.chunks(4));
            let mse = pairs().map(|(a, b)| (luma(a) - luma(b)).powi(2)).sum::<f64>() / (640.0 * 360.0);
            let psnr = 10.0 * (255.0f64.powi(2) / mse).log10();
            let off = [0, 1, 2]
                .map(|c| pairs().map(|(a, b)| a[c] as f64 - b[c] as f64).sum::<f64>() / (640.0 * 360.0));
            assert!(psnr > 34.0 && off.iter().all(|o| o.abs() < 1.0), "{name} {n}: {psnr:.1} dB, {off:.2?}");
        }
    }
}

#[test]
fn nested_timelines_and_ranges() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 0, 0, 150, |_| {});
    let inner = s.0.active;
    let outer = s.0.add_sequence("Outer", 320, 180, Fps::new(30, 1), 2, 2);
    s.0.active = outer;
    let f = Fps::new(30, 1);
    for (start, dur, speed, reversed) in [(0, 30, 1.0, false), (30, 30, 1.5, false), (60, 40, 0.75, true)] {
        let id = ClipId(s.0.new_id());
        let mut c = Clip::new(id, Source::Sequence { id: inner }, f.time(start), f.time(dur));
        (c.offset, c.speed, c.reversed) = (f.time(20), speed, reversed);
        s.0.seq_mut().video[0].clips.push(c);
    }
    s.0.seq_mut().mark_in = Some(f.time(10));
    let done = s.export("nested.mkv", exact());
    let mut want: Vec<i64> = (30..50).collect();
    want.extend((0..30).map(|i| 20 + i * 3 / 2));
    // backwards: 30 frames of the source in 40, ending where it starts forwards
    want.extend((0..40).map(|i| 20 + (39 - i) * 3 / 4));
    same(&numbers(&done.path), want);
}

#[test]
fn other_frame_rates_and_fades_keep_time() {
    let mut s = Stage::new();
    let b = s.add("b.mp4");
    s.clip(b, 0, 0, 60, |_| {});
    let rate = |fps| Settings { fps, ..exact() };
    // more pictures than the timeline has: those of the file
    let done = s.export("sixty.mkv", rate(FrameRate::Exactly(Fps::new(60, 1))));
    same(&numbers(&done.path), 0..120);
    let done = s.export("fifteen.mkv", rate(FrameRate::AtMost(15)));
    same(&numbers(&done.path), (0..30).map(|i| i * 4));
    let ntsc = s.export("ntsc.mkv", rate(FrameRate::Exactly(Fps::new(30000, 1001))));
    assert_eq!(ntsc.frames, 60);
}

#[test]
fn sound_is_that_of_the_mixer_and_in_step() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 15, 0, 60, |_| {});
    s.clip(a, 75, 60, 45, |c| c.fade_out = S);
    let store = PcmStore::new();
    let mut m = Mixer::new(Arc::new(move |k| store.get(k)));
    m.set(Arc::new(s.0.clone()), s.0.active);
    let len = 105 * 1600;
    m.wait(0, len);
    let mut want = vec![[0f32; 2]; len as usize];
    assert!(m.mix(0, &mut want, None));

    let got = samples(&s.export("sound.mkv", exact()).path);
    assert_eq!(got.len(), want.len());
    let worst = got.iter().zip(&want).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-4, "{worst}");
    // beeps start with the first picture of every second of the file: half a second in, then every one
    let first = got.iter().position(|s| s[0].abs() > 0.02).unwrap();
    assert!((24000..24030).contains(&first), "{first}");

    // the usual codecs start late, and the file says by how much
    for (name, format) in
        [("sound.mp4", Format::Mp4), ("sound.webm", Format::Webm), ("sound.m4a", Format::M4a)]
    {
        let small = Settings { effort: Effort::Fast, ..Settings::for_format(format) };
        let got = samples(&s.export(name, small).path);
        let score = |lag: i64| -> f64 {
            (24000..30000i64).map(|i| want[i as usize][0] as f64 * got[(i + lag) as usize][0] as f64).sum()
        };
        let lag = (-60..60).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap();
        assert!(lag.abs() <= 1, "{name}: {lag} samples off");
        assert!((got.len() as i64 - len).abs() <= 1024, "{name}: {} instead of {len}", got.len());
    }
}

#[test]
fn files_say_what_they_are() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 0, 0, 90, |_| {});
    let f = Fps::new(30, 1);
    for (t, name) in [(30, "Beach; day = 1"), (60, "")] {
        let id = MarkerId(s.0.new_id());
        s.0.seq_mut().markers.push(Marker {
            id,
            t: f.time(t),
            dur: Time::ZERO,
            name: name.into(),
            note: String::new(),
            label: Label::None,
        });
    }
    let set = Settings {
        title: "Our trip".into(),
        timecode: "01:00:00:00".into(),
        size: Size::Short(360),
        ..Default::default()
    };
    let done = s.export("film.mp4", set);
    let mut c = std::process::Command::new(&qedit_media::Tools::get().unwrap().ffprobe);
    c.args(["-v", "error", "-show_streams", "-show_format", "-show_chapters", "-of", "json"]).arg(&done.path);
    let info: serde_json::Value = serde_json::from_slice(&c.output().unwrap().stdout).unwrap();
    let v = &info["streams"][0];
    let is = |k: &str, want: &str| assert_eq!(v[k].as_str().unwrap_or(&v[k].to_string()), want, "{k}");
    is("width", "640");
    is("height", "360");
    is("nb_frames", "90");
    is("r_frame_rate", "30/1");
    for k in ["color_space", "color_primaries", "color_transfer"] {
        is(k, "bt709");
    }
    is("color_range", "tv");
    is("start_time", "0.000000");
    is("duration", "3.000000");
    assert_eq!(info["format"]["tags"]["title"], "Our trip");
    assert!(info["streams"].to_string().contains("01:00:00:00"));
    let names: Vec<_> =
        info["chapters"].as_array().unwrap().iter().map(|c| c["tags"]["title"].as_str().unwrap()).collect();
    assert_eq!(names, ["Start", "Beach; day = 1", "Chapter 3"]);
    assert!(!done.path.with_extension("exporting.mp4").exists());
}

#[test]
fn all_the_other_formats() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 0, 0, 30, |_| {});
    let mut text = Text { caption: true, text: "Hello".into(), ..Default::default() };
    text.size = 20.0;
    let id = ClipId(s.0.new_id());
    s.0.seq_mut().video[1].clips.push(Clip::new(
        id,
        Source::Text(Box::new(text)),
        S.scale(0.5),
        S.scale(0.5),
    ));
    for p in presets() {
        let mut set = Settings { effort: Effort::Fast, captions: Captions::Both, ..p.settings.clone() };
        if matches!(set.size, Size::Short(_)) {
            set.size = Size::Short(256);
        }
        if set.format.video().contains(&VideoCodec::DnxHr) {
            set.size = Size::Short(720);
        }
        let name =
            if set.format == Format::Png { p.id.clone() } else { format!("{}.{}", p.id, set.format.ext()) };
        let done = s.export(&name, set.clone());
        assert!(done.notes.is_empty(), "{}: {:?}", p.id, done.notes);
        if set.format == Format::Png {
            assert_eq!(std::fs::read_dir(&done.path).unwrap().count(), 30);
            assert!(done.path.join("png_000001.png").exists());
            continue;
        }
        let srt = std::fs::read_to_string(done.path.with_extension("srt")).unwrap();
        assert!(srt.contains("00:00:00,500 --> 00:00:01,000"), "{srt}");
        if set.format != Format::Webp {
            // FFmpeg can't read animated WebP
            let (kind, info) = probe(&done.path).unwrap();
            assert_eq!(kind == MediaKind::Audio, set.format.sound_only(), "{}", p.id);
            assert!((info.dur.secs() - 1.0).abs() < 0.06, "{}: {}", p.id, info.dur.secs());
            assert_eq!(info.alpha, matches!(&*p.id, "prores-4444" | "gif"));
        }
    }
}

#[test]
fn captions_can_stay_out_of_the_picture() {
    let mut s = Stage::new();
    let text = Text { caption: true, text: "WWWW".into(), size: 60.0, ..Default::default() };
    let id = ClipId(s.0.new_id());
    s.0.seq_mut().video[1].clips.push(Clip::new(id, Source::Text(Box::new(text)), Time::ZERO, S));
    let bright = |captions, name: &str| {
        let done = s.export(name, Settings { captions, format: Format::Png, ..Default::default() });
        let picture = image::open(done.path.join(format!("{name}_000010.png"))).unwrap().to_luma8();
        (picture.pixels().any(|p| p.0[0] > 200), done.path.with_extension("srt").exists())
    };
    assert_eq!(bright(Captions::Burnt, "burnt"), (true, false));
    assert_eq!(bright(Captions::File, "beside"), (false, true));
    assert_eq!(bright(Captions::None, "without"), (false, false));
}

#[test]
fn a_small_size_is_kept_and_loudness_is_met() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 0, 0, 180, |_| {});
    let noise = Settings { goal: Goal::Megabytes(0.2), ..Default::default() };
    let done = s.export("small.mp4", noise);
    assert!(done.bytes <= 200_000, "{} {:?}", done.bytes, done.notes);

    let loud = Settings { loudness: Some(-20.0), ..Settings::for_format(Format::Wav) };
    let done = s.export("loud.wav", loud);
    let store = PcmStore::new();
    let (kind, info) = probe(&done.path).unwrap();
    let m = Media2 { path: done.path, kind, info, ..blank() };
    let c = Clip::new(ClipId(1), Source::Media { id: m.id, stream: 0 }, Time::ZERO, S);
    let sound = store.get(&qedit_media::PcmKey::of(&m, &c).unwrap());
    let l = qedit_media::loudness::measure(&*sound, Time::ZERO, S.scale(6.0), &false.into()).unwrap();
    assert!((l.integrated.unwrap() + 20.0).abs() < 0.6, "{l:?}");
}

#[test]
fn cancelled_and_failed_exports_leave_nothing() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 0, 0, 150, |_| {});
    let left = |stem: &str| {
        let all = std::fs::read_dir(&media().root).unwrap().flatten();
        all.filter(|f| f.file_name().to_string_lossy().starts_with(stem)).count()
    };
    qedit_media::encoders(); // looked for once, and that takes seconds: not what is measured here
    let c = Control::new();
    c.pause(true);
    let task = s.task("cancelled.mp4", Settings::default());
    let mine = c.clone();
    let work = std::thread::spawn(move || export(&task, &mine));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!work.is_finished());
    let t = std::time::Instant::now();
    c.cancel();
    assert!(work.join().unwrap().is_err());
    let took = t.elapsed().as_secs_f32();
    println!("cancelled in {took:.2} s");
    assert!(took < 2.0, "cancelling took {took:.1} s");
    assert_eq!(left("cancelled"), 0);

    // over its own source
    let e = export(&s.task("a.mov", exact()), &Control::new()).unwrap_err();
    assert!(e.to_string().contains("a.mov, which is used"), "{e}");

    // a file that turns out to be no video
    std::fs::write(media().root.join("broken.mp4"), b"nothing").unwrap();
    let id = s.add("b.mp4");
    s.0.media.iter_mut().find(|m| m.id == id).unwrap().path = media().root.join("broken.mp4");
    s.clip(id, 0, 150, 30, |_| {});
    let e = export(&s.task("failed.mkv", exact()), &Control::new()).unwrap_err();
    assert!(e.to_string().starts_with("b.mp4 can't be read at"), "{e:#}");
    assert_eq!(left("failed"), 0);

    // a missing one is only told about
    s.0.media.iter_mut().find(|m| m.id == id).unwrap().path = "gone.mp4".into();
    let done = s.export("offline.mkv", exact());
    assert_eq!((done.frames, done.notes.len()), (180, 1));
}

#[test]
fn odd_names_and_frame_rates() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 0, 0, 60, |_| {});
    let long = format!("{}.mkv", "ű%d '1'".repeat(31));
    let done = s.export(&long, exact());
    assert_eq!((done.frames, done.path.file_name().unwrap().to_str().unwrap()), (60, long.as_str()));
    same(&numbers(&done.path), 0..60);
    for fps in
        [Fps::new(24000, 1001), Fps::new(25, 2), Fps::new(30000, 1001), Fps::new(1, 1), Fps::new(120, 1)]
    {
        s.0.seq_mut().fps = fps;
        edit::check(&mut s.0);
        let done = s.export("odd.mkv", exact());
        let (_, info) = probe(&done.path).unwrap();
        assert_eq!(done.frames, fps.frame(s.0.seq().end()), "{fps:?}");
        assert!(
            (info.dur.secs() - s.0.seq().end().secs()).abs() < 1.1 / fps.as_f64().min(30.0),
            "{fps:?} {info:?}"
        );
    }
}

/// Speed on real footage: `cargo test --release -p qedit-engine --test export speed -- --ignored --nocapture`
/// with QEDIT_DEMO set to the folder of the example `demo_footage`.
#[test]
#[ignore]
fn speed() {
    let demo = PathBuf::from(std::env::var("QEDIT_DEMO").unwrap());
    let mut p = Project::new(1920, 1080, Fps::new(60, 1), 1, 1);
    let f = p.seq().fps;
    let mut start = Time::ZERO;
    for name in [
        "sunset_ocean.mp4",
        "dawn_mountains.mp4",
        "sunset_ocean.mp4",
        "northern_lights.mp4",
        "sunset_ocean.mp4",
    ] {
        let path = demo.join(name);
        let (kind, info) = probe(&path).unwrap();
        let (id, dur) = (MediaId(p.new_id()), f.floor(info.dur));
        p.media.push(Media2 { id, path, kind, info, name: name.into(), ..blank() });
        for k in 0..2 {
            let c = Clip::new(ClipId(p.new_id()), Source::Media { id, stream: 0 }, start, dur);
            let q = p.seq_mut();
            if k == 0 { q.video[0].clips.push(c) } else { q.audio[0].clips.push(c) }
        }
        start += dur;
    }
    let dir = tempfile::tempdir().unwrap();
    let only = std::env::var("ONLY").unwrap_or_default();
    for (encoder, codec, effort) in [
        ("h264_amf", VideoCodec::H264, Effort::Balanced),
        ("hevc_amf", VideoCodec::Hevc, Effort::Balanced),
        ("av1_amf", VideoCodec::Av1, Effort::Balanced),
        ("libx264", VideoCodec::H264, Effort::Fast),
        ("libx264", VideoCodec::H264, Effort::Balanced),
        ("prores_ks", VideoCodec::ProRes, Effort::Balanced),
    ] {
        if !encoder.contains(&only) {
            continue;
        }
        let format = if codec == VideoCodec::ProRes { Format::Mov } else { Format::Mp4 };
        let settings = Settings { format, codec, effort, encoder: encoder.into(), ..Default::default() };
        let path = dir.path().join(format!("x.{}", format.ext()));
        let task = Task {
            project: Arc::new(p.clone()),
            sequence: p.active,
            from: Time::ZERO,
            to: start,
            settings,
            path,
            prefer: String::new(),
            background: false,
            sounds: None,
        };
        let guess = task.settings.estimate(p.seq(), start, qedit_media::Encoder::by_id(encoder));
        let d = export(&task, &Control::new()).unwrap();
        let fps = d.frames as f64 / d.took.as_secs_f64();
        println!(
            "{encoder} {effort:?}: {} frames in {:.1?}, {fps:.0} fps, {:.1} MB (guess {:.1}) {:?}",
            d.frames,
            d.took,
            d.bytes as f64 / 1e6,
            guess as f64 / 1e6,
            d.notes
        );
    }
}

/// Slow motion with pictures in between: the real ones are still the right ones, both ways, and what is made between them is
/// the same in the file as in the preview.
#[test]
fn slow_motion_is_filled_in() {
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 30, 0, 40, |c| (c.speed, c.between) = (0.5, Between::Blend));
    s.clip(a, 10, 40, 40, |c| (c.speed, c.between, c.reversed) = (0.5, Between::Motion, true));
    let done = s.export("slow.mkv", exact());
    let got = numbers(&done.path);
    let real = |f: i64| {
        if f < 40 { (f % 2 == 0).then_some(30 + f / 2) } else { (f % 2 == 1).then_some(10 + (79 - f) / 2) }
    };
    let want: Vec<(i64, i64)> = (0..80).filter_map(|f| Some((f, real(f)?))).collect();
    assert_eq!(want.iter().map(|w| (w.0, got[w.0 as usize])).collect::<Vec<_>>(), want);
    let (kind, info) = probe(&done.path).unwrap();
    let out = Media2 { path: done.path, kind, info, ..blank() };
    for n in [1, 7, 37, 42, 60] {
        let t = s.0.seq().fps.time(n);
        let draw = |p: &Project| still(p, p.active, t, &exact().frame(p.seq(), S), false).unwrap().rgba;
        let want = draw(&s.0);
        let size = (out.info.width, out.info.height);
        let spec = qedit_media::FrameSpec::of(&out, false, t, s.0.seq().fps, size);
        let file = qedit_media::still(&spec).unwrap().rgba();
        let off = |a: &[u8], b: &[u8]| {
            a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.len() as f64
        };
        assert!(off(&file, &want) < 1.0, "{n}: {}", off(&file, &want));
        let mut plain = s.0.clone();
        plain.seq_mut().video[0].clips.iter_mut().for_each(|c| c.between = Between::Nearest);
        // about as far from the picture before it as from the one after it (rounded to whole numbers)
        let at = |n: i64| {
            let t = s.0.seq().fps.time(n);
            still(&plain, plain.active, t, &exact().frame(plain.seq(), S), false).unwrap().rgba
        };
        let (a, b) = (off(&at(n - 1), &want), off(&at(n + 1), &want));
        assert!(a > 0.5 && (a - b).abs() < 0.3 * (a + b), "{n}: {a} {b}");
    }
}
/// The same with a speed curve: where it is slow, pictures are made, and the file shows what the preview shows.
#[test]
fn a_slow_part_of_a_curve_is_filled_in() {
    let point = |at: f64, speed: f64| SpeedPoint { at: Time::from_secs(at), speed, to: Glide::Smooth };
    let mut s = Stage::new();
    let a = s.add("a.mov");
    let ramp = vec![point(0.5, 2.0), point(1.5, 0.25), point(3.0, 2.0)];
    s.clip(a, 0, 0, 100, |c| (c.ramp, c.between) = (ramp.clone(), Between::Blend));
    s.clip(a, 0, 100, 100, |c| (c.ramp, c.between, c.reversed) = (ramp.clone(), Between::Motion, true));
    let done = s.export("slow-curve.mkv", exact());
    let (kind, info) = probe(&done.path).unwrap();
    let out = Media2 { path: done.path, kind, info, ..blank() };
    let size = (out.info.width, out.info.height);
    let off = |a: &[u8], b: &[u8]| {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.len() as f64
    };
    let mut plain = s.0.clone();
    plain.seq_mut().video[0].clips.iter_mut().for_each(|c| c.between = Between::Nearest);
    let mut made = 0;
    for n in (0..200).step_by(7) {
        let t = s.0.seq().fps.time(n);
        let draw = |p: &Project| still(p, p.active, t, &exact().frame(p.seq(), S), false).unwrap().rgba;
        let (want, without) = (draw(&s.0), draw(&plain));
        let file = qedit_media::still(&qedit_media::FrameSpec::of(&out, false, t, s.0.seq().fps, size))
            .unwrap()
            .rgba();
        assert!(off(&file, &want) < 1.0, "{n}: {}", off(&file, &want));
        let speed = s.0.seq().video[0].clips.iter().find(|c| c.covers(t)).unwrap().speed_at(t);
        let other = off(&want, &without);
        assert!(speed < 1.0 || other == 0.0, "{n}: {other} at speed {speed}");
        made += usize::from(other > 0.05);
    }
    assert!(made >= 6, "only {made} pictures were made where it is slow");
}

/// Which picture of a file with 30 pictures a second a clip shows on frame n of the timeline.
fn shown(c: &Clip, n: i64, last: i64) -> i64 {
    let f = Fps::new(30, 1);
    let t = f.time(n + i64::from(c.reversed));
    f.frame(c.source_time(t) + Time(TICKS / 1000)).clamp(0, last)
}

#[test]
fn a_changing_speed_keeps_picture_and_sound_in_step() {
    let ramp = |points: &[(f64, f64, Glide)]| -> Vec<SpeedPoint> {
        points.iter().map(|&(at, speed, to)| SpeedPoint { at: Time::from_secs(at), speed, to }).collect()
    };
    use Glide::*;
    let smooth = ramp(&[(0.5, 1.0, Smooth), (2.0, 3.0, Smooth), (3.2, 0.3, Smooth), (5.0, 1.0, Smooth)]);
    let hard = ramp(&[(0.0, 0.5, Hold), (1.5, 4.0, Hold), (3.5, 1.0, Linear), (5.5, 0.25, Linear)]);
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 10, 0, 130, |c| c.ramp = smooth.clone());
    s.clip(a, 5, 130, 140, |c| (c.ramp, c.reversed) = (smooth.clone(), true));
    s.clip(a, 0, 270, 120, |c| (c.ramp, c.speed, c.keep_pitch) = (hard.clone(), 0.8, false));
    let begin = std::time::Instant::now();
    let done = s.export("ramps.mkv", exact());
    let took = begin.elapsed();
    let clips = s.0.seq().video[0].clips.clone();
    same(
        &numbers(&done.path),
        (0..390).map(|n| shown(clips.iter().find(|c| c.covers(FPS30.time(n))).unwrap(), n, 179)),
    );
    // a new decoder for every picture would take much longer; drawing without a graphics card does so, too
    assert!(took.as_secs() < 20 || qedit_render::Gpu::headless(None).unwrap().software, "{took:?}");
    let sound = samples(&done.path);
    // where a beep begins: loud after a tenth of a second of silence
    let (mut got, mut quiet) = (vec![], 10_000);
    for (i, x) in sound.iter().enumerate() {
        if x[0].abs() > 0.05 {
            if quiet > 4800 {
                got.push(i as f64 / 48000.0);
            }
            quiet = 0;
        }
        quiet += 1;
    }
    let mut want: Vec<(f64, f64)> = vec![];
    for c in &clips {
        for k in 0..6 {
            let at = Time::from_secs(k as f64 + if c.reversed { 0.05 } else { 0.0 });
            let t = c.timeline_time(at);
            if c.covers(t) {
                want.push((t.secs(), c.speed_at(t)));
            }
        }
    }
    want.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(got.len(), want.len(), "{got:?} {want:?}");
    for (g, (t, speed)) in got.iter().zip(&want) {
        // slow or fast sound is put together from pieces of 40 ms
        assert!((g - t).abs() < 0.02, "beep at {g} instead of {t} (speed {speed}): {got:?} {want:?}");
    }

    // a sequence whose speed changes, with the file's own pictures inside
    let mut s = Stage::new();
    let a = s.add("a.mov");
    s.clip(a, 0, 0, 180, |_| {});
    let inner = s.0.active;
    s.0.active = s.0.add_sequence("Outer", 320, 180, Fps::new(30, 1), 2, 2);
    let mut c = Clip::new(ClipId(s.0.new_id()), Source::Sequence { id: inner }, Time::ZERO, FPS30.time(120));
    c.ramp = smooth;
    s.0.seq_mut().video[0].clips.push(c.clone());
    let done = s.export("nested-ramp.mkv", exact());
    same(&numbers(&done.path), (0..120).map(|n| FPS30.frame(c.source_time(FPS30.time(n)))));
}
const FPS30: Fps = Fps::new(30, 1);
