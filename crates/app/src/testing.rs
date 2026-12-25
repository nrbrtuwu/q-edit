//! The whole window without a screen, for tests and for the pictures in the README.
//!
//! ```ignore
//! let mut s = Stage::new(|app| app.set_project(testing::sample(), None));
//! s.click("Edit");
//! s.picture("menu"); // target/pictures/menu.png
//! ```
use crate::App;
use crate::settings::{Memory, Settings};
use egui::{Context, Id, Key, Modifiers, Response, Sense, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};
use qedit_core::*;
use std::path::PathBuf;

/// The window of q-edit, drawn into memory.
///
/// Only one thread at a time has any, since software renderers don't like company.
pub struct Stage(Harness<'static, Option<App>>, #[expect(dead_code)] ReentrantMutexGuard<'static, ()>);

static ONE: ReentrantMutex<()> = ReentrantMutex::new(());

impl Stage {
    /// 1600x950 points; `setup` prepares the program before the first frame.
    pub fn new(setup: impl FnOnce(&mut App) + 'static) -> Stage {
        Stage::sized(vec2(1600.0, 950.0), 1.0, setup)
    }
    /// With another size and scale (pixels per point).
    pub fn sized(size: Vec2, scale: f32, setup: impl FnOnce(&mut App) + 'static) -> Stage {
        let alone = ONE.lock();
        let mut setup = Some(setup);
        let builder =
            Harness::builder().with_size(size).with_pixels_per_point(scale).with_max_steps(12).wgpu();
        let harness = builder.build_ui_state(
            move |ui, app: &mut Option<App>| {
                let app = app.get_or_insert_with(|| {
                    let mut settings = Settings::default();
                    settings.look.animations = false;
                    let mut app = App::new(ui.ctx(), settings, Memory::default(), false);
                    if let Some(f) = setup.take() {
                        f(&mut app);
                    }
                    app
                });
                let all = ui.ctx().content_rect();
                app.frame(&mut ui.new_child(egui::UiBuilder::new().max_rect(all)));
            },
            None,
        );
        let mut s = Stage(harness, alone);
        s.run();
        s
    }
    pub fn app(&mut self) -> &mut App {
        self.0.state_mut().as_mut().expect("made in the first frame")
    }
    /// Frames until nothing moves any more, or a few if something always does.
    pub fn run(&mut self) {
        self.0.run_ok();
    }
    /// The harness, for everything this doesn't have.
    pub fn harness(&mut self) -> &mut Harness<'static, Option<App>> {
        &mut self.0
    }
    /// Clicks on the first thing called this.
    pub fn click(&mut self, name: &str) {
        let found = self.0.query_all_by_label(name).next().map(|n| n.rect().center());
        let at = found.unwrap_or_else(|| panic!("nothing is called {name:?}"));
        self.hover(at.x, at.y);
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Primary, Modifiers::NONE);
            self.0.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
            self.0.step();
        }
        self.run();
    }
    /// Whether something with this name is there.
    pub fn has(&mut self, name: &str) -> bool {
        self.0.query_all_by_label(name).next().is_some()
    }
    pub fn hover(&mut self, x: f32, y: f32) {
        self.0.hover_at(egui::pos2(x, y));
        self.0.step();
    }
    /// Presses keys and lets them go.
    pub fn key(&mut self, m: Modifiers, key: Key) {
        self.0.key_press_modifiers(m, key);
        self.run();
    }
    pub fn type_text(&mut self, text: &str) {
        self.0.event(egui::Event::Text(text.to_owned()));
        self.run();
    }
    /// Renders the window to target/pictures/<name>.png (or the folder in QEDIT_PICTURES).
    pub fn picture(&mut self, name: &str) -> PathBuf {
        let dir = std::env::var_os("QEDIT_PICTURES").map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures"),
            PathBuf::from,
        );
        std::fs::create_dir_all(&dir).expect("a folder for the pictures");
        let file = dir.join(format!("{name}.png"));
        self.0.render().expect("a picture").save(&file).expect("a file for the picture");
        file
    }
}

/// The program without a window, for tests of what commands do.
pub fn app(p: Project) -> App {
    let mut app = App::new(&Context::default(), Settings::default(), Memory::default(), false);
    app.set_project(p, None);
    app
}

