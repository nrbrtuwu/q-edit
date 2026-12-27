//! What panels are put together from: sections, rows, empty states, small signs, meters.
use super::*;
use egui::{Direction, Layout, ScrollArea, Stroke};

/// Explains a control when the mouse rests on it: its name, its keys and, where useful, one sentence. The sentence (or
/// the name) also shows in the status bar at once.
pub fn tip(r: Response, name: &str, keys: &str, help: &str) -> Response {
    if r.hovered() {
        hint(&r.ctx, if help.is_empty() { name } else { help });
    }
    let show = |ui: &mut Ui| {
        let t = theme(ui);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(5, 3)).show(ui, |ui| {
            ui.set_max_width(280.0);
            ui.spacing_mut().item_spacing = vec2(10.0, 3.0);
            ui.horizontal(|ui| {
                let font = if help.is_empty() { theme::body() } else { theme::bold(12.5) };
                ui.label(egui::RichText::new(name).font(font).color(t.text));
                if t.tip_keys && !keys.is_empty() {
                    key_caps(ui, keys);
                }
            });
            if !help.is_empty() {
                ui.label(egui::RichText::new(help).font(theme::small()).color(t.dim));
            }
        });
    };
    if r.enabled() { r.on_hover_ui(show) } else { r.on_disabled_hover_ui(show) }
}

/// Keys drawn as key caps: "Ctrl+Shift+S".
pub fn key_caps(ui: &mut Ui, keys: &str) -> Response {
    let t = theme(ui);
    let mut parts: Vec<&str> = keys.split('+').filter(|k| !k.is_empty()).collect();
    if keys.ends_with('+') {
        parts.push("+");
    }
    let p = ui.painter().clone();
    let widths: Vec<f32> =
        parts.iter().map(|k| (text_width(&p, k, theme::small()) + 9.0).max(17.0).round()).collect();
    let w = widths.iter().sum::<f32>() + 3.0 * (parts.len().max(1) - 1) as f32;
    let (rect, r) = ui.allocate_exact_size(vec2(w, 17.0), Sense::hover());
    let mut x = rect.left();
    for (k, w) in parts.iter().zip(widths) {
        let cap = Rect::from_min_size(pos2(x, rect.top()), vec2(w, 17.0));
        p.rect(cap, CornerRadius::same(3), t.control, Stroke::new(1.0, t.pressed), StrokeKind::Inside);
        text_in(&p, cap, *k, theme::small(), t.dim, Align::Center);
        x += w + 3.0;
    }
    r
}

/// A few letters on a grey ground: "4K", "VFR", "3".
pub fn badge(ui: &mut Ui, text: &str) -> Response {
    let t = theme(ui);
    badge_colored(ui, text, t.dim, t.control)
}

/// badge() in colours of your own.
pub fn badge_colored(ui: &mut Ui, text: &str, color: Color32, fill: Color32) -> Response {
    let font = theme::small();
    let w = text_width(ui.painter(), text, font.clone()) + 10.0;
    let (rect, r) = ui.allocate_exact_size(vec2(w.max(16.0), 16.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), fill);
    text_in(ui.painter(), rect, text, font, color, Align::Center);
    r
}

/// Text in the dim colour and the small size, for explanations; it wraps.
pub fn note(ui: &mut Ui, text: &str) -> Response {
    let t = theme(ui);
    ui.label(egui::RichText::new(text).font(theme::small()).color(t.dim))
}

/// How far something is, 0..1; None = it can't be told, a piece of the bar moves to and fro.
pub fn progress(ui: &mut Ui, part: Option<f32>, width: f32) -> Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, t.pressed);
    let (from, to) = match part {
        Some(p) => (0.0, p.clamp(0.0, 1.0)),
        None if t.anim == 0.0 => (0.3, 0.7),
        None => {
            ui.ctx().request_repaint_after_secs(1.0 / 60.0);
            let x = (ui.input(|i| i.time) * 0.7).fract() as f32 * 1.4 - 0.4;
            (x.max(0.0), (x + 0.4).min(1.0))
        }
    };
    let x = |f: f32| egui::lerp(rect.x_range(), f);
    if to > from {
        ui.painter().rect_filled(rect.with_min_x(x(from)).with_max_x(x(to)), 2.0, t.accent);
    }
    r.widget_info(|| {
        let mut i = egui::WidgetInfo::new(egui::Role::ProgressIndicator);
        i.value = part.map(f64::from);
        i
    });
    r
}

