//! Pictures of the window, to look at after a change: `cargo test -p q-edit --test look -- --ignored`. They land in
//! target/pictures (or the folder in QEDIT_PICTURES).
use egui::{Align, Key, Modifiers, vec2};
use q_edit::icons::Icon;
use q_edit::theme::{self, theme};
use q_edit::widgets::{self as w, *};
use q_edit::{App, Dialog, Panel, Tone, testing, testing::Stage};
use qedit_core::captions;
use qedit_core::{Between, Color, Meta, Prop, Source, Time, TrackKind, Unit};
use std::borrow::Cow;
use std::time::{Duration, Instant};

fn sample(app: &mut App) {
    app.set_project(testing::sample(), Some("C:/Videos/Wander.qedit".into()));
    app.seek(Time::from_secs(6.0));
    app.status.card = "AMD Radeon RX 9060 XT".into();
    app.status.backend = "Vulkan".into();
    app.status.cache = Some((820_000_000, 2_000_000_000));
    for (name, speed) in [("Change opacity", 1.2), ("Change speed", 1.5), ("Move clip", 1.0)] {
        app.ed.edit(name, |p| p.seq_mut().video[0].clips[0].speed = speed);
    }
    app.ed.undo();
}

/// A frame of the demo footage as the poster of a project.
fn poster(video: &str, to: &std::path::Path) {
    let from = testing::demo().join(format!("{video}.mp4"));
    if from.exists() {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        let args = ["-v", "error", "-y", "-ss", "4", "-i"];
        let mut c = std::process::Command::new("ffmpeg");
        c.args(args).arg(from).args(["-frames:v", "1", "-vf", "scale=480:-2"]).arg(to).status().unwrap();
    }
}

/// Frames until pictures, thumbnails and waveforms are there.
fn settle(s: &mut Stage) {
    let end = Instant::now() + Duration::from_secs(20);
    let least = Instant::now() + Duration::from_millis(3000);
    s.run();
    while Instant::now() < least
        || (Instant::now() < end && (s.app().ui.viewer.busy() || !s.app().jobs.list().is_empty()))
    {
        std::thread::sleep(Duration::from_millis(15));
        s.harness().step();
    }
    s.run();
}

/// The sample as in the pictures of the README: a grade, styled captions, the logo in a corner, a bigger title.
fn showcase(app: &mut App) {
    let mut p = testing::sample();
    let texts = |p: &qedit_core::Project, caption: bool| -> Vec<qedit_core::ClipId> {
        let all = p.seq().video[2].clips.iter();
        all.filter(|c| c.is_caption() == caption).map(|c| c.id).collect()
    };
    let style = |name: &str| captions::styles().into_iter().find(|s| s.name == name).expect("a style");
    let (small, big) = (texts(&p, true), texts(&p, false));
    captions::apply_style(&mut p, &small, &style("Classic"), true);
    captions::apply_style(&mut p, &big, &style("Title"), false);
    let seq = p.seq_mut();
    if let Source::Text(t) = &mut seq.video[2].clips[5].source {
        t.size *= 2.0;
    }
    for (prop, v) in [(Prop::Contrast, 12.0), (Prop::Saturation, 18.0), (Prop::Temperature, 14.0)] {
        seq.video[0].clips[0].props.set(prop, Time::ZERO, v);
    }
    let logo = &mut seq.video[1].clips[1];
    (logo.start, logo.dur) = (Time::from_secs(13.0), Time::from_secs(17.0));
    for (prop, v) in [(Prop::Zoom, 22.0), (Prop::PosX, 800.0), (Prop::PosY, 380.0)] {
        logo.props.set(prop, Time::ZERO, v);
    }
    app.set_project(p, Some("C:/Videos/Wander.qedit".into()));
    app.status.card = "AMD Radeon RX 9060 XT".into();
    app.status.backend = "Vulkan".into();
    app.status.cache = Some((820_000_000, 2_000_000_000));
    app.seek(Time::from_secs(3.0));
    let id = app.ed.project().seq().video[0].clips[0].id;
    app.sel.set_clips([id]);
}

