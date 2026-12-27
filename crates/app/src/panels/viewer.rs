//! Viewer: the picture at the playhead. Clips are selected, moved, grown, turned and cropped on it, and texts typed.
pub mod bar;
mod crop;
pub mod full;
pub mod guides;
mod handles;
pub mod masks;
mod typing;
pub mod view;

use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::Action;
use crate::panels::timeline::Tool;
use crate::settings::Quality;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn, MenuItem};
use egui::{Align, Color32, CursorIcon, EventFilter, Key, Modifiers, PointerButton, Rect, Response, Sense, Stroke, Ui};
use egui::{pos2, vec2};
use guides::{Cover, Guides};
use qedit_core::{Clip, ClipId, Color, Group, MediaId, Project, Prop, SeqId, Source, Time, Track, TrackRef};
use qedit_engine::Picture;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use view::{View, ZOOMS};

/// What the mouse does on the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// Selects, moves, grows and turns clips.
    #[default]
    Move,
    CropClip(ClipId),
    /// Crops the whole timeline's picture.
    CropFrame,
    /// Draws a mask on this clip.
    Pen(ClipId),
}

/// What the picture is made from: the project itself or a changed copy for a special view of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Real,
    /// Without the crop of the clip that is being cropped.
    Uncropped(ClipId),
    /// Without grades.
    Ungraded,
    /// Up to this part of the width without colours and effects, then with them.
    Split(f32),
}
/// A changed project, made once for every version of the real one.
type Variant = (Arc<Project>, Look, Arc<Project>);
/// A picture and its pixels, for the eyedropper; None = still being read.
type Pixels = (Picture, Option<Arc<Vec<u8>>>);

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub guides: Guides,
    /// Outlines and handles are shown on the picture.
    pub handles: bool,
    /// The screen for the second picture, counted from 0.
    pub screen: usize,
    /// Pixels of the screen per pixel of the frame; None = all of it.
    #[serde(skip)]
    zoom: Option<f64>,
    /// The point of the frame in the middle.
    #[serde(skip)]
    mid: (f64, f64),
    #[serde(skip)]
    pub mode: Mode,
    /// The anchor point can be moved.
    #[serde(skip)]
    anchor: bool,
    /// Left of the line the picture without colours and effects.
    #[serde(skip)]
    compare: bool,
    #[serde(skip)]
    split: Option<f32>,
    #[serde(skip)]
    over: Option<handles::Hit>,
    #[serde(skip)]
    pressed: Option<handles::Hit>,
    #[serde(skip)]
    grab: Option<handles::Grab>,
    #[serde(skip)]
    crop: Option<crop::Grab>,
    /// Width / height the crop box keeps.
    #[serde(skip)]
    shape: Option<f64>,
    #[serde(skip)]
    pub masks: crate::masks::State,
    #[serde(skip)]
    text: Option<typing::Typing>,
    /// When the arrow keys moved something.
    #[serde(skip)]
    nudged: Option<f64>,
    /// The picture gets the keyboard in the next frame.
    #[serde(skip)]
    take_keys: bool,
    #[serde(skip)]
    variant: Option<Variant>,
    /// Since when the exact picture is missing.
    #[serde(skip)]
    late: Option<f64>,
    /// The pass of egui in which the picture was drawn last, and its number.
    #[serde(skip)]
    drawn: (u64, u64),
    #[serde(skip)]
    pixels: Option<Pixels>,
    #[serde(skip)]
    pub cinema: full::Cinema,
    #[serde(skip)]
    pub second: full::Second,
    /// The project these pictures are of, by App::opened.
    #[serde(skip)]
    project: u64,
    /// Where the frame was drawn last.
    #[serde(skip)]
    view: Option<View>,
}

impl Default for State {
    fn default() -> State {
        State {
            guides: Guides::default(),
            handles: true,
            screen: 1,
            zoom: None,
            mid: (0.0, 0.0),
            mode: Mode::Move,
            anchor: false,
            compare: false,
            split: None,
            over: None,
            pressed: None,
            grab: None,
            crop: None,
            shape: None,
            masks: Default::default(),
            text: None,
            nudged: None,
            take_keys: false,
            variant: None,
            late: None,
            drawn: (0, 0),
            pixels: None,
            cinema: Default::default(),
            second: Default::default(),
            project: 0,
            view: None,
        }
    }
}

impl State {
    /// Where the frame is on the screen; None before it was drawn.
    pub fn view(&self) -> Option<View> {
        self.view
    }
    /// Pictures are still being made.
    pub fn busy(&self) -> bool {
        self.late.is_some()
    }
    fn start(&mut self, m: Mode) {
        (self.mode, self.shape, self.crop, self.take_keys) = (m, None, None, true);
    }
}