/// Something is on its way.
pub fn spinner(ui: &mut Ui, size: f32) -> Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    spinner_at(ui, rect, t.dim);
    r
}

/// spinner() at a certain place, e.g. on a thumbnail that isn't ready.
pub fn spinner_at(ui: &Ui, rect: Rect, color: Color32) {
    let still = theme(ui).anim == 0.0;
    let turn = if still { 0.0 } else { (ui.input(|i| i.time) * 0.9).fract() as f32 * std::f32::consts::TAU };
    let radius = rect.width().min(rect.height()) / 2.0 - 1.5;
    let points =
        (0..=20).map(|i| rect.center() + egui::Vec2::angled(turn + i as f32 * 0.22) * radius).collect();
    ui.painter().circle_stroke(rect.center(), radius, Stroke::new(1.5, color.gamma_multiply(0.25)));
    ui.painter().line(points, egui::epaint::PathStroke::new(1.5, color));
    if !still {
        ui.ctx().request_repaint_after_secs(1.0 / 60.0);
    }
}

/// Levels of one channel in dB.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
    /// The highest peak of the last seconds.
    pub hold: f32,
}

impl Level {
    pub const SILENT: Level = Level { peak: -200.0, rms: -200.0, hold: -200.0 };
}

/// Draws the bar of a level meter; it stands upright if it is higher than wide. `range`: the dB at its empty end, e.g.
/// -60. The strong part is what the ear hears (RMS), the lighter one the peak.
pub fn meter(p: &Painter, rect: Rect, l: Level, range: f32, t: &Theme) {
    let upright = rect.height() >= rect.width();
    let at = |db: f32| (1.0 - db / range).clamp(0.0, 1.0);
    let part = |from: f32, to: f32| {
        let (a, b) = (at(from), at(to));
        if upright {
            let y = |f: f32| egui::lerp(rect.bottom()..=rect.top(), f);
            Rect::from_min_max(pos2(rect.left(), y(b)), pos2(rect.right(), y(a)))
        } else {
            let x = |f: f32| egui::lerp(rect.x_range(), f);
            Rect::from_min_max(pos2(x(a), rect.top()), pos2(x(b), rect.bottom()))
        }
    };
    p.rect_filled(rect, 1.0, t.input);
    for (from, to) in [(range, -12.0), (-12.0, -3.0), (-3.0, 0.0)] {
        let color = t.level(to - 0.01);
        if l.peak > from {
            p.rect_filled(part(from, l.peak.min(to)), 0.0, theme::mix(t.input, color, 0.55));
        }
        if l.rms > from {
            p.rect_filled(part(from, l.rms.min(to)), 0.0, color);
        }
    }
    if l.hold > range {
        let line = part(l.hold, l.hold).expand2(if upright { vec2(0.0, 0.75) } else { vec2(0.75, 0.0) });
        p.rect_filled(line.intersect(rect), 0.0, t.level(l.hold));
    }
}

/// The numbers beside an upright meter of the same height and range, as many as there is room for. `rect` is the space for
/// them: 20 points are enough. The outer ones stick out by half a line.
pub fn meter_scale(p: &Painter, rect: Rect, range: f32, t: &Theme) {
    let mut last = f32::NEG_INFINITY;
    for db in [0.0, -6.0, -12.0, -18.0, -24.0, -36.0, -48.0, -60.0f32] {
        let y = egui::lerp(rect.top()..=rect.bottom(), db / range);
        if db >= range && y - last >= 16.0 {
            last = y;
            p.hline(rect.left()..=rect.left() + 3.0, y, Stroke::new(1.0, t.line));
            let line = Rect::from_min_max(pos2(rect.left() + 5.0, y - 8.0), pos2(rect.right(), y + 8.0));
            text_in(p, line, format!("{}", db.abs()), FontId::proportional(10.0), t.faint, Align::Min);
        }
    }
}

