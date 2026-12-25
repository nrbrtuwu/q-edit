//! Project files, old projects, templates, recovery, subtitles and captions, with awkward input.
use qedit_core::{autosave, captions, edit, file, legacy, subtitles, templates, *};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// q-edit's own folder for these tests.
fn home() {
    static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    HOME.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: every test that reads the variable calls this first, which waits until it is set
        unsafe { std::env::set_var("QEDIT_HOME", dir.path()) };
        dir
    });
}

fn s(x: f64) -> Time {
    Time::from_secs(x)
}

fn touch(path: &Path, data: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
    path.to_path_buf()
}

/// What FFmpeg would say, judging by the ending.
fn probe(path: &Path) -> Option<(MediaKind, MediaInfo)> {
    let video = path.extension()? == "mp4";
    let info = MediaInfo {
        dur: if video { s(20.0) } else { Time::ZERO },
        width: if video { 1280 } else { 200 },
        height: if video { 720 } else { 100 },
        fps: video.then_some(Fps::new(60, 1)),
        audio: if video { vec![AudioStream::default(); 2] } else { vec![] },
        bytes: fs::metadata(path).ok()?.len(),
        ..Default::default()
    };
    Some((if video { MediaKind::Video } else { MediaKind::Image }, info))
}

fn project_with(path: &Path) -> Project {
    let mut p = Project::new(1920, 1080, Fps::new(30, 1), 2, 2);
    let (kind, info) = probe(path).unwrap();
    let id = MediaId(p.new_id());
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    p.media.push(
        serde_json::from_value(serde_json::json!({
            "id": id, "path": path, "name": name, "kind": kind, "info": info
        }))
        .unwrap(),
    );
    edit::add_media(&mut p, &[id], Time::ZERO, None, edit::Place::Overwrite, s(5.0));
    p
}

#[test]
fn saved_projects_find_their_media_again() {
    let dir = tempfile::tempdir().unwrap();
    let video = touch(&dir.path().join("a/media/clip.mp4"), "video");
    let p = project_with(&video);
    let at = dir.path().join("a/proj.qedit");
    file::save(&p, &at).unwrap();
    let (back, notes) = file::load(&at).unwrap();
    assert!(notes.is_empty() && !back.media[0].offline);
    assert_eq!(back.media[0].rel.as_deref(), Some("media/clip.mp4"));
    assert_eq!(back.sequences, p.sequences);

    // the folder moves as a whole
    fs::rename(dir.path().join("a"), dir.path().join("b")).unwrap();
    let (moved, notes) = file::load(&dir.path().join("b/proj.qedit")).unwrap();
    assert!(notes.is_empty() && moved.media[0].path.is_file());

    // the media moves elsewhere: offline, nothing dropped, found again by name and size
    fs::create_dir_all(dir.path().join("c/deep")).unwrap();
    touch(&dir.path().join("c/clip.mp4"), "another size");
    fs::rename(dir.path().join("b/media/clip.mp4"), dir.path().join("c/deep/Clip.mp4")).unwrap();
    let (mut lost, notes) = file::load(&dir.path().join("b/proj.qedit")).unwrap();
    assert!(lost.media[0].offline && notes[0].contains("clip.mp4"));
    assert_eq!(lost.seq().clips().count(), 3);
    assert_eq!(file::find_missing(&mut lost, &dir.path().join("c")), 1);
    assert!(!lost.media[0].offline && lost.media[0].path.ends_with("deep/Clip.mp4"));
    let id = lost.media[0].id;
    assert!(!file::relink(&mut lost, id, &dir.path().join("nothing")));
}