// ---------------------------------------------------------------- the picture

/// The project as the engine shows it: usually the one that is edited.
pub(crate) fn shown(app: &mut App) -> Arc<Project> {
    let p = app.ed.project().clone();
    let before = app.gpu.is_some() && super::color::showing_before(app);
    let st = &mut app.ui.viewer;
    let look = match st.mode {
        _ if app.gpu.is_none() => Look::Real,
        Mode::CropClip(id) => Look::Uncropped(id),
        _ if before => Look::Ungraded,
        _ if st.compare => Look::Split(st.split.unwrap_or(0.5)),
        _ => Look::Real,
    };
    if look == Look::Real {
        st.variant = None;
        return p;
    }
    if let Some(v) = st.variant.as_ref().filter(|v| Arc::ptr_eq(&v.0, &p) && v.1 == look) {
        return v.2.clone();
    }
    let made = Arc::new(match look {
        Look::Real => (*p).clone(),
        Look::Uncropped(id) => crop::uncropped(&p, id),
        Look::Ungraded => super::color::ungraded(&p),
        Look::Split(x) => side_by_side(&p, x),
    });
    st.variant = Some((p, look, made.clone()));
    made
}

/// The picture for the scopes: what the viewer shows, if that is the whole frame and nothing but the project. With a number
/// that changes with it.
pub(crate) fn measured(app: &App) -> Option<(eframe::wgpu::Texture, u64)> {
    let st = &app.ui.viewer;
    let plain = st.variant.as_ref().is_none_or(|v| v.1 == Look::Ungraded);
    let recent = st.drawn.0 + 2 >= app.ctx.cumulative_pass_nr() && !app.ctx.will_discard();
    let (_, p) = app.shown_picture().filter(|_| plain && recent)?;
    let s = app.ed.project().seq();
    let whole = p.part.w >= s.width as f64 && p.part.h >= s.height as f64;
    whole.then(|| (p.surface.texture.clone(), p.number))
}

/// The picture of the timeline at the playhead, nothing else.
fn picture(app: &mut App, ui: &Ui, view: &View) {
    let (part, size) = view.wanted();
    // another screen shows the same picture and needs all of it
    let (part, size) = match app.ui.viewer.second.size() {
        Some(other) => {
            let k = view.zoom().min(1.0);
            let all = |v: f64| (v * k).round().max(1.0) as u32;
            (None, (all(view.frame.0).max(other.0), all(view.frame.1).max(other.1)))
        }
        None => (Some(part).filter(|p| p.w < view.frame.0 || p.h < view.frame.1), size),
    };
    let (now, pass) = (ui.input(|i| i.time), ui.ctx().cumulative_pass_nr());
    let Some((id, p)) = app.picture(size, part, view.zoom() >= 2.0) else {
        if app.engine().is_some() {
            app.ui.viewer.late.get_or_insert(now); // the engine wakes the interface when it has one
        }
        return;
    };
    draw_picture(ui.painter(), id, &p, view);
    let playing = app.transport.playing();
    let st = &mut app.ui.viewer;
    if st.drawn.1 != p.number {
        // whoever was drawn before this panel and measures the picture sees it in the next frame
        ui.ctx().request_repaint();
    }
    st.drawn = (pass, p.number);
    if p.exact || playing {
        st.late = None;
        return;
    }
    let since = now - *st.late.get_or_insert(now);
    if since > 0.4 {
        let r = Rect::from_min_size(view.area.right_top() + vec2(-28.0, 10.0), vec2(16.0, 16.0));
        ui.painter().circle_filled(r.center(), 13.0, Color32::from_black_alpha(140));
        w::spinner_at(ui, r, Color32::from_gray(220));
    } else {
        ui.ctx().request_repaint_after_secs(0.42 - since as f32);
    }
}

/// Draws a picture of an engine where it belongs.
pub(crate) fn draw_picture(p: &egui::Painter, id: egui::TextureId, picture: &Picture, view: &View) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let at = view.part_on_screen(picture.part);
    p.with_clip_rect(p.clip_rect().intersect(view.area)).image(id, at, uv, Color32::WHITE);
}

/// The open sequence twice, one above the other: on top without colours and effects, up to `x` of the width.
fn side_by_side(p: &Project, x: f32) -> Project {
    let mut out = p.clone();
    let mut nested = |mut s: qedit_core::Sequence| {
        s.id = SeqId(out.new_id());
        s.audio.clear();
        s.crop = None;
        let source = Source::Sequence { id: s.id };
        let mut c = Clip::new(ClipId(out.new_id()), source, Time::ZERO, s.end().max(s.fps.time(1)));
        c.link = None;
        out.sequences.push(s);
        c
    };
    let after = nested(p.seq().clone());
    let mut before = nested(untouched(p).seq().clone());
    before.props.set(Prop::CropR, Time::ZERO, (1.0 - x as f64) * 100.0);
    let track = |id, c| Track { id: qedit_core::TrackId(id), clips: vec![c], ..Track::default() };
    let ids = (out.new_id(), out.new_id());
    out.seq_mut().video = vec![track(ids.0, after), track(ids.1, before)];
    out
}

