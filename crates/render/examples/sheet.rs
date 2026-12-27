//! All effects, transitions, colour settings and blend modes on one labelled picture, to look at:
//! `cargo run --release -p qedit-render --example sheet -- out.png first.mp4 second.mp4 [logo.png]`
//!
//! PART=effects, transitions, looks, colour or blend draws only these, ONLY=Glow,Hue only those whose label
//! begins like this. TALL=1 draws them upright, 9:16. SOFT=1 draws without the graphics card, TIME=1 also measures how
//! long each effect takes at 1920 x 1080.
use qedit_core::*;
use qedit_media::{Frame, Layout, tools};
use qedit_render::{Gpu, Need, Renderer, Scene, Scope, Scopes, read_rgba, scene, text_engine};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

const LABEL: usize = 26;
const GAP: usize = 6;

static TALL: LazyLock<bool> = LazyLock::new(|| std::env::var("TALL").is_ok());
static CELL: LazyLock<(usize, usize)> = LazyLock::new(|| if *TALL { (216, 384) } else { (384, 216) });
static COLUMNS: LazyLock<usize> = LazyLock::new(|| if *TALL { 7 } else { 4 });

struct Sheet {
    renderer: Renderer,
    scopes: Scopes,
    frames: HashMap<MediaId, Arc<Frame>>,
    media: Vec<Media>,
    cells: Vec<(String, Vec<u8>)>,
}

/// A still from a video (at 3 s) or a picture.
fn still(path: &str, alpha: bool) -> Frame {
    let t = tools::Tools::get().expect("FFmpeg");
    let mut c = tools::command(&t.ffmpeg, true);
    c.args(["-v", "error"]);
    if path.ends_with(".mp4") {
        c.args(["-ss", "3"]);
    }
    let filter = if alpha {
        "format=rgba"
    } else {
        "scale=1920:1080:force_original_aspect_ratio=increase:out_color_matrix=bt709:out_range=tv,crop=1920:1080,format=yuv420p"
    };
    c.args(["-i", path, "-frames:v", "1", "-vf", filter, "-c:v"]);
    let out =
        c.args(if alpha { ["png", "-f", "image2pipe", "-"] } else { ["rawvideo", "-f", "rawvideo", "-"] });
    let data = out.output().expect("FFmpeg").stdout;
    if alpha {
        let i = image::load_from_memory(&data).expect("a picture").to_rgba8();
        return Frame::new(i.width(), i.height(), Layout::Rgba, i.into_raw());
    }
    Frame::new(1920, 1080, Layout::Yuv420, data)
}