/// What a panel shows while it has nothing: an icon, one line, one sentence and perhaps what to do about it. True when
/// the button was pressed.
pub fn empty(ui: &mut Ui, icon: Icon, title: &str, text: &str, action: Option<(Icon, &str)>) -> bool {
    let t = theme(ui);
    let room = ui.available_rect_before_wrap();
    let p = ui.painter().clone();
    let wrap = (room.width() - 24.0).clamp(40.0, 300.0);
    let lines = |s: &str, font: FontId, color: Color32| {
        let mut job = LayoutJob::simple(s.to_owned(), font, color, wrap);
        job.halign = Align::Center;
        p.layout_job(job)
    };
    let (title, text) = (lines(title, theme::body(), t.dim), lines(text, theme::small(), t.faint));
    let button = action.map_or(0.0, |_| t.row + 14.0);
    let show_icon = room.height() > 90.0 + text.size().y + button && room.width() > 60.0;
    let h = if show_icon { 42.0 } else { 0.0 } + title.size().y + 5.0 + text.size().y + button;
    let mut y = room.top() + ((room.height() - h) * 0.46).max(4.0);
    let x = room.center().x;
    if show_icon {
        icon_at(
            &p,
            icon,
            Rect::from_center_size(pos2(x, y + 14.0), vec2(28.0, 28.0)),
            theme::mix(t.panel, t.faint, 0.75),
        );
        y += 42.0;
    }
    let (th, xh) = (title.size().y, text.size().y);
    p.galley(pos2(x, y), title, t.dim);
    p.galley(pos2(x, y + th + 5.0), text, t.faint);
    y += th + 5.0 + xh + 14.0;
    let mut pressed = false;
    if let Some((icon, name)) = action {
        let w = text_width(&p, name, theme::body()) + 46.0;
        let rect = Rect::from_min_size(pos2(x - w / 2.0, y), vec2(w, t.row));
        pressed = at(ui, rect.expand(3.0), |ui| {
            let layout = Layout::centered_and_justified(Direction::TopDown);
            ui.with_layout(layout, |ui| Btn::new(name).icon(icon).show(ui).clicked()).inner
        });
    }
    ui.advance_cursor_after_rect(room);
    pressed
}

/// A list of sections and rows that scrolls when it doesn't fit, with the usual margins. The body of most panels.
pub fn body<R>(ui: &mut Ui, id: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin { left: 10, right: 12, top: 6, bottom: 12 })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    f(ui)
                })
                .inner
        })
        .inner
}

/// A group of rows under a title that can be folded: `Section::new("Crop").changed(any).show(ui, |ui| ...)`.
#[must_use = "it only appears with show()"]
pub struct Section<'a> {
    title: &'a str,
    id: &'a str,
    open: bool,
    changed: bool,
    on: Option<&'a mut bool>,
    help: &'a str,
}

/// What happened in the header of a section.
pub struct SectionOut {
    /// "Reset" was pressed: put everything in it back to its default.
    pub reset: bool,
    /// The switch was used.
    pub switched: bool,
    /// The header, for a context menu or dragging.
    pub header: Response,
}

impl<'a> Section<'a> {
    pub fn new(title: &'a str) -> Section<'a> {
        Section { title, id: title, open: true, changed: false, on: None, help: "" }
    }
    /// Needed when two sections have the same title; whether it is open is remembered under this name.
    pub fn id(mut self, id: &'a str) -> Self {
        self.id = id;
        self
    }
    /// Folded until somebody opens it.
    pub fn closed(mut self) -> Self {
        self.open = false;
        self
    }
    /// Something in it isn't at its default: shows a reset button.
    pub fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }
    /// A switch that turns the whole section on and off.
    pub fn switch(mut self, on: &'a mut bool) -> Self {
        self.on = Some(on);
        self
    }
    /// One sentence for the tooltip.
    pub fn help(mut self, help: &'a str) -> Self {
        self.help = help;
        self
    }