/// The project without what colours, details and effects do.
fn untouched(p: &Project) -> Project {
    let mut p = p.clone();
    for c in p.sequences.iter_mut().flat_map(|s| s.video.iter_mut()).flat_map(|t| t.clips.iter_mut()) {
        c.effects.clear();
        c.props.0.retain(|x, _| !matches!(x.group(), Group::Color | Group::Wheels | Group::Detail));
        c.on &= c.source != Source::Adjustment;
    }
    p
}

/// Where the line between before and after is on the screen.
fn line_at(app: &App, view: &View) -> f32 {
    view.rect().left() + view.rect().width() * app.ui.viewer.split.unwrap_or(0.5)
}

/// The picture with what belongs on it for everybody who only looks: comparison, the crop of the frame, missing files.
fn program(app: &mut App, ui: &Ui, view: &View) {
    let p = ui.painter().with_clip_rect(view.area);
    p.rect_filled(view.rect(), 0.0, Color32::BLACK);
    picture(app, ui, view);
    let t = theme(ui);
    if matches!(app.ui.viewer.variant, Some((_, Look::Split(_), _))) {
        let shown = view.rect().intersect(view.area);
        let x = line_at(app, view);
        p.vline(x, shown.y_range(), Stroke::new(3.0, Color32::from_black_alpha(110)));
        p.vline(x, shown.y_range(), Stroke::new(1.5, Color32::WHITE));
        p.circle(pos2(x, shown.center().y), 6.0, Color32::WHITE, Stroke::new(1.5, Color32::from_gray(60)));
        if shown.width() > 200.0 {
            guides::tag(&p, shown.min + vec2(8.0, 8.0), "Before", &t);
            guides::tag(&p, pos2(shown.right() - 46.0, shown.top() + 8.0), "After", &t);
        }
    }
    let s = app.ed.project().seq();
    if let Some(c) = s.crop.filter(|_| app.ui.viewer.mode != Mode::CropFrame) {
        let hide = Color32::from_rgba_unmultiplied(theme::VIEWER.r(), theme::VIEWER.g(), theme::VIEWER.b(), 215);
        for r in guides::around(view.rect(), view.part_on_screen(c)) {
            p.rect_filled(r, 0.0, hide);
        }
    }
}

/// The topmost clip at the playhead whose file is missing.
fn missing(app: &App) -> Option<(MediaId, String)> {
    let p = app.ed.project();
    let s = p.seq();
    (0..s.video.len()).rev().filter(|i| s.audible(TrackRef::video(*i))).find_map(|i| {
        let m = p.media_of(s.video[i].at(app.playhead).filter(|c| c.on)?)?;
        m.offline.then(|| (m.id, m.name.clone()))
    })
}

/// Says that a file is missing and offers to find it. `room` is the picture on the screen.
pub(crate) fn offline(app: &mut App, ui: &mut Ui, room: Rect, name: &str) {
    let t = theme(ui);
    let size = vec2(300.0, 104.0);
    if room.width() < size.x || room.height() < size.y {
        return;
    }
    let rect = Rect::from_center_size(room.center(), size);
    ui.painter().rect_filled(rect, theme::RADIUS_BIG, t.popup);
    let icon = Rect::from_center_size(pos2(rect.center().x, rect.top() + 20.0), vec2(20.0, 20.0));
    w::icon_at(ui.painter(), Icon::Offline, icon, t.error);
    let line = |y: f32| Rect::from_min_size(rect.min + vec2(12.0, y), vec2(size.x - 24.0, 18.0));
    let title = format!("{name} is missing");
    w::text_in(ui.painter(), line(34.0), title, theme::body(), t.text, Align::Center);
    let button = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 24.0), vec2(120.0, t.row));
    w::at(ui, button, |ui| {
        if Btn::new("Find the file…").icon(Icon::Search).width(120.0).show(ui).clicked() {
            app.run("find-missing");
        }
    });
}

