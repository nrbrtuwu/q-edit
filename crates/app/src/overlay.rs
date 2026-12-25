//! What lies over the panels: dialogs and the short messages in the corner.
use crate::App;
use crate::icons::Icon;
use crate::settings::Corner;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn};
use egui::{
    Align, Align2, Area, Color32, Context, Id, Key, Layout, Margin, Modal, Order, Sense, Stroke, Ui, pos2,
    vec2,
};
use std::borrow::Cow;

type Then = Box<dyn FnOnce(&mut App) + Send>;

/// A window over the program that has to be answered first. Open it with `app.open(MyDialog { .. })`.
pub trait Dialog {
    /// For its title bar; empty = without one.
    fn title(&self) -> Cow<'static, str>;
    fn width(&self) -> f32 {
        440.0
    }
    /// Near the top of the window instead of in the middle.
    fn at_top(&self) -> bool {
        false
    }
    /// Draws the content; false closes it. Esc and the cross close it as well. [`buttons`] go at the bottom.
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool;
}

/// The dialogs that are open; only the last one is shown.
#[derive(Default)]
pub struct Dialogs(Vec<Box<dyn Dialog>>);

impl Dialogs {
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }
    pub(crate) fn push(&mut self, d: Box<dyn Dialog>) {
        self.0.push(d);
    }
}

/// Buttons at the bottom of a dialog: `primary` at the right end (Enter presses it as well), the others left of it.
/// 0 = primary, 1 = the first of the others and so on.
pub fn buttons(ui: &mut Ui, primary: &str, enabled: bool, others: &[&str]) -> Option<usize> {
    ui.add_space(12.0);
    let mut hit = None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), theme(ui).row),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !primary.is_empty() {
                let enter = enabled && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.any());
                if Btn::new(primary).primary().enabled(enabled).width(84.0).show(ui).clicked() || enter {
                    hit = Some(0);
                }
            }
            for (i, name) in others.iter().enumerate() {
                if Btn::new(name).width(74.0).show(ui).clicked() {
                    hit = Some(i + 1);
                }
            }
        },
    );
    hit
}

/// A question with buttons:
/// `app.open(Ask::new("Delete the bin?", "The files in it stay.").button("Delete", |app| ...))`.
pub struct Ask {
    title: String,
    text: String,
    buttons: Vec<(String, Option<Then>)>,
    cancel: &'static str,
}

impl Ask {
    /// `title` is the question itself, `text` what people need to know to answer it.
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Ask {
        Ask { title: title.into(), text: text.into(), buttons: vec![], cancel: "Cancel" }
    }
    /// The first one is the main one, which Enter presses. "Cancel" is always there.
    pub fn button(mut self, text: &str, then: impl FnOnce(&mut App) + Send + 'static) -> Ask {
        self.buttons.push((text.into(), Some(Box::new(then))));
        self
    }
    /// Just something to read, with a button to close it.
    pub fn note(title: impl Into<String>, text: impl Into<String>) -> Ask {
        Ask { cancel: "Close", ..Ask::new(title, text) }
    }
}

impl Dialog for Ask {
    fn title(&self) -> Cow<'static, str> {
        self.title.clone().into()
    }
    fn width(&self) -> f32 {
        420.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        ui.label(egui::RichText::new(&self.text).color(t.dim));
        let names: Vec<String> = self.buttons.iter().map(|b| b.0.clone()).collect();
        let (first, rest) = names.split_first().map_or(("", &[][..]), |(f, r)| (f.as_str(), r));
        let mut others: Vec<&str> = rest.iter().map(String::as_str).collect();
        others.push(self.cancel);
        let Some(hit) = buttons(ui, first, true, &others) else { return true };
        if let Some(then) = self.buttons.get_mut(hit).and_then(|b| b.1.take()) {
            then(app);
        }
        false
    }
}

impl App {
    /// A dialog is open and has the keyboard.
    pub(crate) fn has_dialog(&self) -> bool {
        !self.dialogs.0.is_empty()
    }
}

