//! Size and frame rate of a project: the form for new ones, and the project settings. Also "Go to time".
use crate::App;
use crate::overlay::{Dialog, buttons};
use crate::settings::Memory;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Combo, NumberField, number};
use egui::{Align, Rect, Response, Sense, Stroke, StrokeKind, Ui, vec2};
use qedit_core::{Color, Fps, Meta, Project, Prop, SeqId, Time, Unit};
use std::borrow::Cow;

/// Shapes of the picture: name, ratio, what it is for.
const SHAPES: &[(&str, &str, f64, &str)] = &[
    ("Wide", "16:9", 16.0 / 9.0, "For YouTube, TV and computers."),
    ("Tall", "9:16", 9.0 / 16.0, "For TikTok, Reels and Shorts."),
    ("Square", "1:1", 1.0, "For posts in a feed."),
    ("Portrait", "4:5", 4.0 / 5.0, "The tallest that feeds show in full."),
    ("Cinema", "21:9", 64.0 / 27.0, "Very wide, like a film."),
];
/// Length of the shorter side.
const SIZES: &[(&str, f64)] = &[("720p", 720.0), ("1080p", 1080.0), ("1440p", 1440.0), ("4K", 2160.0)];

const SIDE: Meta = Meta { unit: Unit::None, step: 2.0, ..number(1080.0, 16.0, 16384.0) };

/// Controls for the size and frame rate of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameForm {
    w: f64,
    h: f64,
    /// None = as the first video.
    fps: Option<Fps>,
    /// "As the first video" is offered.
    open: bool,
}

fn even(v: f64) -> f64 {
    (v / 2.0).round() * 2.0
}

impl FrameForm {
    /// For a new project, as the last one was. `first_sets_fps`: the first video says how many frames it has.
    pub fn new(memory: &Memory, first_sets_fps: bool) -> FrameForm {
        let (w, h, fps) = memory.frame.unwrap_or((1920, 1080, Fps::default()));
        FrameForm { w: w as f64, h: h as f64, fps: (!first_sets_fps).then_some(fps), open: true }
    }
    pub fn frame(&self) -> (u32, u32, Fps) {
        (self.w as u32, self.h as u32, self.fps.unwrap_or_default())
    }
    /// An empty project of this size, with two video and two audio tracks.
    pub fn project(&self) -> Project {
        let (w, h, fps) = self.frame();
        let mut p = Project::new(w, h, fps, 2, 2);
        p.seq_mut().fps_open = self.fps.is_none();
        p
    }
    fn shape(&self) -> Option<usize> {
        let ratio = self.w / self.h;
        SHAPES.iter().position(|s| (s.2 / ratio - 1.0).abs() < 0.006)
    }
    fn set(&mut self, ratio: f64, short: f64) {
        (self.w, self.h) =
            if ratio >= 1.0 { (even(short * ratio), short) } else { (short, even(short / ratio)) };
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let short = self.w.min(self.h);
        ui.horizontal(|ui| {
            const GAP: f32 = 6.0;
            ui.spacing_mut().item_spacing.x = GAP;
            let width = (ui.available_width() - GAP * (SHAPES.len() - 1) as f32) / SHAPES.len() as f32;
            for (i, (name, ratio_text, ratio, what)) in SHAPES.iter().enumerate() {
                let r = shape_tile(ui, width, name, ratio_text, *ratio, self.shape() == Some(i));
                if w::tip(r, &format!("{name} {ratio_text}"), "", what).clicked() {
                    self.set(*ratio, SIZES.iter().find(|s| s.1 == short).map_or(1080.0, |s| s.1));
                }
            }
        });
        w::row(ui, "Size", |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            NumberField::new(&mut self.w, &SIDE).width(50.0).name("Width").show(ui);
            ui.label(egui::RichText::new("×").color(theme(ui).faint));
            NumberField::new(&mut self.h, &SIDE).width(50.0).name("Height").show(ui);
            let at = SIZES.iter().position(|s| s.1 == short);
            let name = at.map_or("Own", |i| SIZES[i].0);
            let room = ui.available_width();
            if let Some(i) =
                Combo::new(name).name("Size").width(room).show(ui, at, SIZES.len(), |i| SIZES[i].0.into())
            {
                self.set(self.w / self.h, SIZES[i].1);
            }
        });
        w::row(ui, "Frame rate", |ui| {
            let first = usize::from(self.open);
            let text =
                |f: Option<Fps>| f.map_or("As the first video".to_string(), |f| format!("{} fps", f.label()));
            let at = match self.fps {
                None => Some(0),
                Some(f) => Fps::COMMON.iter().position(|c| *c == f).map(|i| i + first),
            };
            let item = |i: usize| if i < first { text(None) } else { text(Some(Fps::COMMON[i - first])) };
            let room = ui.available_width();
            let current = text(self.fps);
            let combo = Combo::new(&current).name("Frame rate").width(room);
            if let Some(i) = combo.show(ui, at, Fps::COMMON.len() + first, item) {
                self.fps = (i >= first).then(|| Fps::COMMON[i - first]);
            }
        });
    }
}