/// Esc leaves full screen, the eyedropper and cropping; to be asked before the commands, where it means "select nothing".
pub(crate) fn keys(app: &mut App, ctx: &egui::Context) {
    let picking = w::eyedropper(ctx);
    // while something is dragged, Esc calls that off
    let cropping = app.ui.viewer.mode != Mode::Move && !app.ed.editing();
    let masking = masks::selected(app).is_some() && !app.ed.editing();
    if !(picking || app.ui.viewer.cinema.on || cropping || masking) || egui::Popup::is_any_open(ctx) || app.has_dialog() {
        return;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if picking {
            app.ui.viewer.pixels = None;
            w::pick_color(ctx, None);
        } else if app.ui.viewer.cinema.on {
            full::toggle(app);
        } else if cropping {
            app.ui.viewer.start(Mode::Move);
        } else {
            (app.ui.viewer.masks.sel, app.ui.viewer.masks.points) = (None, vec![]);
        }
    }
}

/// The eyedropper: a cross, the colour under it, and a click that takes it.
fn eyedropper(app: &mut App, ui: &Ui, r: &Response, view: &View) {
    let ctx = ui.ctx().clone();
    let (Some((_, shot)), Some(e)) = (app.shown_picture().cloned(), app.engine()) else { return };
    if app.ui.viewer.pixels.as_ref().is_none_or(|p| p.0.number != shot.number) {
        let (card, s) = (e.gpu().clone(), shot.clone());
        app.ui.viewer.pixels = Some((shot.clone(), None));
        app.jobs.quietly(
            move |_| qedit_render::read_rgba(&card, &s.surface.texture),
            move |app, data| {
                if let (Some(p), Ok(data)) = (&mut app.ui.viewer.pixels, data)
                    && p.0.number == shot.number
                {
                    p.1 = Some(Arc::new(data));
                }
            },
        );
        return;
    }
    let Some((shot, Some(data))) = &app.ui.viewer.pixels else { return };
    let Some(mouse) = r.hover_pos() else { return };
    ctx.set_cursor_icon(CursorIcon::Crosshair);
    let at = view.to_frame(mouse);
    let size = (shot.surface.texture.width(), shot.surface.texture.height());
    let px = |v: f64, from: f64, len: f64, n: u32| {
        let i = ((v - from) / len * n as f64).floor();
        (0.0..n as f64).contains(&i).then_some(i as usize)
    };
    let (x, y) = (px(at.0, shot.part.x, shot.part.w, size.0), px(at.1, shot.part.y, shot.part.h, size.1));
    let (Some(x), Some(y)) = (x, y) else { return };
    let i = (y * size.0 as usize + x) * 4;
    let c = Color::rgb(data[i], data[i + 1], data[i + 2]);
    let (p, t) = (ui.painter(), theme(ui));
    let chip = Rect::from_min_size(mouse + vec2(16.0, 16.0), vec2(92.0, 28.0));
    p.rect(chip, theme::RADIUS, t.popup, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
    let (dot, text) = w::cut_left(chip.shrink(5.0), 18.0);
    p.rect_filled(dot, 3.0, theme::color(c));
    let name = String::from(c).to_uppercase();
    w::text_in(p, text.with_min_x(text.left() + 6.0), name, theme::small(), t.text, Align::Min);
    if r.clicked() {
        app.ui.viewer.pixels = None;
        w::pick_color(&ctx, Some(c));
    }
}

/// Zooming with Ctrl and the wheel, moving the view with the wheel, the middle button or the hand tool.
fn look_around(app: &mut App, ui: &Ui, r: &Response, view: &View) {
    let hand = app.ui.timeline.tool == Tool::Hand && app.ui.viewer.mode == Mode::Move;
    let mut by = vec2(0.0, 0.0);
    if r.dragged_by(PointerButton::Middle) || hand && r.dragged_by(PointerButton::Primary) {
        by = r.drag_delta();
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if hand && r.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if r.contains_pointer() {
        let (zoom, wheel, mouse) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.pointer.latest_pos()));
        if let Some(mouse) = mouse.filter(|_| zoom != 1.0) {
            let (z, mid) = view.zoomed(view.zoom() * zoom as f64, mouse);
            (app.ui.viewer.zoom, app.ui.viewer.mid) = (Some(z), mid);
            return;
        }
        if app.ui.viewer.zoom.is_some() {
            by += wheel;
        }
    }
    if by != vec2(0.0, 0.0) {
        let m = view.mid();
        let st = &mut app.ui.viewer;
        st.mid = view.kept((m.0 - by.x as f64 / view.k, m.1 - by.y as f64 / view.k));
        // from then on it is a view of somebody's own
        st.zoom = Some(st.zoom.unwrap_or(view.zoom()));
    }
}

/// The lines of the menu for a click with the right button on a clip.
const CLIP_MENU: &[&str] = &[
    "cut",
    "copy",
    "paste",
    "duplicate",
    "-",
    "crop",
    "anchor-move",
    "picture-reset",
    ">Clip/Masks",
    "-",
    "copy-attributes",
    "paste-attributes",
    "-",
    "clip-on",
    "delete",
    "-",
    ">View/Guides",
    ">View/Zoom picture",
    "frame-save",
    "frame-copy",
];

