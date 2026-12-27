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
use egui_kittest::kittest::Queryable;
use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup};
use egui_kittest::{Harness, HarnessBuilder, LazyRenderer};
use egui_wgpu::{RenderState, RendererOptions, WgpuSetup};
use qedit_core::*;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// The window of q-edit, drawn into memory. It needs no graphics card, only picture() uses one.
pub struct Stage {
    harness: Harness<'static, Option<App>>,
}

/// One device for all stages: drivers take their time to load, and Windows starts no thread meanwhile. It is Windows'
/// software renderer, so pictures look the same on every PC.
fn device() -> &'static RenderState {
    static ONE: OnceLock<RenderState> = OnceLock::new();
    ONE.get_or_init(|| {
        let mut setup = default_wgpu_setup();
        if let WgpuSetup::CreateNew(s) = &mut setup {
            s.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
            s.device_descriptor = Arc::new(crate::window::device);
        }
        create_render_state(setup, RendererOptions::PREDICTABLE)
    })
}

/// The device with textures of its own, as they belong to one egui context.
fn graphics() -> RenderState {
    let one = device().clone();
    let renderer = egui_wgpu::Renderer::new(&one.device, one.target_format, RendererOptions::PREDICTABLE);
    RenderState { renderer: Arc::new(egui::mutex::RwLock::new(renderer)), ..one }
}

