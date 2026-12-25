//! The picture on the whole screen, and on a second one.
use super::view::View;
use super::{bar, draw_picture};
use crate::App;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Color32, Context, CursorIcon, Key, Modifiers, Rect, Sense, Ui, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};

/// Full screen in this window.
#[derive(Default)]
pub struct Cinema {
    pub on: bool,
    /// When the mouse moved last: the controls go away a little later.
    moved: f64,
    /// The window was already filling the screen without its frame.
    was: bool,
}

/// Turns it on or off.
pub fn toggle(app: &mut App) {
    let ctx = app.ctx.clone();
    let c = &mut app.ui.viewer.cinema;
    c.on = !c.on;
    if c.on {
        c.was = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        c.moved = ctx.input(|i| i.time);
    }
    let on = c.on || c.was;
    super::typing::end(app, &ctx);
    app.ui.viewer.mode = super::Mode::Move;
    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
}

/// Draws the whole window as the picture, with controls while the mouse moves.
pub fn show(app: &mut App, ui: &mut Ui) {
    let all = ui.max_rect();
    let ctx = ui.ctx().clone();
    ui.painter().rect_filled(all, 0.0, Color32::BLACK);
    let r = ui.interact(all, ui.scope_id().with("cinema"), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Picture in full screen"));
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) || r.double_clicked() {
        return toggle(app);
    }
    if r.clicked() {
        app.run("play");
    }
    let s = app.ed.project().seq();
    let view = View::filling(all, (s.width as f64, s.height as f64), ctx.pixels_per_point());
    super::program(app, ui, &view);
    let (now, moving) = ui.input(|i| (i.time, i.pointer.velocity().length() > 0.0 || i.pointer.any_down()));
    if moving {
        app.ui.viewer.cinema.moved = now;
    }
    let bottom = Rect::from_min_max(pos2(all.left(), all.bottom() - 72.0), all.max);
    let on_bar = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| bottom.contains(p));
    let left = 2.0 - (now - app.ui.viewer.cinema.moved);
    if left <= 0.0 && !on_bar && !egui::Popup::is_any_open(&ctx) {
        ctx.set_cursor_icon(CursorIcon::None);
        return;
    }
    if left > 0.0 {
        ctx.request_repaint_after_secs(left as f32 + 0.02);
    }
    let t = theme(ui);
    let width = (all.width() - 48.0).min(1000.0);
    let panel = Rect::from_center_size(pos2(all.center().x, all.bottom() - 44.0), vec2(width, 58.0));
    ui.painter().rect_filled(panel, theme::RADIUS_BIG, t.panel);
    // clicks beside the buttons aren't meant for the picture
    ui.interact(panel, ui.scope_id().with("cinema bar"), Sense::click_and_drag());
    let inner = panel.shrink2(vec2(4.0, 5.0));
    let (scrub, rest) = w::cut_top(inner, bar::SCRUB);
    bar::show(app, ui, scrub, rest);
}

/// The picture on another screen, for as long as it is switched on.
#[derive(Default)]
pub struct Second {
    pub on: bool,
    /// How large the picture is there, in its pixels.
    size: Option<(u32, u32)>,
}

impl Second {
    /// The pixels it needs, while it is on.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.size.filter(|_| self.on)
    }
}

/// How many screens there are.
pub fn screens() -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
    // SAFETY: only asks for a number
    unsafe { GetSystemMetrics(SM_CMONITORS) }
}

/// Shows it; to be called in every frame of the window.
pub fn second(app: &mut App, ctx: &Context) {
    if !app.ui.viewer.second.on || app.start.is_some() {
        return;
    }
    let builder = ViewportBuilder::default()
        .with_title("q-edit picture")
        .with_taskbar(false)
        .with_decorations(false)
        .with_monitor(app.ui.viewer.screen);
    let mut close = false;
    ctx.show_viewport_immediate(ViewportId::from_hash_of("picture"), builder, |ui, _| {
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, Color32::BLACK);
        let s = app.ed.project().seq();
        let view = View::filling(all, (s.width as f64, s.height as f64), ui.ctx().pixels_per_point());
        let size = view.wanted().1;
        app.ui.viewer.second.size = Some(size);
        // the viewer asks for a picture that is good for both; without it this has to
        if app.ui.viewer.drawn.0 + 2 < ctx.cumulative_pass_nr() {
            app.picture(size, None, false);
        }
        if let Some((id, p)) = app.shown_picture() {
            draw_picture(ui.painter(), *id, p, &view);
        }
        close = ui.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape))
            || ui.interact(all, ui.scope_id().with("picture"), Sense::click()).double_clicked();
        if ui.input(|i| i.key_pressed(Key::Space)) {
            app.run("play");
        }
    });
    if close {
        app.ui.viewer.second.on = false;
    }
}