/// One picture of the atlas: name, size, scale, and how to get there.
type Shot = (&'static str, (f32, f32), f32, fn(&mut Stage));

const FULL: (f32, f32) = (1600.0, 950.0);
const SMALL: (f32, f32) = (1280.0, 720.0);
const LARGE: (f32, f32) = (2560.0, 1440.0);

fn at(s: &mut Stage, workspace: &str) {
    s.app().dock.show_workspace(workspace);
    s.run();
}
fn run(s: &mut Stage, command: &str) {
    s.app().run(command);
    s.run();
}
fn panel(s: &mut Stage, p: Panel) {
    s.app().dock.show_panel(p);
    s.run();
}
fn pick(s: &mut Stage, kind: TrackKind, track: usize, clip: usize) {
    let id = s.app().ed.project().seq().tracks(kind)[track].clips[clip].id;
    s.app().sel.set_clips([id]);
    s.run();
}

/// A sound is selected that has a style, with the numbers of it on the audio page.
fn sound_style(s: &mut Stage) {
    let app = s.app();
    let id = app.ed.project().seq().audio.iter().flat_map(|t| &t.clips).next().map(|c| c.id);
    app.sel.clips.only(id.expect("a sound"));
    app.run("sound-slowed-reverb");
    s.run();
}

/// Every workspace, panel, dialog and menu with the demo footage (QEDIT_DEMO). QEDIT_LOOK=edit,color makes only those
/// whose names start like this.
const ATLAS: &[Shot] = &[
    ("edit", FULL, 1.0, |_| {}),
    ("edit-1280", SMALL, 1.0, |_| {}),
    ("edit-2560", LARGE, 1.0, |_| {}),
    ("edit-150", (1280.0, 760.0), 1.5, |_| {}),
    ("color", FULL, 1.0, |s| at(s, "Colour")),
    ("color-1280", SMALL, 1.0, |s| at(s, "Colour")),
    ("color-looks", FULL, 1.0, |s| {
        at(s, "Colour");
        s.click("Looks");
    }),
    ("color-compare", FULL, 1.0, |s| {
        at(s, "Colour");
        pick(s, TrackKind::Video, 0, 1);
        seek(s, 10.8);
        s.click("Compare");
    }),
    ("audio", FULL, 1.0, |s| {
        at(s, "Audio");
        pick(s, TrackKind::Audio, 1, 0);
    }),
    ("audio-1280", SMALL, 1.0, |s| at(s, "Audio")),
    ("beat-cut", FULL, 1.0, |s| {
        run(s, "beats-find");
        settle(s);
        s.app().sel.clear();
        run(s, "cut-to-beat");
    }),
    ("beat-hits", (1280.0, 760.0), 1.5, |s| {
        run(s, "beats-find");
        settle(s);
        run(s, "hits-on-beat");
    }),
    ("beat-speed", FULL, 1.0, |s| {
        run(s, "beats-find");
        settle(s);
        run(s, "speed-on-beat");
    }),
    ("edit-looks", FULL, 1.0, |s| {
        panel(s, Panel::Effects);
        s.click("Looks");
    }),
    ("edit-shots", FULL, 1.0, |s| {
        pick(s, TrackKind::Video, 0, 0);
        run(s, "split-at-shots");
        settle(s);
    }),
    ("edit-speed", FULL, 1.0, |s| {
        pick(s, TrackKind::Video, 0, 0);
        run(s, "ramp-bullet");
        let id = s.app().ed.project().seq().video[0].clips[0].id;
        s.app().ed.edit("x", |p| p.seq_mut().clip_mut(id).unwrap().between = Between::Motion);
        s.click("Transform");
    }),
    ("beat-made", FULL, 1.0, |s| {
        run(s, "beats-find");
        settle(s);
        s.app().sel.clear();
        run(s, "cut-to-beat");
        s.click("Cut");
        settle(s);
    }),
    ("captions", FULL, 1.0, |s| {
        at(s, "Captions");
        pick(s, TrackKind::Video, 2, 0);
    }),
    ("captions-1280", SMALL, 1.0, |s| at(s, "Captions")),
    ("export", FULL, 1.0, |s| at(s, "Export")),
    ("export-1280", SMALL, 1.0, |s| at(s, "Export")),
    ("panel-effects", FULL, 1.0, |s| panel(s, Panel::Effects)),
    ("panel-sounds", FULL, 1.0, |s| {
        panel(s, Panel::Sounds);
        sound_style(s);
    }),
    ("panel-sounds-150", (1280.0, 760.0), 1.5, |s| panel(s, Panel::Sounds)),
    ("panel-titles", FULL, 1.0, |s| {
        panel(s, Panel::Titles);
        panel(s, Panel::History);
    }),
    ("panel-markers", FULL, 1.0, |s| {
        panel(s, Panel::Markers);
        s.app().sel.clear();
    }),
    ("panel-source", FULL, 1.0, |s| {
        let m = s.app().ed.project().media[1].id;
        q_edit::panels::source::open(s.app(), m, None);
        panel(s, Panel::Source);
    }),
    ("dialog-new", FULL, 1.0, |s| run(s, "new")),
    ("dialog-project", FULL, 1.0, |s| run(s, "project-settings")),
    ("dialog-goto", FULL, 1.0, |s| run(s, "go-time")),
    ("dialog-preferences", FULL, 1.0, |s| run(s, "preferences")),
    ("dialog-shortcuts", FULL, 1.0, |s| run(s, "shortcuts")),
    ("dialog-keyboard", FULL, 1.0, |s| {
        run(s, "shortcuts");
        s.click("Keyboard");
    }),
    ("dialog-search", FULL, 1.0, |s| run(s, "search")),
    ("dialog-search-one", FULL, 1.0, |s| {
        run(s, "search");
        s.type_text("ripple del");
    }),
    ("dialog-about", FULL, 1.0, |s| run(s, "about")),
    ("dialog-notices", FULL, 1.0, |s| {
        run(s, "about");
        s.click("Licences");
    }),
    ("dialog-tour", FULL, 1.0, |s| run(s, "tour")),
    ("dialog-whats-new", FULL, 1.0, |s| run(s, "whats-new")),
    ("dialog-record", FULL, 1.0, |s| run(s, "record-voice")),
    ("dialog-captions", FULL, 1.0, |s| {
        pick(s, TrackKind::Audio, 1, 0);
        run(s, "captions-create");
    }),
    ("dialog-templates", FULL, 1.0, |s| run(s, "templates")),
    ("dialog-clean-up", FULL, 1.0, |s| run(s, "clean-up")),
    ("inspector-sound", FULL, 1.0, |s| pick(s, TrackKind::Audio, 1, 0)),
    ("inspector-text", FULL, 1.0, |s| {
        pick(s, TrackKind::Video, 2, 5);
        s.app().seek(Time::from_secs(27.0));
    }),
    ("inspector-none", FULL, 1.0, |s| s.app().sel.clear()),
    ("empty-edit", FULL, 1.0, |s| {
        let p = qedit_core::Project::new(1920, 1080, qedit_core::Fps::new(30, 1), 3, 3);
        s.app().set_project(p, None);
    }),
    ("empty-color", FULL, 1.0, |s| {
        let p = qedit_core::Project::new(1920, 1080, qedit_core::Fps::new(30, 1), 3, 3);
        s.app().set_project(p, None);
        at(s, "Colour");
    }),
    ("empty-captions", FULL, 1.0, |s| {
        let p = qedit_core::Project::new(1920, 1080, qedit_core::Fps::new(30, 1), 3, 3);
        s.app().set_project(p, None);
        at(s, "Captions");
    }),
    ("empty-audio", FULL, 1.0, |s| {
        let p = qedit_core::Project::new(1920, 1080, qedit_core::Fps::new(30, 1), 3, 3);
        s.app().set_project(p, None);
        at(s, "Audio");
    }),
    ("dialog-speed", FULL, 1.0, |s| run(s, "speed")),
    ("dialog-pauses", FULL, 1.0, |s| {
        pick(s, TrackKind::Audio, 1, 0);
        run(s, "cut-pauses");
    }),
    ("dialog-template", FULL, 1.0, |s| run(s, "template-save")),
    ("dialog-properties", FULL, 1.0, |s| {
        let m = s.app().ed.project().media[1].id;
        s.app().sel.media.only(m);
        run(s, "media-properties");
    }),
    ("dialog-marker", FULL, 1.0, |s| {
        run(s, "marker-add");
        run(s, "marker-edit");
    }),
    ("dialog-paste", FULL, 1.0, |s| {
        run(s, "copy-attributes");
        run(s, "copy");
        run(s, "paste-attributes");
    }),
    ("theme-slate", FULL, 1.0, |s| {
        s.app().settings.look.theme = q_edit::settings::Variant::Slate;
        let at = s.find("Split at playhead");
        s.hover(at.0, at.1);
        s.run();
    }),
    ("theme-midnight", FULL, 1.0, |s| {
        s.app().settings.look.theme = q_edit::settings::Variant::Midnight;
        at(s, "Colour");
    }),
    ("menu-add", FULL, 1.0, |s| s.click("Add")),
    ("menu-file", FULL, 1.0, |s| s.click("File")),
    ("menu-clip", FULL, 1.0, |s| s.click("Clip")),
    ("menu-view", FULL, 1.0, |s| s.click("View")),
    ("menu-timeline", FULL, 1.0, |s| s.click("Timeline")),
];

fn seek(s: &mut Stage, secs: f64) {
    s.app().seek(Time::from_secs(secs));
    s.run();
}

/// The pictures of docs/images, twice as large as they are shown.
const README: &[Shot] = &[
    ("readme-main", FULL, 2.0, |_| {}),
    ("readme-captions", FULL, 2.0, |s| {
        at(s, "Captions");
        pick(s, TrackKind::Video, 2, 1);
        seek(s, 5.0);
    }),
    ("readme-colour", FULL, 2.0, |s| {
        at(s, "Colour");
        pick(s, TrackKind::Video, 0, 1);
        seek(s, 10.8);
        let id = s.app().ed.project().seq().video[0].clips[1].id;
        s.app().ed.edit("Grade", |p| {
            let c = p.seq_mut().clip_mut(id).expect("the sea");
            for (prop, v) in [
                (Prop::LiftB, 0.06),
                (Prop::LiftR, -0.04),
                (Prop::GainR, 0.09),
                (Prop::GainB, -0.06),
                (Prop::Contrast, 14.0),
                (Prop::Saturation, 10.0),
            ] {
                c.props.set(prop, Time::ZERO, v);
            }
        });
    }),
    ("readme-sound", FULL, 2.0, |s| {
        at(s, "Audio");
        pick(s, TrackKind::Audio, 1, 0);
        seek(s, 17.0);
        run(s, "zoom-fit");
    }),
    ("readme-export", FULL, 2.0, |s| {
        seek(s, 22.5);
        at(s, "Export");
        run(s, "zoom-fit");
    }),
    ("readme-timeline", FULL, 2.0, |s| {
        let t = &mut s.app().settings.timeline;
        (t.video_height, t.audio_height) = (150.0, 120.0);
        s.app().dock.maximize(Some(Panel::Timeline));
        s.run();
        pick(s, TrackKind::Video, 0, 4);
        seek(s, 22.5);
        run(s, "zoom-fit");
    }),
];

#[test]
#[ignore = "makes the pictures of the README"]
fn readme() {
    render(README);
    let mut s = Stage::sized(vec2(FULL.0, FULL.1), 2.0, recent);
    s.picture("readme-start");
}

/// A start screen with projects.
fn recent(app: &mut App) {
    let videos = [
        ("Wander", "dawn_mountains", 400),
        ("Harbour at night", "city_night", 9_000),
        ("Northern lights", "northern_lights", 90_000),
        ("Shorts, forest", "forest_fog", 700_000),
        ("Two weeks by the sea", "sunset_ocean", 1_900_000),
        ("Above the clouds", "above_clouds", 5_000_000),
    ];
    for (name, video, age) in videos {
        let path: std::path::PathBuf = format!("C:/Videos/Travel/{name}.qedit").into();
        poster(video, &q_edit::files::poster(&path));
        let opened = q_edit::files::now() - age;
        app.memory.recent.push(q_edit::settings::Recent { path, opened });
    }
}

#[test]
#[ignore = "makes pictures to look at"]
fn atlas() {
    render(ATLAS);
}

fn render(shots: &[Shot]) {
    let only = std::env::var("QEDIT_LOOK").unwrap_or_default();
    let wanted = |n: &str| {
        only.is_empty()
            || only.split(',').any(|o| o.strip_suffix('=').map_or(n.starts_with(o), |exact| n == exact))
    };
    for (name, size, scale, how) in shots.iter().filter(|a| wanted(a.0)) {
        let made = std::panic::catch_unwind(|| {
            let mut s = Stage::with_gpu(vec2(size.0, size.1), *scale, showcase);
            how(&mut s);
            settle(&mut s);
            s.picture(name);
            s.app().jobs.cancel_all();
        });
        if made.is_err() {
            eprintln!("no picture of {name}");
        }
    }
}

#[test]
#[ignore = "makes pictures to look at"]
fn start_and_overlays() {
    let mut s = Stage::new(|app| {
        let videos = [
            ("Wander", "dawn_mountains", 400),
            ("Interview with a very long name that has to be cut", "city_night", 9_000),
            ("Trailer", "northern_lights", 90_000),
            ("Upright", "forest_fog", 700_000),
            ("Without a picture", "", 5_000_000),
        ];
        for (name, video, age) in videos {
            let path: std::path::PathBuf = format!("C:/Videos/Summer/{name}.qedit").into();
            poster(video, &q_edit::files::poster(&path));
            let opened = q_edit::files::now() - age;
            app.memory.recent.push(q_edit::settings::Recent { path, opened });
        }
    });
    s.picture("start");
    let mut s = Stage::new(|_| {});
    s.picture("start-first");
    let mut s = Stage::new(sample);
    s.click("View");
    s.picture("menu");
    s.key(Modifiers::NONE, Key::Escape);
    s.key(Modifiers::COMMAND, Key::K);
    s.type_text("pla");
    s.picture("search");
    s.key(Modifiers::NONE, Key::Escape);
    s.key(Modifiers::NONE, Key::F1);
    s.picture("shortcuts");
    s.key(Modifiers::NONE, Key::Escape);
    let app = s.app();
    app.toasts.good("Saved");
    app.toasts.with(
        Tone::Error,
        "The export stopped: the disk is full. Make some room and try again.",
        "Try again",
        |_| {},
    );
    app.jobs.start(
        "Export Wander.mp4",
        |job| {
            job.progress(0.42);
            while !job.cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Ok(())
        },
        |_, _| {},
    );
    std::thread::sleep(std::time::Duration::from_millis(100));
    s.run();
    s.key(Modifiers::COMMAND, Key::N);
    s.picture("dialog");
    s.app().jobs.cancel_all();
}

/// Every widget in most of its states.
struct Gallery {
    text: String,
    name: String,
    color: Color,
    picked: Picked<usize>,
    tab: u8,
    values: [f64; 6],
}

impl Dialog for Gallery {
    fn title(&self) -> Cow<'static, str> {
        "Widgets".into()
    }
    fn width(&self) -> f32 {
        980.0
    }
    fn show(&mut self, _: &mut App, ui: &mut egui::Ui) -> bool {
        let t = theme(ui);
        let v = &mut self.values;
        ui.columns(3, |c| {
            let ui = &mut c[0];
            ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
            ui.horizontal(|ui| {
                Btn::new("Export").icon(Icon::Export).primary().show(ui);
                Btn::new("Normal").show(ui);
                Btn::new("Fit").arrow().show(ui);
            });
            ui.horizontal(|ui| {
                Btn::new("Quiet").quiet().show(ui);
                Btn::new("Delete").danger().show(ui);
                Btn::new("Off").enabled(false).show(ui);
                Btn::new("On").on(true).show(ui);
                Btn::new("Small").small().show(ui);
            });
            ui.horizontal(|ui| {
                IconBtn::new(Icon::Play, "Play").big().show(ui);
                IconBtn::new(Icon::Snap, "Snapping").on(true).show(ui);
                IconBtn::new(Icon::Blade, "Blade").show(ui);
                IconBtn::new(Icon::Link, "Link").enabled(false).show(ui);
                IconBtn::new(Icon::Lock, "Lock").small().show(ui);
                w::spinner(ui, 16.0);
                w::badge(ui, "4K");
                w::badge_colored(ui, "3", t.on_accent, t.accent_fill);
                w::key_caps(ui, "Ctrl+Shift+S");
            });
            let (mut a, mut b) = (true, false);
            ui.horizontal(|ui| {
                w::check(ui, &mut a, "Snap to markers");
                w::check(ui, &mut b, "Loop");
                w::switch(ui, &mut a, "On");
                w::switch(ui, &mut b, "Off");
            });
            ui.horizontal(|ui| {
                w::segmented(ui, &mut self.tab, &[(0, "Fit"), (1, "Fill"), (2, "Original")]);
                w::segmented_icons(
                    ui,
                    &mut self.tab,
                    &[(0, Icon::GridView, "Tiles"), (1, Icon::ListView, "List")],
                );
            });
            w::tabs(ui, &mut self.tab, &[(0, "Video"), (1, "Sound"), (2, "Effects")]);
            w::search_field(ui, &mut self.text, "Search");
            w::text_field(ui, &mut self.name, "Name");
            w::text_area(ui, &mut self.name.clone(), "Text", 2);
            w::progress(ui, Some(0.6), 200.0);
            w::note(ui, "A note explains something in a sentence or two, in small and quiet letters.");

            let ui = &mut c[1];
            let any = v[0] != 100.0 || v[1] != 0.0;
            w::Section::new("Transform").id("g1").changed(any).show(ui, |ui| {
                w::Row::new("Zoom").changed(true).show(ui, |ui| w::slider(ui, &mut v[0], Prop::Zoom.meta()));
                w::row(ui, "Position", |ui| {
                    w::NumberField::new(&mut v[1], Prop::PosX.meta()).show(ui);
                    w::NumberField::new(&mut v[2], Prop::PosY.meta()).show(ui);
                });
                w::row(ui, "Rotation", |ui| {
                    w::dial(ui, &mut v[3], 22.0);
                    w::slider(ui, &mut v[3], Prop::Rotation.meta())
                });
                w::row(ui, "Volume", |ui| {
                    let m =
                        Meta { unit: Unit::Decibel, decimals: 1, step: 0.1, ..w::number(0.0, -60.0, 12.0) };
                    w::slider(ui, &mut v[4], &m)
                });
                w::row(ui, "Mixed", |ui| w::slider_mixed(ui, &mut v[5], Prop::Zoom.meta(), true));
            });
            let mut on = true;
            w::Section::new("Outline").id("g2").switch(&mut on).show(ui, |ui| {
                w::row(ui, "Colour", |ui| w::swatch(ui, &mut self.color, "Colour", true));
                w::row(ui, "Font", |ui| w::combo(ui, &mut self.tab, &[(0, "Montserrat"), (1, "Segoe UI")]));
                ui.add_enabled_ui(false, |ui| {
                    w::row(ui, "Disabled", |ui| w::slider(ui, &mut 40.0, Prop::Zoom.meta()))
                });
            });
            w::Section::new("Folded").id("g3").closed().show(ui, |_| {});
            let mut color = Color::rgb(0xd9, 0x6f, 0xa8);
            w::picker(ui, &mut color, true, egui::Id::unique("picker"));

            let ui = &mut c[2];
            let ids: Vec<usize> = (0..5).collect();
            let room = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 130.0));
            ui.allocate_rect(room, egui::Sense::hover());
            w::at(ui, room, |ui| {
                w::list(ui, "list", &ids, 24.0, &mut self.picked, |ui, i, item| {
                    let r = item.rect.shrink2(vec2(8.0, 0.0));
                    w::text_in(ui.painter(), r, format!("Line {}", i + 1), theme::body(), t.text, Align::Min);
                })
            });
            let room = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 150.0));
            ui.allocate_rect(room, egui::Sense::hover());
            w::at(ui, room, |ui| {
                w::tiles(ui, "tiles", &ids, vec2(84.0, 64.0), &mut self.picked, |ui, i, item| {
                    let (picture, text) = w::tile_ground(ui, item, 16.0);
                    ui.painter().rect_filled(picture, 3.0, t.input);
                    w::text_in(
                        ui.painter(),
                        text,
                        format!("Tile {}", i + 1),
                        theme::small(),
                        t.dim,
                        Align::Min,
                    );
                })
            });
            let (rect, _) = ui.allocate_exact_size(vec2(60.0, 120.0), egui::Sense::hover());
            for (i, (peak, rms, hold)) in [(-8.0, -16.0, -5.0), (-1.0, -9.0, -0.5)].into_iter().enumerate() {
                let r = egui::Rect::from_min_size(rect.min + vec2(i as f32 * 11.0, 0.0), vec2(8.0, 120.0));
                w::meter(ui.painter(), r, Level { peak, rms, hold }, -60.0, &t);
            }
            for item in [
                MenuItem::new("Split").keys("Ctrl+B").icon(Icon::Split),
                MenuItem::new("Snapping").checked(true),
            ] {
                item.show(ui);
            }
            MenuItem::new("Red").dot(t.label(qedit_core::Label::Red).unwrap()).show(ui);
            MenuItem::new("Delete track").danger().icon(Icon::Trash).show(ui);
        });
        true
    }
}

#[test]
#[ignore = "makes pictures to look at"]
fn widgets() {
    let gallery = || Gallery {
        text: "coast".into(),
        name: String::new(),
        color: Color { r: 0x4c, g: 0x8d, b: 0xff, a: 160 },
        picked: Picked::new(),
        tab: 0,
        values: [140.0, 120.0, 0.0, -15.0, -6.0, 50.0],
    };
    for (variant, name) in q_edit::settings::Variant::ALL {
        let mut s = Stage::new(move |app| {
            sample(app);
            app.settings.look.theme = *variant;
            let mut g = gallery();
            g.picked.set([1, 2]);
            app.open(g);
        });
        s.picture(&format!("widgets-{}", name.to_lowercase()));
    }
    let _ = Panel::ALL;
}