pub(crate) fn show_dialogs(app: &mut App, ctx: &Context) {
    let depth = app.dialogs.0.len();
    let Some(mut d) = app.dialogs.0.pop() else { return };
    let t = theme::of(ctx);
    let id = Id::unique("dialog").with(depth);
    let mut area = Modal::default_area(id);
    if d.at_top() {
        area = area.anchor(Align2::CENTER_TOP, vec2(0.0, 84.0));
    }
    let modal = Modal::new(id).area(area).frame(theme::dialog_frame(&t));
    let dim = (app.settings.look.dim_behind.clamp(0.0, 0.9) * 255.0) as u8;
    let r = modal.backdrop_color(Color32::from_black_alpha(dim)).show(ctx, |ui| {
        ui.set_width(d.width().min(ctx.content_rect().width() - 32.0));
        ui.set_max_height(ctx.content_rect().height() - if d.at_top() { 120.0 } else { 48.0 });
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = d.title();
        let mut keep = true;
        let top = if title.is_empty() { 14 } else { 4 };
        if !title.is_empty() {
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
            let (x, name) = w::cut_right(bar.shrink2(vec2(16.0, 0.0)), 24.0);
            w::text_in(ui.painter(), name, title, theme::bold(14.0), t.text, Align::Min);
            let place = egui::Rect::from_center_size(x.center() + vec2(6.0, 0.0), vec2(20.0, 20.0));
            keep = !w::at(ui, place, |ui| IconBtn::new(Icon::Close, "Close").small().keys("Esc").show(ui))
                .clicked();
        }
        let margin = Margin { left: 16, right: 16, top, bottom: 16 };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            keep &= d.show(app, ui);
        });
        keep
    });
    // a click beside it closes what is only asked for in passing, but no dialog with settings in it
    let away = r.should_close() && (d.at_top() || !r.backdrop_response.clicked());
    if r.inner && !away {
        app.dialogs.0.insert(depth - 1, d);
    }
}

/// How a message looks and how long it stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Good,
    Warn,
    Error,
}

struct Toast {
    id: u64,
    tone: Tone,
    text: String,
    action: Option<(String, Then)>,
    /// Seconds left; the mouse on it stops the clock.
    left: f32,
}

/// Short messages at the bottom right, for what people should know but needn't answer.
#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    next: u64,
    /// Every message since q-edit started, newest last, with when it came.
    pub(crate) past: Vec<(i64, Tone, String)>,
    /// How many of them came since the list was looked at.
    pub(crate) unseen: usize,
}

impl Toasts {
    pub fn info(&mut self, text: impl Into<String>) {
        self.push(Tone::Info, text.into(), None);
    }
    /// Something people waited for is done.
    pub fn good(&mut self, text: impl Into<String>) {
        self.push(Tone::Good, text.into(), None);
    }
    /// It worked, but not quite as asked.
    pub fn warn(&mut self, text: impl Into<String>) {
        self.push(Tone::Warn, text.into(), None);
    }
    /// It didn't work: say what and what to do about it. The technical reason belongs into the log.
    pub fn error(&mut self, text: impl Into<String>) {
        self.push(Tone::Error, text.into(), None);
    }
    /// A message with a button: `app.toasts.with(Tone::Good, "Exported film.mp4", "Show in folder", |app| ...)`.
    pub fn with(
        &mut self,
        tone: Tone,
        text: impl Into<String>,
        button: &str,
        then: impl FnOnce(&mut App) + Send + 'static,
    ) {
        self.push(tone, text.into(), Some((button.into(), Box::new(then))));
    }
    fn push(&mut self, tone: Tone, text: String, action: Option<(String, Then)>) {
        self.past.push((crate::files::now(), tone, text.clone()));
        if self.past.len() > 100 {
            self.past.remove(0);
        }
        self.unseen = (self.unseen + 1).min(self.past.len());
        // the same message twice only starts its time again
        self.list.retain(|t| t.text != text);
        let read = 2.5 + text.chars().count() as f32 / 14.0;
        let left =
            read * if tone == Tone::Error { 2.0 } else { 1.0 } + if action.is_some() { 4.0 } else { 0.0 };
        self.next += 1;
        self.list.push(Toast { id: self.next, tone, text, action, left });
        if self.list.len() > 5 {
            self.list.remove(0);
        }
    }
    /// The texts shown right now, for tests.
    pub fn texts(&self) -> Vec<&str> {
        self.list.iter().map(|t| t.text.as_str()).collect()
    }
}