    pub fn show(self, ui: &mut Ui, f: impl FnOnce(&mut Ui)) -> SectionOut {
        let t = theme(ui);
        let open = kept(ui.ctx(), |k| k.open.get(self.id).copied()).unwrap_or(self.open);
        let (rect, r) =
            ui.allocate_exact_size(vec2(ui.available_width(), t.row + 4.0), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), open, self.title));
        let p = ui.painter().clone();
        let h = fade(ui, r.id.with("hover"), r.contains_pointer());
        p.rect_filled(rect.expand2(vec2(4.0, 0.0)), theme::RADIUS, theme::mix(t.panel, t.control, h * 0.55));
        let arrow = Rect::from_center_size(pos2(rect.left() + 6.0, rect.center().y), vec2(12.0, 12.0));
        icon_at(
            &p,
            if open { Icon::ChevronDown } else { Icon::ChevronRight },
            arrow,
            theme::mix(t.dim, t.text, h),
        );
        let mut right = rect.right();
        let mut out = SectionOut { reset: false, switched: false, header: r.clone() };
        if let Some(on) = self.on {
            let at_right =
                Rect::from_min_max(pos2(right - 28.0, rect.top() + 2.0), pos2(right - 2.0, rect.bottom()));
            out.switched = at(ui, at_right, |ui| switch(ui, on, self.title)).changed();
            right -= 32.0;
        }
        if self.changed {
            let c = rect.center().y;
            let place = Rect::from_min_max(pos2(right - 22.0, c - 10.0), pos2(right - 2.0, c + 10.0));
            let name = format!("Reset {}", self.title.to_lowercase());
            out.reset = at(ui, place, |ui| IconBtn::new(Icon::Reset, &name).small().show(ui)).clicked();
            right -= 24.0;
        }
        let title = Rect::from_min_max(pos2(rect.left() + 18.0, rect.top()), pos2(right, rect.bottom()));
        text_in(&p, title, self.title, theme::bold(12.5), t.text, Align::Min);
        focus_ring(ui, &r, rect, theme::RADIUS);
        if r.clicked() {
            kept(ui.ctx(), |k| k.open.insert(self.id.to_owned(), !open));
        }
        if !self.help.is_empty() {
            out.header = tip(r, self.title, "", self.help);
        }
        if open {
            let id = steady_id(ui, self.id);
            ui.scope_builder(UiBuilder::new().scope_id(id), f);
            ui.add_space(6.0);
        }
        out
    }
}

/// Width of the labels of rows, the same for all rows of a panel.
pub fn label_width(ui: &Ui) -> f32 {
    (ui.max_rect().width() * 0.34).clamp(64.0, 130.0)
}

/// Label on the left, control on the right: `row(ui, "Opacity", |ui| slider(ui, &mut v, meta))`.
pub fn row<R>(ui: &mut Ui, label: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    Row::new(label).show(ui, control).1
}

/// A row() with more to it.
#[must_use = "it only appears with show()"]
pub struct Row<'a> {
    label: &'a str,
    changed: bool,
    help: &'a str,
}