impl Sheet {
    fn media(&mut self, id: u64, frame: Frame, alpha: bool) {
        let info = MediaInfo { width: frame.width, height: frame.height, alpha, ..MediaInfo::default() };
        self.media.push(Media {
            id: MediaId(id),
            path: "x".into(),
            rel: None,
            name: "x".into(),
            kind: MediaKind::Image,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        });
        self.frames.insert(MediaId(id), Arc::new(frame));
    }
    /// A project with the first picture on V1 for 2 s and the second one after it.
    fn project(&self) -> (Project, ClipId, ClipId) {
        let mut p = {
            let (w, h) = if *TALL { (1080, 1920) } else { (1920, 1080) };
            Project::new(w, h, Fps::new(25, 1), 4, 0)
        };
        p.media = self.media.clone();
        p.last_id = 100;
        let two = Time::from_secs(2.0);
        let ids = [ClipId(11), ClipId(12)];
        for (i, id) in ids.into_iter().enumerate() {
            let source = Source::Media { id: MediaId(1 + i as u64), stream: 0 };
            let mut c = Clip::new(id, source, Time(two.0 * i as i64), two);
            if *TALL {
                c.props.set(Prop::Zoom, Time::ZERO, 316.05);
            }
            p.seq_mut().video[0].clips.push(c);
        }
        (p, ids[0], ids[1])
    }
    fn draw(&mut self, name: &str, s: &Scene) {
        let frames = |n: &Need| self.frames.get(&n.media).cloned();
        let t = self.renderer.render(s, &frames, CELL.0 as u32, CELL.1 as u32).clone();
        let data = read_rgba(self.renderer.gpu(), &t).unwrap();
        self.cells.push((name.into(), data));
    }
    fn at(&mut self, name: &str, p: &Project, t: f64) {
        self.draw(name, &scene(p, p.active, Time::from_secs(t)));
    }
    /// The middle of the picture, one pixel for one.
    fn close(&mut self, name: &str, p: &Project, t: f64) {
        let mut s = scene(p, p.active, Time::from_secs(t));
        let (w, h) = (CELL.0 as f64, CELL.1 as f64);
        let (x, y) = (s.width as f64 / 2.0, s.height as f64 * 0.574);
        s.view = Rect { x: x - w / 2.0, y: y - h / 2.0, w, h };
        self.draw(&format!("{name}, 1:1"), &s);
    }
    fn write(&mut self, path: &str) {
        if let Ok(only) = std::env::var("ONLY") {
            self.cells.retain(|(name, _)| only.split(',').any(|o| name.starts_with(o)));
        }
        let (w, h) = (CELL.0 + GAP, CELL.1 + LABEL + GAP);
        let (all_w, all_h) = (w * (*COLUMNS) + GAP, h * self.cells.len().div_ceil(*COLUMNS) + GAP);
        let mut all: Vec<u8> = [24, 25, 28, 255].repeat(all_w * all_h);
        for (i, (name, data)) in self.cells.iter().enumerate() {
            let (x, y) = (GAP + i % (*COLUMNS) * w, GAP + i / (*COLUMNS) * h);
            for (row, line) in data.chunks(CELL.0 * 4).enumerate() {
                let at = ((y + LABEL + row) * all_w + x) * 4;
                for (to, c) in all[at..at + line.len()].chunks_mut(4).zip(line.chunks(4)) {
                    (0..3).for_each(|k| to[k] = c[k] + (to[k] as u32 * (255 - c[3] as u32) / 255) as u8);
                }
            }
            let label = text_engine().sample("Montserrat SemiBold", name, 15.0);
            for (row, line) in label.rgba.chunks(label.width as usize * 4).enumerate().take(LABEL) {
                let at = ((y + row + 2) * all_w + x + 2) * 4;
                for (to, c) in all[at..].chunks_mut(4).zip(line.chunks(4)).take(CELL.0 - 4) {
                    (0..3).for_each(|k| to[k] = to[k].max((c[3] as u32 * 225 / 255) as u8));
                }
            }
        }
        image::save_buffer(path, &all, all_w as u32, all_h as u32, image::ColorType::Rgba8).unwrap();
        println!("{path}: {} pictures, {all_w} x {all_h}", self.cells.len());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, a, b, rest @ ..] = &args[..] else {
        eprintln!("sheet out.png first.mp4 second.mp4 [logo.png]");
        return;
    };
    let soft = std::env::var("SOFT").is_ok();
    if soft {
        // SAFETY: nothing else runs yet
        unsafe { std::env::set_var("QEDIT_SOFTWARE", "1") };
    }
    let gpu = Gpu::headless(None).unwrap();
    println!("{} ({})", gpu.name, gpu.backend);
    let (renderer, scopes) = (Renderer::new(&gpu), Scopes::new(&gpu));
    let mut s = Sheet { renderer, scopes, frames: HashMap::new(), media: vec![], cells: vec![] };
    s.media(1, still(a, false), false);
    s.media(2, still(b, false), false);
    if let Some(logo) = rest.first() {
        s.media(3, still(logo, true), true);
    }
    if std::env::var("TIME").is_ok() {
        measure(&mut s);
    }
    let want = |part: &str| std::env::var("PART").is_ok_and(|p| p == part) || std::env::var("PART").is_err();
    let (plain, first, second) = s.project();
    s.at("Original", &plain, 1.0);
    if want("effects") {
        effects(&mut s, &plain, first);
    }
    if want("transitions") {
        for (kind, _, name) in TransitionKind::ALL {
            for at in [0.3, 0.6] {
                let mut p = plain.clone();
                let dur = Time::from_secs(1.0);
                p.seq_mut().clip_mut(second).unwrap().trans_in =
                    Some(Transition { kind: *kind, dur, ease: Ease::Linear });
                s.at(&format!("{name}, {} %", at * 100.0), &p, 2.0 + at);
            }
        }
    }
    if want("looks") {
        for (look, _) in edit_looks() {
            let mut p = plain.clone();
            look.put(p.seq_mut().clip_mut(first).unwrap(), (1920, 1080));
            s.at(&look.name, &p, 1.0);
        }
    }
    if want("colour") {
        colour(&mut s, &plain, first);
    }
    if want("blend") {
        blend(&mut s, &plain, first, second);
    }
    s.write(out);
}