/// A `Response` of nothing, for tests that need one.
pub fn response() -> Response {
    let mut out = None;
    let ctx = Context::default();
    crate::theme::apply(&ctx, &Default::default());
    let mut frame = ctx.run_ui(Default::default(), |ui| {
        out = Some(ui.interact(egui::Rect::ZERO, Id::unique("test"), Sense::hover()));
    });
    frame.textures_delta.clear();
    out.expect("one frame ran")
}

fn media(p: &mut Project, name: &str, kind: MediaKind, secs: f64, sound: bool) -> MediaId {
    let id = MediaId(p.new_id());
    let info = MediaInfo {
        dur: Time::from_secs(secs),
        width: if kind == MediaKind::Audio { 0 } else { 1920 },
        height: if kind == MediaKind::Audio { 0 } else { 1080 },
        fps: (kind == MediaKind::Video).then(|| Fps::new(30, 1)),
        codec: if kind == MediaKind::Image { "png".into() } else { "h264".into() },
        audio: if sound { vec![AudioStream::default()] } else { vec![] },
        ..Default::default()
    };
    p.media.push(Media {
        id,
        path: format!("C:/Media/{name}").into(),
        rel: None,
        name: name.into(),
        kind,
        info,
        bin: None,
        label: Label::None,
        mark_in: None,
        mark_out: None,
        proxy: None,
        offline: false,
    });
    id
}

/// A project with a bit of everything: videos with their sound, a picture, titles, captions, music, a transition,
/// markers. Its files don't exist.
pub fn sample() -> Project {
    let mut p = Project::new(1920, 1080, Fps::new(30, 1), 3, 2);
    let s = Time::from_secs;
    let coast = media(&mut p, "Coast road.mp4", MediaKind::Video, 24.0, true);
    let harbour = media(&mut p, "Harbour at dawn.mp4", MediaKind::Video, 18.0, true);
    let cafe = media(&mut p, "Café interview.mp4", MediaKind::Video, 41.0, true);
    let map = media(&mut p, "Map.png", MediaKind::Image, 0.0, false);
    let music = media(&mut p, "Morning theme.wav", MediaKind::Audio, 95.0, true);
    let mut start = Time::ZERO;
    for (m, dur) in [(coast, 7.5), (harbour, 5.0), (cafe, 11.0), (coast, 6.5)] {
        let link = Some(LinkId(p.new_id()));
        for kind in [TrackKind::Video, TrackKind::Audio] {
            let id = ClipId(p.new_id());
            let clip = Clip { link, ..Clip::new(id, Source::Media { id: m, stream: 0 }, start, s(dur)) };
            p.seq_mut().tracks_mut(kind)[0].clips.push(clip);
        }
        start += s(dur);
    }
    let id = ClipId(p.new_id());
    p.seq_mut().video[1].clips.push(Clip::new(id, Source::Media { id: map, stream: 0 }, s(8.5), s(3.5)));
    for (text, at, dur) in [("Along the coast", 1.0, 4.0), ("Harbour, 6 am", 14.0, 3.5)] {
        let id = ClipId(p.new_id());
        let text = Text { text: text.into(), ..Default::default() };
        p.seq_mut().video[2].clips.push(Clip::new(id, Source::Text(Box::new(text)), s(at), s(dur)));
    }
    let id = ClipId(p.new_id());
    p.seq_mut().audio[1].clips.push(Clip::new(
        id,
        Source::Media { id: music, stream: 0 },
        Time::ZERO,
        s(30.0),
    ));
    let dissolve = Transition { kind: TransitionKind::Dissolve, dur: s(0.5), ease: Ease::InOut };
    p.seq_mut().video[0].clips[1].trans_in = Some(dissolve);
    for (t, name) in [(5.0, "Voice starts"), (12.5, "Interview")] {
        let id = MarkerId(p.new_id());
        let marker = Marker {
            id,
            t: s(t),
            dur: Time::ZERO,
            name: name.into(),
            note: String::new(),
            label: Label::Blue,
        };
        p.seq_mut().markers.push(marker);
    }
    p
}