impl<'a> Row<'a> {
    pub fn new(label: &'a str) -> Row<'a> {
        Row { label, changed: false, help: "" }
    }
    /// Not at its default: the label is brighter.
    pub fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }
    /// One sentence for the tooltip.
    pub fn help(mut self, help: &'a str) -> Self {
        self.help = help;
        self
    }
    /// The label's response (double-click = reset, context menu) and what `control` returned.
    pub fn show<R>(self, ui: &mut Ui, control: impl FnOnce(&mut Ui) -> R) -> (Response, R) {
        let t = theme(ui);
        let mut full = ui.available_rect_before_wrap();
        if ui.layout().is_horizontal() && ui.layout().vertical_align() == Align::Center {
            // in a bar: in its middle, like everything else there
            full.min.y += ((full.height() - t.row) / 2.0).max(0.0).round();
        }
        let w = label_width(ui);
        let label = Rect::from_min_size(full.min, vec2(w, t.row));
        let id = steady_id(ui, self.label);
        let mut r = ui.interact(label, id.with("label"), Sense::click());
        let color = if self.changed { t.text } else { t.dim };
        let cut = text_in(
            ui.painter(),
            label.with_max_x(label.right() - 8.0),
            self.label,
            theme::body(),
            color,
            Align::Min,
        );
        if cut || !self.help.is_empty() {
            r = tip(r, self.label, "", self.help);
        }
        let place =
            Rect::from_min_max(pos2(label.right(), full.top()), pos2(full.right(), full.top() + t.row));
        let layout = Layout::left_to_right(Align::Center);
        let mut child = ui.new_child(UiBuilder::new().scope_id(id).max_rect(place).layout(layout));
        child.spacing_mut().item_spacing.x = 6.0;
        set_row_label(&child, self.label);
        let out = control(&mut child);
        set_row_label(ui, "");
        ui.advance_cursor_after_rect(label.union(child.min_rect()).with_max_x(full.right()));
        (r, out)
    }
}

/// Two parts of a panel with a bar between them to drag. The place is remembered under `id`. Then draw with [`at`]:
/// `let (list, rest) = split(ui, "media.bins", true, 160.0, 100.0);`
///
/// `side_by_side`: left and right, else top and bottom. `first` is the size of the first part to begin with, `min` the
/// smallest of both.
pub fn split(ui: &mut Ui, id: &str, side_by_side: bool, first: f32, min: f32) -> (Rect, Rect) {
    let t = theme(ui);
    let all = ui.available_rect_before_wrap();
    let room = if side_by_side { all.width() } else { all.height() };
    let limit = |v: f32| v.min(room - min).max(min.min(room / 2.0));
    let size = limit(kept(ui.ctx(), |k| k.sizes.get(id).copied()).unwrap_or(first));
    let bar = |size: f32| {
        if side_by_side {
            Rect::from_min_size(pos2(all.left() + size, all.top()), vec2(1.0, all.height()))
        } else {
            Rect::from_min_size(pos2(all.left(), all.top() + size), vec2(all.width(), 1.0))
        }
    };
    let grab = bar(size).expand2(if side_by_side { vec2(3.0, 0.0) } else { vec2(0.0, 3.0) });
    let r = ui.interact(grab, ui.scope_id().with(id), Sense::click_and_drag());
    let mut now = size;
    if r.dragged()
        && let Some(p) = r.interact_pointer_pos()
    {
        now = limit(if side_by_side { p.x - all.left() } else { p.y - all.top() });
        kept(ui.ctx(), |k| k.sizes.insert(id.to_owned(), now));
    }
    if r.double_clicked() {
        kept(ui.ctx(), |k| k.sizes.remove(id));
    }
    let hot = fade(ui, r.id.with("hover"), r.hovered() || r.dragged());
    ui.painter().rect_filled(bar(now), 0.0, theme::mix(t.line_soft, t.accent, hot));
    use egui::CursorIcon::{ResizeHorizontal, ResizeVertical};
    r.on_hover_and_drag_cursor(if side_by_side { ResizeHorizontal } else { ResizeVertical });
    if side_by_side {
        (all.with_max_x(all.left() + now), all.with_min_x(all.left() + now + 1.0))
    } else {
        (all.with_max_y(all.top() + now), all.with_min_y(all.top() + now + 1.0))
    }
}

/// A bar of tools at the top of a panel; what `f` adds goes from left to right, `ui.with_layout(right_to_left)` for the
/// other end works too. The rest of the panel stays below.
pub fn toolbar<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), t.toolbar), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.line_soft));
    let layout = Layout::left_to_right(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(6.0, 0.0))).layout(layout));
    child.spacing_mut().item_spacing.x = 3.0;
    f(&mut child)
}

/// Puts what `f` adds at the right end of a bar, the first one outermost.
pub fn right<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::right_to_left(Align::Center), f).inner
}

/// A thin upright line between groups of tools.
pub fn gap(ui: &mut Ui) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 16.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, t.line));
}