#[test]
fn bad_project_files_say_what_is_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("x.qedit");
    let error = |text: &str| {
        touch(&at, text);
        file::load(&at).unwrap_err().to_string()
    };
    assert!(error("{ broken").contains("damaged"));
    assert!(error("").contains("damaged"));
    assert!(error("[1, 2]").contains("damaged"));
    assert!(error(r#"{"format": 99}"#).contains("newer version"));
    assert!(error(r#"{"format": 2, "clips": []}"#).contains("older version"));
    assert!(file::load(&dir.path().join("none.qedit")).is_err());
    assert!(legacy::load(&touch(&at, r#"{"clips": 5}"#), &probe).is_err());
    // an empty project, with the mark some editors put in front
    let empty = Project::new(640, 360, Fps::default(), 1, 1);
    touch(&at, &format!("\u{feff}{}", serde_json::to_string(&empty).unwrap()));
    assert_eq!(file::load(&at).unwrap().0, empty);
}

#[test]
fn old_projects_are_converted() {
    let dir = tempfile::tempdir().unwrap();
    touch(&dir.path().join("v.mp4"), "video");
    let data = serde_json::json!({
        "app": "q-edit", "format": 1, "frame": [1080, 1920], "fps": 30.0, "outsize": "720x1280",
        "crop": [0, 100, 1080, 1000], "marks": [1.0, null], "markers": [[2.0, "Here"]],
        "vtracks": [{"hidden": false}, {"hidden": true, "name": "Top"}], "atracks": [{"vol": -6, "duck": true}],
        "clips": [
            {"id": 1, "kind": "v", "track": 0, "path": "C:/gone/v.mp4", "rel": "v.mp4", "start": 0, "inp": 2,
             "dur": 4, "link": 7, "speed": 200, "zoom": 1.5, "crop_l": 10, "flip_h": true, "blur_bg": true},
            {"id": 2, "kind": "a", "track": 0, "path": "C:/gone/v.mp4", "rel": "v.mp4", "start": 0, "inp": 2,
             "dur": 4, "link": 7, "speed": 200, "volume": -3, "pan": 0.5, "stream": 1, "clean": true},
            {"id": 3, "kind": "v", "track": 0, "path": "C:/gone/missing.mp4", "start": 4, "inp": 1,
             "dur": 3, "trans": 0.5, "trans_kind": "Slide from the right"},
            {"id": 4, "kind": "v", "track": 1, "path": "stand-in.png", "start": 0, "inp": 0, "dur": 2,
             "caption": "Hi there", "words": [[0, 0.5, "Hi"], [0.6, 1.0, "there"]], "pos_y": -500,
             "anim": "Pop", "hl_color": "Red", "box": 75},
            {"id": 5, "kind": "v", "track": 2, "path": "stand-in.png", "start": 1, "inp": 0, "dur": 2,
             "caption": "Blur box", "blur": true, "hide": "Pixelate", "box_w": 40},
            {"kind": "v", "start": "soon"}
        ]
    });
    let at = touch(&dir.path().join("old.qedit"), &data.to_string());
    let (p, notes) = file::open(&at, &probe).unwrap();
    let q = p.seq();
    assert_eq!((q.width, q.height, q.fps), (1080, 1920, Fps::new(60, 1)));
    assert_eq!((q.video.len(), q.audio.len(), p.media.len()), (3, 1, 2));
    assert_eq!(q.out_size, Some((720, 1280)));
    assert_eq!(q.crop, Some(Rect { x: 0.0, y: 100.0, w: 1080.0, h: 1000.0 }));
    assert_eq!((q.mark_in, q.mark_out, q.markers[0].name.as_str()), (Some(s(1.0)), None, "Here"));
    assert!(!q.video[1].on && q.video[1].name.as_deref() == Some("Top"));
    assert!(q.audio[0].duck && q.audio[0].gain == -6.0);
    let (v, a) = (&q.video[0].clips[0], &q.audio[0].clips[0]);
    assert!(v.link.is_some() && v.link == a.link && v.flip_h && v.backdrop == Backdrop::Blur);
    // cropped by a tenth: old versions enlarged the rest to the full width again
    assert_eq!((v.speed, v.offset), (2.0, s(2.0)));
    assert!((v.props.at(Prop::Zoom, s(0.0)) - 150.0 / 0.9).abs() < 1e-6);
    assert_eq!((a.props.at(Prop::Pan, s(0.0)), a.clean_voice), (50.0, true));
    assert_eq!(a.source, Source::Media { id: v.media().unwrap(), stream: 1 });
    let lost = &q.video[0].clips[1];
    assert_eq!(lost.trans_in.unwrap().kind, TransitionKind::SlideLeft);
    assert!(p.media_of(lost).unwrap().offline && p.media_of(lost).unwrap().info.dur == s(4.0));
    let text = q.video[1].clips[0].text().unwrap();
    assert!(text.caption && text.highlight && text.words.len() == 2 && text.anim_in == TextAnim::Pop);
    assert_eq!((text.highlight_color, text.box_opacity), (Color::rgb(255, 60, 60), 75.0));
    assert!(matches!(q.video[2].clips[0].source, Source::Hide { style: HideStyle::Pixels, .. }));
    assert!(
        notes.iter().any(|n| n.contains("missing.mp4")) && notes.iter().any(|n| n.starts_with("1 damaged"))
    );
    // nothing at all in it
    let (p, notes) = legacy::convert(&serde_json::json!({"clips": []}), dir.path(), &probe);
    assert!(notes.is_empty() && p.seq().width == 1920 && p.seq().video.len() == 1);
}

#[test]
fn templates_keep_their_own_copies() {
    home();
    let dir = tempfile::tempdir().unwrap();
    let logo = touch(&dir.path().join("logo.png"), "logo");
    let p = project_with(&logo);
    let ids: Vec<ClipId> = p.seq().clips().map(|c| c.1.id).collect();
    assert!(templates::save(&p, &[], "Nothing", false, None).is_err());
    assert!(templates::save(&p, &ids, "  ", false, None).is_err());
    let t = templates::save(&p, &ids, "My: logo?", true, Some(b"png")).unwrap();
    templates::save(&p, &ids, "my: LOGO?", true, None).unwrap(); // replaces it
    fs::remove_file(&logo).unwrap();

    // one from version 2
    let old = qedit_core::paths::user_dir().join("templates/Intro");
    touch(&old.join("pic.png"), "pic");
    let data = serde_json::json!({"frame": [1080, 1920], "template": {"name": "Intro"}, "clips": [
        {"id": 1, "kind": "v", "track": 1, "path": "C:/gone/pic.png", "rel": "pic.png", "start": 0, "inp": 0,
         "dur": 5, "fill": true}]});
    touch(&old.join("template.qedit"), &data.to_string());

    let all = templates::list();
    assert_eq!(
        all.iter().map(|t| (t.name.as_str(), t.old)).collect::<Vec<_>>(),
        [("Intro", true), ("my: LOGO?", false)]
    );
    for t in &all {
        let (p, notes) = templates::load(t, &probe).unwrap();
        assert!(notes.is_empty() && !p.media[0].offline && !p.media[0].path.starts_with(&t.dir));
        assert!(p.seq().clips().all(|c| c.1.fill));
        templates::rename(t, "Renamed").unwrap();
        templates::delete(t).unwrap();
        assert!(p.media[0].path.is_file(), "the project keeps its copy");
    }
    assert!(templates::list().is_empty() && !t.dir.exists());
}

#[test]
fn unsaved_work_and_old_versions_are_kept() {
    home();
    let dir = tempfile::tempdir().unwrap();
    let p = Project::new(1280, 720, Fps::default(), 1, 1);
    let running = autosave::Recovery::new().unwrap();
    running.write(&p, Some(Path::new("x.qedit"))).unwrap();
    assert!(autosave::leftovers().is_empty(), "a running q-edit's work is not left over");
    drop(running); // as a crash would
    let left = autosave::leftovers();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].project.as_deref(), Some(Path::new("x.qedit")));
    assert_eq!(file::load(&left[0].file).unwrap().0, p);
    autosave::discard(&left[0]);
    let tidy = autosave::Recovery::new().unwrap();
    tidy.write(&p, None).unwrap();
    tidy.close();
    autosave::Recovery::new().unwrap(); // crashed without unsaved work
    assert!(autosave::leftovers().is_empty());

    let at = dir.path().join("p.qedit");
    for i in 0..5 {
        touch(&at, &format!("version {i}"));
        autosave::backup(&at, 3).unwrap();
        autosave::backup(&at, 3).unwrap(); // unchanged: not twice
    }
    let kept: Vec<String> = autosave::backups(&at).iter().map(|f| fs::read_to_string(f).unwrap()).collect();
    assert_eq!(kept, ["version 4", "version 3", "version 2"]);
}

#[test]
fn subtitles_in_any_encoding() {
    let srt = "1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>{\\an8}Tűz &amp; víz</i>\r\nsecond\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\n3 < 4\r\n";
    let expect = ["Tűz & víz\nsecond", "3 < 4"];
    let texts =
        |bytes: &[u8]| subtitles::parse_subtitles(bytes).into_iter().map(|c| c.text).collect::<Vec<_>>();
    assert_eq!(texts(srt.as_bytes()), expect);
    assert_eq!(texts(format!("\u{feff}{srt}").as_bytes()), expect);
    let wide: Vec<u8> = srt.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(texts(&wide), expect);
    assert_eq!(texts(&[&[0xff, 0xfe][..], &wide].concat()), expect);
    assert_eq!(subtitles::decode(b"T\xfbz \xf5 \x9a"), "Tűz ő š");
    assert_eq!(subtitles::decode(b"d\xe9j\xe0 \x93vu\x94"), "déjà “vu”");
    let vtt = "WEBVTT\n\nNOTE hi\n\nintro\n00:01.000 --> 00:02.000 align:start\nHello\n\n00:05.000 --> 00:04.000\nbackwards\n";
    assert_eq!(texts(vtt.as_bytes()), ["Hello"]);
    assert!(texts(b"").is_empty() && texts(b"--> \n-->x").is_empty());

    let cues = subtitles::parse_subtitles(srt.as_bytes());
    for written in [subtitles::to_srt(&cues), subtitles::to_vtt(&cues)] {
        assert_eq!(subtitles::parse_subtitles(written.as_bytes()), cues);
    }
    assert_eq!(subtitles::to_text(&cues), "Tűz & víz second\n3 < 4\n");
}

#[test]
fn words_become_captions() {
    let word = |a: f64, b: f64, t: &str| Word { start: s(a), end: s(b), text: t.into() };
    let words =
        [word(0.0, 0.4, "One"), word(0.4, 0.8, "two."), word(1.0, 1.4, "Three"), word(3.0, 3.4, "four")];
    let caps = captions::group_words(&words, captions::LONG);
    assert_eq!(caps.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["One two.", "Three", "four"]);
    assert_eq!((caps[0].end, caps[2].end), (s(1.0), s(3.7)));
    // a long phrase is cut evenly, without a stray last word
    let many: Vec<Word> = (0..9).map(|i| word(i as f64 * 0.3, i as f64 * 0.3 + 0.3, "word")).collect();
    let parts = captions::group_words(&many, captions::SHORT);
    assert_eq!(parts.iter().map(|c| c.words.len()).collect::<Vec<_>>(), [3, 3, 3]);
    assert!(captions::group_words(&[], 18).is_empty());
}

#[test]
fn captions_are_edited_together() {
    home();
    let mut p = Project::new(1920, 1080, Fps::new(30, 1), 1, 1);
    let styles = captions::styles();
    assert!(styles.len() >= 12);
    let cap = |a: f64, b: f64, text: &str| captions::Caption {
        start: s(a),
        end: s(b),
        text: text.into(),
        words: text
            .split(' ')
            .enumerate()
            .map(|(i, w)| Word {
                start: s(a + i as f64 * 0.5),
                end: s(a + i as f64 * 0.5 + 0.5),
                text: w.into(),
            })
            .collect(),
    };
    let found = [cap(1.0, 3.0, "Hello big World"), cap(2.0, 4.0, "over lap"), cap(5.0, 6.0, "hello")];
    let ids = captions::add_captions(&mut p, &found, &styles[0]);
    assert_eq!((ids.len(), p.seq().video.len()), (3, 3));
    assert_eq!(captions::caption_ids(&p).len(), 3);
    let text = |p: &Project, id| p.seq().clip(id).unwrap().text().unwrap().clone();
    let first = captions::caption_ids(&p)[0];
    assert_eq!(text(&p, first).words[1].start, s(0.5));

    assert_eq!(captions::find_replace(&mut p, "HELLO", "Hi", false), 2);
    assert_eq!(captions::find_replace(&mut p, "", "x", false), 0);
    assert_eq!(captions::find_replace(&mut p, "world", "x", true), 0);
    assert_eq!(text(&p, first).text, "Hi big World");

    let right = captions::split_at_word(&mut p, first, 2).unwrap();
    assert_eq!((text(&p, first).text.as_str(), text(&p, right).text.as_str()), ("Hi big", "World"));
    assert_eq!(p.seq().clip(right).unwrap().start, s(2.0));
    assert!(captions::split_at_word(&mut p, right, 1).is_none());
    assert_eq!(captions::merge(&mut p, right, first), Some(first));
    let merged = p.seq().clip(first).unwrap();
    assert_eq!((merged.dur, text(&p, first).words[2].start), (s(2.0), s(1.0)));

    captions::set_text(&mut p, first, "Just two");
    assert_eq!(text(&p, first).words.len(), 2);
    captions::shift_all(&mut p, s(1.0));
    assert_eq!(p.seq().clip(first).unwrap().start, s(2.0));

    captions::save_style("Mine", &styles[1].text, 0.1).unwrap();
    assert!(captions::save_style("classic", &styles[1].text, 0.1).is_err());
    let mine = captions::styles().pop().unwrap();
    assert!(mine.own && mine.name == "Mine");
    captions::apply_style(&mut p, &[first], &mine, true);
    assert_eq!((text(&p, first).text.as_str(), text(&p, first).box_opacity), ("Just two", 75.0));
    assert_eq!(p.seq().clip(first).unwrap().props.at(Prop::PosY, s(0.0)), 108.0);
    captions::delete_style("Mine").unwrap();
    assert_eq!(captions::styles().len(), styles.len());
    assert_eq!(subtitles::cues_of(p.seq()).len(), 3);
}