fn shape_tile(ui: &mut Ui, width: f32, name: &str, ratio_text: &str, ratio: f64, on: bool) -> Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(width, 62.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
    let h = w::fade(ui, r.id.with("hover"), r.hovered());
    let p = ui.painter();
    let fill = if on { t.selected() } else { theme::mix(t.control, t.hover, h) };
    p.rect_filled(rect, theme::RADIUS, fill);
    if on {
        p.rect_stroke(rect, theme::RADIUS, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    }
    w::focus_ring(ui, &r, rect, theme::RADIUS);
    let (text, shape) = w::cut_bottom(rect.shrink2(vec2(0.0, 6.0)), 15.0);
    let (a, b) = if ratio >= 1.0 { (30.0, 30.0 / ratio as f32) } else { (28.0 * ratio as f32, 28.0) };
    let color = if on { t.text } else { theme::mix(t.dim, t.text, h) };
    let frame = Rect::from_center_size(shape.center(), vec2(a, b));
    p.rect_stroke(frame, 2.0, Stroke::new(1.5, color), StrokeKind::Inside);
    w::text_in(p, text, ratio_text, theme::small(), color, Align::Center);
    r
}

/// File > New project.
pub struct NewProject(FrameForm);

impl NewProject {
    pub fn new(memory: &Memory, first_sets_fps: bool) -> NewProject {
        NewProject(FrameForm::new(memory, first_sets_fps))
    }
}

impl Dialog for NewProject {
    fn title(&self) -> Cow<'static, str> {
        "New project".into()
    }
    fn width(&self) -> f32 {
        360.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        self.0.show(ui);
        match buttons(ui, "Create", true, &["Cancel"]) {
            Some(0) => {
                app.memory.frame = Some(self.0.frame());
                let p = self.0.project();
                app.leave(move |app| app.set_project(p, None));
                false
            }
            r => r.is_none(),
        }
    }
}

/// File > Project settings, for the sequence that is open.
pub struct ProjectSettings {
    seq: SeqId,
    form: FrameForm,
    background: Color,
}

impl ProjectSettings {
    pub fn new(p: &Project) -> ProjectSettings {
        let s = p.seq();
        let fps = if s.fps_open { None } else { Some(s.fps) };
        let form = FrameForm { w: s.width as f64, h: s.height as f64, fps, open: s.fps_open };
        ProjectSettings { seq: s.id, form, background: s.background }
    }
}

/// Another size for the open sequence: what was placed by hand stays at the same place in the picture.
fn resize(p: &mut Project, w: u32, h: u32) {
    let s = p.seq_mut();
    let (fx, fy) = (w as f64 / s.width as f64, h as f64 / s.height as f64);
    (s.width, s.height) = (w, h);
    if let Some(c) = &mut s.crop {
        (c.x, c.w, c.y, c.h) = (c.x * fx, c.w * fx, c.y * fy, c.h * fy);
    }
    for c in s.all_tracks_mut().flat_map(|(_, t)| &mut t.clips) {
        for (prop, by) in [(Prop::PosX, fx), (Prop::PosY, fy)] {
            if !c.props.is_default(prop) {
                let v = c.props.param_mut(prop);
                v.value *= by;
                v.keys.iter_mut().for_each(|k| k.v *= by);
            }
        }
    }
}

impl Dialog for ProjectSettings {
    fn title(&self) -> Cow<'static, str> {
        "Project settings".into()
    }
    fn width(&self) -> f32 {
        360.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        self.form.show(ui);
        w::row(ui, "Background", |ui| w::swatch(ui, &mut self.background, "Background", false));
        let there = app.ed.project().seq().id == self.seq;
        match buttons(ui, "Apply", there, &["Cancel"]) {
            Some(0) => {
                let ((w, h, fps), open, back) = (self.form.frame(), self.form.fps.is_none(), self.background);
                app.ed.edit("Change project settings", |p| {
                    resize(p, w, h);
                    let s = p.seq_mut();
                    (s.fps_open, s.background) = (open, back);
                    if !open {
                        s.fps = fps;
                    }
                });
                false
            }
            r => r.is_none(),
        }
    }
}

/// Playback > Go to time.
#[derive(Default)]
pub struct GoTo(String);

impl Dialog for GoTo {
    fn title(&self) -> Cow<'static, str> {
        "Go to time".into()
    }
    fn width(&self) -> f32 {
        300.0
    }
    fn at_top(&self) -> bool {
        true
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let r = w::text_field(ui, &mut self.0, "1:23.5, 00:01:23:12, 500 or +10");
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        w::note(ui, "A time, a frame number, or + and - for frames from here.");
        let t: Option<Time> = crate::panels::viewer::bar::position(&self.0, app.fps(), app.playhead);
        match buttons(ui, "Go", t.is_some(), &["Cancel"]) {
            Some(0) => {
                app.seek(t.unwrap_or(app.playhead));
                false
            }
            r => r.is_none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn shapes_and_sizes_go_together() {
        let mut f = FrameForm::new(&Memory::default(), true);
        assert_eq!((f.shape(), f.frame().0), (Some(0), 1920));
        for (i, s) in SHAPES.iter().enumerate() {
            for (_, short) in SIZES {
                f.set(s.2, *short);
                assert_eq!(f.shape(), Some(i), "{} {}x{}", s.0, f.w, f.h);
                assert!(f.w % 2.0 == 0.0 && f.h % 2.0 == 0.0 && f.w.min(f.h) == *short);
            }
        }
        f.set(9.0 / 16.0, 1080.0);
        assert_eq!((f.w, f.h), (1080.0, 1920.0));
        f.w = 1000.0;
        assert_eq!(f.shape(), None);
    }

    #[test]
    fn another_size_keeps_places() {
        let mut p = testing::sample();
        let id = p.seq().clips().next().unwrap().1.id;
        p.seq_mut().clip_mut(id).unwrap().props.param_mut(Prop::PosX).value = 100.0;
        resize(&mut p, 3840, 2160);
        assert_eq!(p.seq().clip(id).unwrap().get(Prop::PosX, Time::ZERO), 200.0);
        assert_eq!((p.seq().width, p.seq().height), (3840, 2160));
    }
}