impl Stage {
    /// 1600x950 points; `setup` prepares the program before the first frame.
    pub fn new(setup: impl FnOnce(&mut App) + 'static) -> Stage {
        Stage::sized(vec2(1600.0, 950.0), 1.0, setup)
    }
    /// With another size and scale (pixels per point).
    pub fn sized(size: Vec2, scale: f32, setup: impl FnOnce(&mut App) + 'static) -> Stage {
        let lazy = LazyRenderer::new(|| WgpuTestRenderer::from_render_state(graphics()));
        Stage::build(size, scale, Harness::builder().renderer(lazy), setup)
    }
    /// Like sized(), with `app.gpu` set, for panels that draw with the graphics card: viewer, source, scopes.
    pub fn with_gpu(size: Vec2, scale: f32, setup: impl FnOnce(&mut App) + 'static) -> Stage {
        let gpu = graphics();
        let builder = Harness::builder().renderer(WgpuTestRenderer::from_render_state(gpu.clone()));
        Stage::build(size, scale, builder, |app| {
            app.gpu = Some(gpu);
            setup(app);
        })
    }
    fn build(
        size: Vec2,
        scale: f32,
        builder: HarnessBuilder<Option<App>>,
        setup: impl FnOnce(&mut App) + 'static,
    ) -> Stage {
        let mut setup = Some(setup);
        let harness = builder.with_size(size).with_pixels_per_point(scale).with_max_steps(12).build_ui_state(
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
        let mut s = Stage { harness };
        s.run();
        s
    }
    pub fn app(&mut self) -> &mut App {
        self.harness.state_mut().as_mut().expect("made in the first frame")
    }
    /// Frames until nothing moves any more, or a few if something always does.
    pub fn run(&mut self) {
        self.harness.run_ok();
    }
    /// The harness, for everything this doesn't have.
    pub fn harness(&mut self) -> &mut Harness<'static, Option<App>> {
        &mut self.harness
    }
    /// Clicks on the first thing called this.
    pub fn click(&mut self, name: &str) {
        let at = self.find(name);
        self.hover(at.0, at.1);
        self.button(at, true);
        self.button(at, false);
        self.run();
    }
    /// Presses the left button at a place and lets it go at another one, in steps.
    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.hover(from.0, from.1);
        self.button(from, true);
        for i in 1..=8 {
            let at = |a: f32, b: f32| a + (b - a) * i as f32 / 8.0;
            self.hover(at(from.0, to.0), at(from.1, to.1));
        }
        self.button(to, false);
        self.run();
    }
    /// The left button goes down or up.
    pub fn button(&mut self, at: (f32, f32), pressed: bool) {
        let (pos, button) = (egui::pos2(at.0, at.1), egui::PointerButton::Primary);
        self.harness.event(egui::Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
        self.harness.step();
    }
    /// The middle of the first thing called this.
    pub fn find(&mut self, name: &str) -> (f32, f32) {
        let found = self.harness.query_all_by_label(name).next().map(|n| n.rect().center());
        found.map(|p| (p.x, p.y)).unwrap_or_else(|| panic!("nothing is called {name:?}"))
    }
    /// Whether something with this name is there.
    pub fn has(&mut self, name: &str) -> bool {
        self.harness.query_all_by_label(name).next().is_some()
    }
    pub fn hover(&mut self, x: f32, y: f32) {
        self.harness.hover_at(egui::pos2(x, y));
        self.harness.step();
    }
    /// Presses keys and lets them go.
    pub fn key(&mut self, m: Modifiers, key: Key) {
        self.harness.key_press_modifiers(m, key);
        self.run();
    }
    pub fn type_text(&mut self, text: &str) {
        self.harness.event(egui::Event::Text(text.to_owned()));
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
        let ctx = self.app().ctx.clone();
        let end = Instant::now() + Duration::from_secs(10);
        while crate::pictures::reading(&ctx) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.run();
        self.harness.render().expect("a picture").save(&file).expect("a file for the picture");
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

/// Where the footage of the example `demo_footage` is: the folder in QEDIT_DEMO. Without it the files of the sample
/// project are missing, which most tests don't mind.
pub fn demo() -> PathBuf {
    std::env::var_os("QEDIT_DEMO").map_or_else(|| "C:/Demo".into(), PathBuf::from)
}

fn media(
    p: &mut Project,
    name: &str,
    kind: MediaKind,
    secs: f64,
    (width, height): (u32, u32),
    fps: u32,
) -> MediaId {
    let id = MediaId(p.new_id());
    let sound = AudioStream { rate: 48000, channels: 2, ..Default::default() };
    let info = MediaInfo {
        dur: Time::from_secs(secs),
        width,
        height,
        fps: (fps > 0).then(|| Fps::new(fps, 1)),
        alpha: name == "logo.png",
        codec: if fps > 0 { "h264".into() } else { String::new() },
        audio: if kind == MediaKind::Image { vec![] } else { vec![sound] },
        ..Default::default()
    };
    let path = demo().join(name);
    let name = path.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ");
    let (rel, bin, label, proxy) = (None, None, Label::None, None);
    p.media.push(Media {
        id,
        path,
        rel,
        name,
        kind,
        info,
        bin,
        label,
        mark_in: None,
        mark_out: None,
        proxy,
        beats: None,
        offline: false,
    });
    id
}

/// A project with a bit of everything, made of the demo footage: videos with their sound, pictures, titles, captions,
/// a voice, music, transitions, markers.
pub fn sample() -> Project {
    let mut p = Project::new(1920, 1080, Fps::new(30, 1), 3, 3);
    let s = Time::from_secs;
    let (wide, video) = ((1920, 1080), MediaKind::Video);
    let dawn = media(&mut p, "dawn_mountains.mp4", video, 12.0, wide, 30);
    let ocean = media(&mut p, "sunset_ocean.mp4", video, 10.0, wide, 60);
    let forest = media(&mut p, "forest_fog.mp4", video, 10.0, (1080, 1920), 30);
    let city = media(&mut p, "city_night.mp4", video, 9.0, wide, 30);
    let lights = media(&mut p, "northern_lights.mp4", video, 11.0, wide, 30);
    let clouds = media(&mut p, "above_clouds.mp4", video, 8.0, wide, 30);
    let dunes = media(&mut p, "dunes.png", MediaKind::Image, 0.0, (1920, 1280), 0);
    let logo = media(&mut p, "logo.png", MediaKind::Image, 0.0, (800, 800), 0);
    p.media.last_mut().expect("the logo").info.alpha = true;
    let music = media(&mut p, "music.wav", MediaKind::Audio, 30.0, (0, 0), 0);
    let voice = media(&mut p, "voice_travel.wav", MediaKind::Audio, 20.0, (0, 0), 0);
    let mut start = Time::ZERO;
    for (m, dur) in [(dawn, 6.0), (ocean, 5.0), (forest, 4.5), (city, 5.0), (lights, 5.5), (clouds, 4.0)] {
        let link = Some(LinkId(p.new_id()));
        for kind in [TrackKind::Video, TrackKind::Audio] {
            let id = ClipId(p.new_id());
            let clip = Clip { link, ..Clip::new(id, Source::Media { id: m, stream: 0 }, start, s(dur)) };
            p.seq_mut().tracks_mut(kind)[0].clips.push(clip);
        }
        start += s(dur);
    }
    for (track, m, at, dur) in [(1, dunes, 8.0, 2.5), (1, logo, 24.0, 6.0)] {
        let id = ClipId(p.new_id());
        p.seq_mut().video[track].clips.push(Clip::new(id, Source::Media { id: m, stream: 0 }, s(at), s(dur)));
    }
    for (track, m, at, dur) in [(1, voice, 1.0, 20.0), (2, music, 0.0, 30.0)] {
        let id = ClipId(p.new_id());
        p.seq_mut().audio[track].clips.push(Clip::new(id, Source::Media { id: m, stream: 0 }, s(at), s(dur)));
    }
    for (text, at, dur, caption) in [
        ("Every journey starts with a little curiosity.", 1.0, 3.0, true),
        ("We woke before sunrise", 4.2, 1.8, true),
        ("and watched the mountains turn gold.", 6.0, 2.2, true),
        ("Later the road led us down to the sea,", 8.8, 2.4, true),
        ("through quiet forests,", 11.3, 1.5, true),
        ("Wander", 25.0, 4.5, false),
    ] {
        let id = ClipId(p.new_id());
        let text = Text { text: text.into(), caption, ..Default::default() };
        p.seq_mut().video[2].clips.push(Clip::new(id, Source::Text(Box::new(text)), s(at), s(dur)));
    }
    let dissolve = Transition { kind: TransitionKind::Dissolve, dur: s(0.5), ease: Ease::InOut };
    p.seq_mut().video[0].clips[1].trans_in = Some(dissolve);
    p.seq_mut().video[0].clips[4].trans_in = Some(dissolve);
    for (t, name, label) in
        [(6.0, "Sea", Label::Blue), (15.5, "City", Label::Purple), (25.0, "Title", Label::Green)]
    {
        let id = MarkerId(p.new_id());
        let marker = Marker { id, t: s(t), dur: Time::ZERO, name: name.into(), note: String::new(), label };
        p.seq_mut().markers.push(marker);
    }
    p
}