/// How long the graphics card needs for each effect and transition, beyond the picture itself.
fn measure(s: &mut Sheet) {
    let (plain, first, second) = s.project();
    let frames = s.frames.clone();
    let find = |n: &Need| frames.get(&n.media).cloned();
    let mut time = |p: &Project, at: f64| {
        let gpu = s.renderer.gpu().clone();
        let now = scene(p, p.active, Time::from_secs(at));
        let (w, h) = (now.width, now.height);
        let mut best = f64::MAX;
        for _ in 0..4 {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let start = std::time::Instant::now();
            for _ in 0..12 {
                s.renderer.render(&now, &find, w, h);
            }
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            best = best.min(start.elapsed().as_secs_f64() * 1000.0 / 12.0);
        }
        best
    };
    let none = time(&plain, 0.0);
    println!("{none:.2} ms without any");
    let mut all = vec![];
    for m in EFFECTS.iter().filter(|m| !m.file) {
        let mut p = plain.clone();
        p.seq_mut().clip_mut(first).unwrap().effects.push(Effect::new(m.kind));
        all.push((time(&p, 0.0) - none, m.name));
    }
    let mut p = plain.clone();
    for (kind, _, name) in TransitionKind::ALL {
        let t = Transition { kind: *kind, dur: Time::from_secs(1.0), ease: Ease::Linear };
        p.seq_mut().clip_mut(second).unwrap().trans_in = Some(t);
        all.push((time(&p, 2.44) - none, name));
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.iter().take(24).for_each(|(ms, name)| println!("{ms:6.2} ms {name}"));
}

fn effects(s: &mut Sheet, plain: &Project, first: ClipId) {
    for m in EFFECTS.iter().filter(|m| !m.file) {
        let mut p = plain.clone();
        let c = p.seq_mut().clip_mut(first).unwrap();
        c.effects.push(Effect::new(m.kind));
        if m.kind == EffectKind::ImpactFrame {
            c.effects[0].params[1].value = 0.0;
        }
        if m.kind == EffectKind::MotionTile {
            c.props.set(Prop::Zoom, Time::ZERO, 55.0);
            c.props.set(Prop::Rotation, Time::ZERO, 12.0);
        }
        if m.group == "Frame" {
            c.props.set(Prop::Zoom, Time::ZERO, 70.0);
            c.backdrop = Backdrop::Color(Color::rgb(236, 232, 224));
        }
        if m.kind == EffectKind::ChromaKey {
            // the sky as the colour to take out
            c.effects[0].color = Some(Color::rgb(120, 130, 160));
            c.backdrop = Backdrop::Color(Color::rgb(236, 90, 60));
        }
        s.at(m.name, &p, 1.0);
        if matches!(m.group, "Stylize" | "Light") || m.kind == EffectKind::Pixelate {
            s.close(m.name, &p, 1.0);
        }
    }
    if s.media.len() > 2 {
        for kind in [
            EffectKind::Glow,
            EffectKind::Border,
            EffectKind::DropShadow,
            EffectKind::LightLeak,
            EffectKind::StickerOutline,
            EffectKind::DeepGlow,
            EffectKind::Shake,
        ] {
            let mut p = plain.clone();
            let mut c = Clip::new(
                ClipId(20),
                Source::Media { id: MediaId(3), stream: 0 },
                Time::ZERO,
                Time::from_secs(2.0),
            );
            c.props.set(Prop::Zoom, Time::ZERO, 60.0);
            c.effects.push(Effect::new(kind));
            p.seq_mut().video[1].clips.push(c);
            s.at(&format!("{} on a logo", kind.meta().name), &p, 1.0);
        }
    }
    for (style, ellipse, name) in [
        (HideStyle::Blur, false, "Blur box"),
        (HideStyle::Pixels, true, "Pixel box, round"),
        (HideStyle::Solid, false, "Solid box"),
    ] {
        let mut p = plain.clone();
        let source = Source::Hide { style, ellipse, color: Color::BLACK };
        p.seq_mut().video[1].clips.push(Clip::new(ClipId(20), source, Time::ZERO, Time::from_secs(2.0)));
        s.at(name, &p, 1.0);
    }
    let mut p = plain.clone();
    let c = p.seq_mut().clip_mut(first).unwrap();
    for (k, v) in [(Prop::Zoom, 62.0), (Prop::Rotation, -4.0), (Prop::Round, 18.0)] {
        c.props.set(k, Time::ZERO, v);
    }
    c.backdrop = Backdrop::Blur;
    c.effects.push(Effect::new(EffectKind::DropShadow));
    s.at("Blurred backdrop, turned, round corners", &p, 1.0);
    let c = p.seq_mut().clip_mut(first).unwrap();
    (c.backdrop, c.effects) = (Backdrop::None, vec![]);
    [Prop::CropL, Prop::CropR, Prop::CropSoft].iter().for_each(|k| c.props.set(*k, Time::ZERO, 20.0));
    s.at("Cropped with soft sides", &p, 1.0);
    let mut p = plain.clone();
    let text = Text { text: "Above the clouds".into(), size: 14.0, ..Text::default() };
    let source = Source::Text(Box::new(text));
    p.seq_mut().video[1].clips.push(Clip::new(ClipId(20), source, Time::ZERO, Time::from_secs(2.0)));
    s.at("Text", &p, 1.0);
    p.seq_mut().clip_mut(ClipId(20)).unwrap().effects.push(Effect::new(EffectKind::Glow));
    s.at("Glow on a text", &p, 1.0);
}

fn colour(s: &mut Sheet, plain: &Project, first: ClipId) {
    use Prop::*;
    let one = |p: Prop, name: &'static str, v: f64| (format!("{name} {v:+}"), vec![(p, v)]);
    let mut looks = vec![];
    for (p, name) in [
        (Contrast, "Contrast"),
        (Highlights, "Highlights"),
        (Shadows, "Shadows"),
        (Whites, "Whites"),
        (Blacks, "Blacks"),
        (Brightness, "Brightness"),
        (Saturation, "Saturation"),
        (Vibrance, "Vibrance"),
        (Temperature, "Temperature"),
        (Tint, "Tint"),
        (Vignette, "Vignette"),
    ] {
        looks.extend([one(p, name, -60.0), one(p, name, 60.0)]);
    }
    looks.extend([
        one(Exposure, "Exposure", -1.0),
        one(Exposure, "Exposure", 1.0),
        one(Exposure, "Exposure", 2.0),
    ]);
    looks.extend([one(Hue, "Hue", 60.0), one(Hue, "Hue", 180.0)]);
    looks.push((
        "Teal shadows, warm lights".into(),
        vec![(LiftB, 0.12), (LiftR, -0.08), (GainR, 0.08), (GainB, -0.1)],
    ));
    for (name, v) in [
        ("Vivid", vec![(Contrast, 12.0), (Saturation, 30.0)]),
        ("Warm", vec![(Temperature, 35.0), (Saturation, 8.0)]),
        ("Cold", vec![(Temperature, -35.0)]),
        ("Black & white", vec![(Saturation, -100.0), (Contrast, 10.0)]),
        ("Faded", vec![(Contrast, -25.0), (Brightness, 8.0), (Saturation, -20.0)]),
        ("Night", vec![(Brightness, -20.0), (Contrast, 10.0), (Temperature, -30.0)]),
        ("Old film", vec![(Saturation, -65.0), (Temperature, 60.0), (Contrast, -8.0), (Grain, 40.0)]),
    ] {
        looks.push((format!("Filter: {name}"), v));
    }
    for (name, values) in looks {
        let mut p = plain.clone();
        let c = p.seq_mut().clip_mut(first).unwrap();
        values.iter().for_each(|(k, v)| c.props.set(*k, Time::ZERO, *v));
        s.at(&name, &p, 1.0);
    }
    for (p, name) in [(Sharpen, "Sharpen 60"), (Grain, "Grain 60")] {
        let mut q = plain.clone();
        q.seq_mut().clip_mut(first).unwrap().props.set(p, Time::ZERO, 60.0);
        s.close(name, &q, 1.0);
    }
    s.close("Original", plain, 1.0);
    let frames = s.frames.clone();
    let find = |n: &Need| frames.get(&n.media).cloned();
    let picture =
        s.renderer.render(&scene(plain, plain.active, Time::from_secs(1.0)), &find, 960, 540).clone();
    for (what, name) in Scope::ALL {
        let t = s.scopes.draw(&picture, what, CELL.0 as u32, CELL.1 as u32, 1.0).clone();
        let data = read_rgba(s.renderer.gpu(), &t).unwrap();
        s.cells.push((name.into(), data));
    }
}

fn blend(s: &mut Sheet, plain: &Project, first: ClipId, second: ClipId) {
    for (mode, name) in Blend::ALL {
        let mut p = plain.clone();
        let mut top = p.seq_mut().video[0].clips.pop().unwrap();
        assert_eq!(top.id, second);
        (top.start, top.blend) = (Time::ZERO, mode);
        top.props.set(Prop::Zoom, Time::ZERO, 80.0);
        p.seq_mut().video[1].clips.push(top);
        assert!(p.seq().clip(first).is_some());
        s.at(&format!("Blend: {name}"), &p, 1.0);
    }
}
