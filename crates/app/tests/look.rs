//! Pictures of the window, to look at after a change: `cargo test -p q-edit --test look -- --ignored`. They land in
//! target/pictures (or the folder in QEDIT_PICTURES).
use egui::{Align, Key, Modifiers, vec2};
use q_edit::icons::Icon;
use q_edit::theme::{self, theme};
use q_edit::widgets::{self as w, *};
use q_edit::{App, Dialog, Panel, Tone, testing, testing::Stage};
use qedit_core::{Color, Meta, Prop, Time, Unit};
use std::borrow::Cow;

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

#[test]
#[ignore = "makes pictures to look at"]
fn workspaces() {
    let mut s = Stage::new(sample);
    s.picture("edit");
    for name in ["Color", "Audio", "Captions", "Export"] {
        s.click(name);
        s.picture(&name.to_lowercase());
    }
    let mut s = Stage::sized(vec2(1600.0, 950.0), 1.5, sample);
    s.picture("edit-150");
    let mut s = Stage::sized(vec2(1024.0, 640.0), 1.0, sample);
    s.picture("edit-small");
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
    std::thread::sleep(std::time::Duration::from_millis(400));
    s.run();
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