/// The picture with everything one can do on it.
fn stage(app: &mut App, ui: &mut Ui, area: Rect) {
    let t = theme(ui);
    ui.painter().rect_filled(area, 0.0, theme::VIEWER);
    if area.width() < 40.0 || area.height() < 30.0 {
        return;
    }
    if app.ui.viewer.project != app.opened {
        let st = &mut app.ui.viewer;
        (st.pixels, st.project, st.grab, st.text) = (None, app.opened, None, None);
    }
    crop::check(app);
    masks::check(app);
    let frame = {
        let s = app.ed.project().seq();
        (s.width as f64, s.height as f64)
    };
    let ppp = ui.ctx().pixels_per_point();
    let view = View::new(area, frame, ppp, app.ui.viewer.zoom, app.ui.viewer.mid);
    app.ui.viewer.view = Some(view);
    let r = ui.interact(area, bar::id("picture"), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Picture"));
    let pressed = ui.input(|i| i.pointer.any_pressed()) && r.contains_pointer();
    if app.ui.viewer.text.is_none() && (std::mem::take(&mut app.ui.viewer.take_keys) || pressed) {
        ui.memory_mut(|m| m.request_focus(r.id));
    }
    look_around(app, ui, &r, &view);
    if r.has_focus() {
        let filter = EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, filter));
        commands::pass_keys(ui.ctx(), r.id);
        if masks::drawing(app) {
            // its keys are read where it is drawn
        } else if app.ui.viewer.mode != Mode::Move {
            let done = |i: &mut egui::InputState| {
                i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Escape)
            };
            if ui.input_mut(done) {
                app.ui.viewer.mode = Mode::Move;
            }
        } else if masks::selected(app).is_some() || !handles::pictured(app).is_empty() {
            masks::keys(app, ui);
            handles::nudge(app, ui);
        }
    }
    let picking = w::eyedropper(ui.ctx());
    let hand = app.ui.timeline.tool == Tool::Hand;
    if picking || hand && app.ui.viewer.mode == Mode::Move {
        app.ui.viewer.over = None;
    } else if masks::drawing(app) {
        masks::draw_line(app, ui, &r, &view);
    } else if app.ui.viewer.mode != Mode::Move {
        crop::interact(app, ui, &r, &view);
    } else if app.ui.viewer.text.is_some() {
        typing::interact(app, ui, &r, &view);
    } else if !masks::interact(app, ui, &r, &view) {
        handles::interact(app, ui, &r, &view);
        if r.double_clicked() && app.ui.viewer.pressed.is_none() {
            app.ui.viewer.zoom = None;
        }
    }
    let menu = if masks::selected(app).is_some() { crate::masks::MENU } else { CLIP_MENU };
    commands::context(&r, app, menu);

    program(app, ui, &view);
    if app.ui.viewer.compare {
        let shown = view.rect().intersect(area);
        let x = line_at(app, &view).clamp(shown.left(), shown.right());
        let line = Rect::from_x_y_ranges(x - 6.0..=x + 6.0, shown.y_range());
        let d = ui.interact(line, r.id.with("split"), Sense::drag());
        d.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Before and after"));
        if d.hovered() || d.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if let Some(m) = d.interact_pointer_pos().filter(|_| d.dragged()) {
            app.ui.viewer.split = Some(((m.x - view.rect().left()) / view.rect().width().max(1.0)).clamp(0.02, 0.98));
        }
    }
    let p = ui.painter().with_clip_rect(area);
    guides::draw(&p, &view, &app.ui.viewer.guides, &t);
    if picking {
        eyedropper(app, ui, &r, &view);
    } else if masks::drawing(app) {
        masks::draw_pen(app, &p, &view, &t);
    } else if app.ui.viewer.mode != Mode::Move {
        crop::draw(app, &p, &view, &t);
    } else {
        handles::draw(app, &p, &view, &t);
        masks::draw(app, &p, &view, &t);
        typing::draw(app, ui, &view);
    }
    if let Some((_, name)) = missing(app).filter(|_| !app.transport.playing()) {
        offline(app, ui, view.rect().intersect(area), &name);
    }
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let all = ui.max_rect();
    if app.ed.project().seq().clips().next().is_none() {
        let text = "The picture at the playhead appears here.";
        commands::empty(ui, app, Icon::Monitor, "Nothing to show", text, "");
        return;
    }
    let t = theme(ui);
    let (foot, rest) = w::cut_bottom(all, t.toolbar);
    let (scrub, rest) = w::cut_bottom(rest, bar::SCRUB);
    let area = if app.ui.viewer.mode == Mode::Move {
        rest
    } else {
        let (strip, rest) = w::cut_bottom(rest, t.toolbar);
        ui.painter().rect_filled(strip, 0.0, t.header);
        w::at(ui, strip.shrink2(vec2(8.0, 0.0)), |ui| ui.horizontal_centered(|ui| match app.ui.viewer.mode {
                Mode::Pen(_) => masks::bar(app, ui),
                _ => crop::bar(app, ui),
            }));
        rest
    };
    w::at(ui, area, |ui| stage(app, ui, area));
    bar::show(app, ui, scrub, foot);
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    let name = |z: Option<f64>| z.map_or("Fit".to_owned(), |z| format!("{:.0} %", z * 100.0));
    let zoom = Btn::new(&name(app.ui.viewer.zoom)).small().quiet().arrow().help("The size of the picture.").show(ui);
    w::menu_below(&zoom, |ui| {
        for z in [None].into_iter().chain(ZOOMS.map(Some)) {
            let keys = match z {
                None => app.keys.label("picture-fit"),
                Some(1.0) => app.keys.label("picture-actual"),
                _ => "",
            };
            if MenuItem::new(&name(z)).keys(keys).checked(app.ui.viewer.zoom == z).show(ui).clicked() {
                set_zoom(app, z);
            }
        }
    });
    let now = Quality::ALL.iter().find(|q| q.0 == app.settings.playback.quality).map_or("", |q| q.1);
    let help = "How sharp the preview is. Less is quicker; the export doesn't care.";
    let q = Btn::new(now).small().quiet().arrow().help(help).show(ui);
    w::menu_below(&q, |ui| {
        for (q, text) in Quality::ALL {
            if MenuItem::new(text).checked(app.settings.playback.quality == *q).show(ui).clicked() {
                app.settings.playback.quality = *q;
            }
        }
        w::menu_line(ui);
        commands::menu(ui, app, &["use-proxies"]);
    });
    let g = &app.ui.viewer.guides;
    let b = IconBtn::new(Icon::Guides, "Guides").small().on(g.on && g.any()).show(ui);
    w::menu_below(&b, |ui| commands::menu_of(ui, app, "View/Guides"));
}