pub(crate) fn show_toasts(app: &mut App, ctx: &Context) {
    if app.toasts.list.is_empty() {
        return;
    }
    let t = theme::of(ctx);
    let screen = ctx.content_rect();
    let look = &app.settings.look;
    let dt = ctx.input(|i| i.stable_dt).min(0.1) / look.messages_time.clamp(0.25, 5.0);
    let (left, top) = (look.messages_at == Corner::BottomLeft, look.messages_at == Corner::TopRight);
    let start =
        if top { screen.top() + theme::TOP_BAR + 10.0 } else { screen.bottom() - theme::STATUS_BAR - 10.0 };
    let (mut y, mut gone, mut run) = (start, vec![], None);
    let mut soonest = f32::INFINITY;
    for toast in app.toasts.list.iter_mut().rev() {
        let id = Id::unique("toast").with(toast.id);
        let shown = ctx.animate_bool_with_time(id, true, t.anim * 1.5);
        let color = match toast.tone {
            Tone::Info => t.accent,
            Tone::Good => t.good,
            Tone::Warn => t.warn,
            Tone::Error => t.error,
        };
        let icon = match toast.tone {
            Tone::Info => Icon::Info,
            Tone::Good => Icon::Success,
            Tone::Warn => Icon::Warning,
            Tone::Error => Icon::Error,
        };
        let area = Area::new(id)
            .order(Order::Foreground)
            .pivot(match (left, top) {
                (true, _) => Align2::LEFT_BOTTOM,
                (_, true) => Align2::RIGHT_TOP,
                _ => Align2::RIGHT_BOTTOM,
            })
            .fixed_pos(pos2(
                if left {
                    screen.left() + 12.0 - (1.0 - shown) * 12.0
                } else {
                    screen.right() - 12.0 + (1.0 - shown) * 12.0
                },
                y,
            ));
        let frame = theme::popup_frame(&t).inner_margin(Margin { left: 12, right: 8, top: 8, bottom: 8 });
        let r = area.show(ctx, |ui| {
            ui.multiply_opacity(shown);
            frame.show(ui, |ui| {
                ui.set_max_width(340.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.0;
                    ui.add_space(0.0);
                    let (at, _) = ui.allocate_exact_size(vec2(16.0, 20.0), Sense::hover());
                    w::icon_at(ui.painter(), icon, at, color);
                    ui.vertical(|ui| {
                        ui.set_max_width(270.0);
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(&toast.text).color(t.text));
                        if let Some((name, _)) = &toast.action {
                            ui.add_space(4.0);
                            if Btn::new(name).small().show(ui).clicked() {
                                gone.push(toast.id);
                                run = toast.action.take().map(|a| a.1);
                            }
                        }
                    });
                    if IconBtn::new(Icon::Close, "Close").small().show(ui).clicked() {
                        gone.push(toast.id);
                    }
                });
            });
        });
        let rect = r.response.rect;
        ctx.layer_painter(r.response.layer_id).vline(
            rect.left() + 1.0,
            rect.top() + 7.0..=rect.bottom() - 7.0,
            Stroke::new(2.0, color.gamma_multiply(shown)),
        );
        y = if top { rect.bottom() + 8.0 } else { rect.top() - 8.0 };
        let hovered = ctx.input(|i| i.pointer.latest_pos()).is_some_and(|p| rect.contains(p));
        if !hovered {
            toast.left -= dt;
        }
        soonest = soonest.min(toast.left.max(0.0));
        if toast.left <= 0.0 {
            gone.push(toast.id);
        }
    }
    app.toasts.list.retain(|t| !gone.contains(&t.id));
    ctx.request_repaint_after_secs(soonest.clamp(0.05, 0.5));
    if let Some(then) = run {
        then(app);
    }
}