fn set_zoom(app: &mut App, z: Option<f64>) {
    let s = app.ed.project().seq();
    let half = (s.width as f64 / 2.0, s.height as f64 / 2.0);
    let st = &mut app.ui.viewer;
    if st.zoom.is_none() {
        st.mid = half;
    }
    st.zoom = z;
}

fn zoom_step(app: &mut App, closer: bool) {
    let now = app.ui.viewer.zoom.unwrap_or(0.4);
    let next = if closer {
        ZOOMS.into_iter().find(|z| *z > now * 1.01)
    } else {
        ZOOMS.into_iter().rev().find(|z| *z < now * 0.99)
    };
    if let Some(z) = next {
        set_zoom(app, Some(z));
    }
}

// ---------------------------------------------------------------- commands

fn seen(app: &App) -> bool {
    app.start.is_none() && app.ed.project().seq().clips().next().is_some()
}

/// The open sequence's picture as it is exported: cropped and in its size.
fn full_frame(gpu: &qedit_render::Gpu, p: &Project, t: Time) -> anyhow::Result<image::RgbaImage> {
    let s = p.seq();
    let mut made = qedit_engine::snapshot(gpu, p, s.id, t, s.width, s.height)?;
    if let Some(c) = s.crop {
        let px = |v: f64| v.round().max(0.0) as u32;
        made = image::imageops::crop_imm(&made, px(c.x), px(c.y), px(c.w).max(1), px(c.h).max(1)).to_image();
    }
    if let Some((w, h)) = s.out_size.filter(|o| *o != made.dimensions()) {
        made = image::imageops::resize(&made, w.max(1), h.max(1), image::imageops::FilterType::CatmullRom);
    }
    Ok(made)
}

/// Makes the frame at the playhead in full quality in the background.
fn frame(app: &mut App, name: &str, then: impl FnOnce(&mut App, image::RgbaImage) + Send + 'static) {
    let Some(card) = app.engine().map(|e| e.gpu().clone()) else {
        return app.toasts.error("There is no graphics card to make the picture with.");
    };
    let (project, t) = (app.ed.project().clone(), app.playhead);
    app.jobs.start(
        name,
        move |_| full_frame(&card, &project, t),
        |app, made| match made {
            Ok(picture) => then(app, picture),
            Err(e) => {
                log::error!("frame: {e:#}");
                app.toasts.error("The picture could not be made. The log has details.");
            }
        },
    );
}

fn save_frame(app: &mut App) {
    let time = qedit_core::clock(app.playhead).replace(':', ".");
    let name = format!("{} {time}.png", app.name());
    let kinds: &[(&str, &[&str])] = &[("PNG picture", &["png"]), ("JPEG picture", &["jpg", "jpeg"])];
    app.ask_save("frame", "Save the picture", kinds, &name, |app, path| {
        frame(app, "Saving the picture", move |app, picture| {
            let jpeg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
            let done = if jpeg {
                image::DynamicImage::ImageRgba8(picture).to_rgb8().save(&path)
            } else {
                picture.save(&path)
            };
            match done {
                Ok(()) => app.toasts.with(crate::Tone::Good, "The picture is saved", "Show", move |_| {
                    crate::window::show_in_folder(&path)
                }),
                Err(e) => {
                    log::error!("{}: {e}", path.display());
                    app.toasts.error("The picture could not be saved there. Try another folder.");
                }
            }
        });
    });
}

/// The clip that cropping is about: the selected one, else the topmost with a picture at the playhead.
fn to_crop(app: &App) -> Option<ClipId> {
    let p = app.ed.project();
    handles::pictured(app).last().copied().or_else(|| {
        let s = p.seq();
        (0..s.video.len()).rev().find_map(|i| {
            s.video[i].at(app.playhead).filter(|c| matches!(c.source, Source::Media { .. })).map(|c| c.id)
        })
    })
}

const fn cmd(id: &'static str, name: &'static str, menu: &'static str, at: u16, help: &'static str) -> Cmd {
    Cmd { id, name, menu, at, help, on: seen, ..Cmd::NEW }
}

macro_rules! guide {
    ($id:literal, $name:literal, $at:literal, $field:ident, $help:literal) => {
        Cmd {
            checked: Some(|app| app.ui.viewer.guides.$field),
            run: |app| {
                let g = &mut app.ui.viewer.guides;
                (g.$field, g.on) = (!g.$field, true);
            },
            ..cmd($id, $name, "View/Guides", $at, $help)
        }
    };
}

macro_rules! cover {
    ($id:literal, $name:literal, $at:literal, $what:ident) => {
        Cmd {
            checked: Some(|app| app.ui.viewer.guides.cover == Cover::$what),
            run: |app| {
                let g = &mut app.ui.viewer.guides;
                let on = g.cover != Cover::$what;
                (g.cover, g.on) = (if on { Cover::$what } else { Cover::None }, true);
            },
            ..cmd($id, $name, "View/Guides", $at, "Shows about what the app covers with its buttons and texts.")
        }
    };
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        icon: Some(Icon::Fullscreen),
        keys: &["F11"],
        checked: Some(|app| app.ui.viewer.cinema.on),
        run: full::toggle,
        ..cmd("full-screen", "Full screen", "View", 400, "Shows only the picture. Esc goes back.")
    },
    Cmd {
        icon: Some(Icon::Monitor),
        keys: &["Shift+F11"],
        on: |app| seen(app) && full::screens() > 1,
        checked: Some(|app| app.ui.viewer.second.on),
        run: |app| app.ui.viewer.second.on ^= true,
        ..cmd("second-screen", "Picture on the second screen", "View", 401, "Shows the picture there while you go on here.")
    },
    Cmd {
        on: |app| seen(app) && full::screens() > 1,
        run: |app| {
            let st = &mut app.ui.viewer;
            // a window can't be sent to another screen, so it is opened anew
            st.screen = (st.screen + 1) % full::screens().max(1) as usize;
            st.second = full::Second::default();
        },
        ..cmd("other-screen", "Use another screen for it", "View", 402, "The next screen shows the picture from then on.")
    },
    Cmd {
        icon: Some(Icon::Contrast),
        keys: &["Ctrl+Shift+D"],
        checked: Some(|app| app.ui.viewer.compare),
        run: |app| app.ui.viewer.compare ^= true,
        ..cmd("compare", "Compare before and after", "View", 410, "Left of the line without colours and effects.")
    },
    Cmd {
        icon: Some(Icon::Select),
        checked: Some(|app| app.ui.viewer.handles),
        run: |app| app.ui.viewer.handles ^= true,
        ..cmd("handles", "Handles on the picture", "View", 411, "Outlines and handles of the selected clips.")
    },
    Cmd {
        icon: Some(Icon::ZoomFit),
        keys: &["Ctrl+0"],
        run: |app| set_zoom(app, None),
        ..cmd("picture-fit", "Fit", "View/Zoom picture", 420, "Shows the whole picture.")
    },
    Cmd {
        keys: &["Ctrl+1"],
        run: |app| set_zoom(app, Some(1.0)),
        ..cmd("picture-actual", "100 %", "View/Zoom picture", 421, "One pixel of the video on one of the screen.")
    },
    Cmd {
        icon: Some(Icon::ZoomIn),
        keys: &["Ctrl+Alt+Plus"],
        repeat: true,
        run: |app| zoom_step(app, true),
        ..cmd("picture-closer", "Closer", "View/Zoom picture", 422, "")
    },
    Cmd {
        icon: Some(Icon::ZoomOut),
        keys: &["Ctrl+Alt+Minus"],
        repeat: true,
        run: |app| zoom_step(app, false),
        ..cmd("picture-farther", "Farther away", "View/Zoom picture", 423, "")
    },
    Cmd {
        icon: Some(Icon::Guides),
        keys: &["Ctrl+Quote"],
        checked: Some(|app| app.ui.viewer.guides.on && app.ui.viewer.guides.any()),
        run: |app| {
            let g = &mut app.ui.viewer.guides;
            g.on = !(g.on && g.any());
            g.thirds |= !g.any();
        },
        ..cmd("guides", "Show guides", "View/Guides", 430, "Lines over the picture; they are never exported.")
    },
    guide!("guide-thirds", "Thirds", 500, thirds, "Things look best on these lines and where they cross."),
    guide!("guide-centre", "Centre cross", 501, centre, "The middle of the picture."),
    guide!("guide-grid", "Grid", 502, grid, "Squares, counted from the middle."),
    guide!("guide-safe", "Safe areas for television", 503, safe, "Every television shows what is within them."),
    cover!("guide-tiktok", "TikTok", 600, TikTok),
    cover!("guide-reels", "Instagram Reels", 601, Reels),
    cover!("guide-shorts", "YouTube Shorts", 602, Shorts),
    Cmd {
        icon: Some(Icon::Crop),
        keys: &["C"],
        on: |app| seen(app) && to_crop(app).is_some(),
        checked: Some(|app| matches!(app.ui.viewer.mode, Mode::CropClip(_))),
        run: |app| {
            if app.ui.viewer.mode != Mode::Move {
                app.ui.viewer.mode = Mode::Move;
            } else if let Some(id) = to_crop(app) {
                app.dock.show_panel(crate::Panel::Viewer);
                crop::begin(app, id);
            }
        },
        ..cmd("crop", "Crop", "Clip", 310, "Cuts away the sides of the selected clip, on the picture.")
    },
    Cmd {
        icon: Some(Icon::Crop),
        keys: &["Shift+C"],
        checked: Some(|app| app.ui.viewer.mode == Mode::CropFrame),
        run: |app| {
            let on = app.ui.viewer.mode != Mode::CropFrame;
            app.pause();
            app.dock.show_panel(crate::Panel::Viewer);
            app.ui.viewer.start(if on { Mode::CropFrame } else { Mode::Move });
        },
        ..cmd("crop-frame", "Crop the frame", "Timeline", 410, "Only a part of the whole picture is exported.")
    },
    Cmd {
        icon: Some(Icon::Reset),
        on: |app| !handles::pictured(app).is_empty(),
        run: |app| {
            let ids = handles::pictured(app);
            app.ed.edit("Reset place and size", |p| {
                for id in ids {
                    if let Some(c) = p.seq_mut().clip_mut(id) {
                        c.props.0.retain(|x, _| x.group() != Group::Transform);
                    }
                }
            });
        },
        ..cmd("picture-reset", "Reset place and size", "Clip", 311, "Back to the middle, fitted into the frame.")
    },
    Cmd {
        checked: Some(|app| app.ui.viewer.anchor),
        run: |app| app.ui.viewer.anchor ^= true,
        ..cmd("anchor-move", "Move the anchor point", "Clip", 312, "Shows the point a clip turns and grows around, to drag it.")
    },
    Cmd {
        icon: Some(Icon::Camera),
        keys: &["Ctrl+Shift+E"],
        run: save_frame,
        ..cmd("frame-save", "Save the picture…", "File/Other exports", 324, "Saves the frame at the playhead as a PNG or JPEG.")
    },
    Cmd {
        run: |app| {
            frame(app, "Copying the picture", |app, i| {
                let size = [i.width() as usize, i.height() as usize];
                app.ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(size, &i));
                app.toasts.good("The picture is on the clipboard");
            });
        },
        ..cmd("frame-copy", "Copy the picture", "Edit", 240, "Puts the frame at the playhead on the clipboard.")
    },
    Cmd {
        icon: Some(Icon::VolumeMute),
        keys: &["Ctrl+M"],
        on: |app| app.start.is_none(),
        checked: Some(|app| app.ui.mixer.mute),
        run: |app| app.ui.mixer.mute ^= true,
        ..cmd("mute", "Mute the preview", "Playback", 140, "Only for listening here, the export keeps its sound.")
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}
