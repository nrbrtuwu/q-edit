//! Buttons.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Normal,
    Primary,
    Quiet,
    Danger,
}

/// A button with text: `Btn::new("Export").icon(Icon::Export).primary().show(ui).clicked()`.
#[must_use = "it only appears with show()"]
pub struct Btn<'a> {
    text: &'a str,
    icon: Option<Icon>,
    kind: Kind,
    enabled: bool,
    on: bool,
    small: bool,
    arrow: bool,
    width: f32,
    keys: &'a str,
    help: &'a str,
}

impl<'a> Btn<'a> {
    pub fn new(text: &'a str) -> Btn<'a> {
        Btn {
            text,
            icon: None,
            kind: Kind::Normal,
            enabled: true,
            on: false,
            small: false,
            arrow: false,
            width: 0.0,
            keys: "",
            help: "",
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// The one thing people come to a dialog or panel for; at most one of them in sight.
    pub fn primary(mut self) -> Self {
        self.kind = Kind::Primary;
        self
    }
    /// Without a background until the mouse is on it, for bars.
    pub fn quiet(mut self) -> Self {
        self.kind = Kind::Quiet;
        self
    }
    /// Takes something away for good.
    pub fn danger(mut self) -> Self {
        self.kind = Kind::Danger;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// Shown as switched on.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    /// A small arrow at the right end: opens a menu.
    pub fn arrow(mut self) -> Self {
        self.arrow = true;
        self
    }
    /// At least this wide.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// Shortcut for the tooltip.
    pub fn keys(mut self, keys: &'a str) -> Self {
        self.keys = keys;
        self
    }
    /// One sentence for the tooltip.
    pub fn help(mut self, help: &'a str) -> Self {
        self.help = help;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        if !self.enabled {
            return ui.add_enabled_ui(false, |ui| Btn { enabled: true, ..self }.show(ui)).inner;
        }
        let t = theme(ui);
        let font = if self.kind == Kind::Primary { theme::bold(12.5) } else { theme::body() };
        let g = ui.painter().layout_no_wrap(self.text.to_owned(), font, Color32::PLACEHOLDER);
        let pad = if self.kind == Kind::Quiet || self.small { 8.0 } else { 12.0 };
        let icon_room = if self.icon.is_some() { 22.0 } else { 0.0 };
        let content = icon_room + g.size().x + if self.arrow { 16.0 } else { 0.0 };
        let h = if self.small { t.row - 3.0 } else { t.row };
        let lead = if self.icon.is_some() { 2.0 } else { 0.0 };
        let (rect, r) =
            ui.allocate_exact_size(vec2((content + 2.0 * pad - lead).max(self.width), h), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), self.text));
        if ui.is_rect_visible(rect) {
            let white = Color32::WHITE;
            let (fill, mut text) = match self.kind {
                Kind::Normal => (react(ui, &r, t.control, t.hover, t.pressed), t.text),
                Kind::Quiet => (react(ui, &r, t.control.gamma_multiply(0.0), t.control, t.pressed), t.text),
                Kind::Primary => {
                    let c = t.accent_fill;
                    (
                        react(ui, &r, c, theme::mix(c, white, 0.12), theme::mix(c, Color32::BLACK, 0.15)),
                        t.on_accent,
                    )
                }
                Kind::Danger => {
                    let hot = theme::mix(t.error, Color32::BLACK, 0.18);
                    let h = fade(ui, r.id.with("hover"), r.hovered());
                    (
                        react(ui, &r, t.control, hot, theme::mix(hot, Color32::BLACK, 0.15)),
                        theme::mix(t.error, white, h),
                    )
                }
            };
            let fill = if self.on { theme::mix(fill.to_opaque(), t.accent, 0.3) } else { fill };
            if self.on {
                text = theme::mix(t.text, t.accent, 0.35);
            }
            let p = ui.painter();
            p.rect_filled(rect, theme::RADIUS, fill);
            focus_ring(ui, &r, rect, theme::RADIUS);
            let mut x = rect.center().x - content / 2.0;
            if let Some(i) = self.icon {
                let at = Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0));
                icon_at(p, i, at, text);
                x += icon_room;
            }
            let (w, y) = (g.size().x, rect.center().y - g.size().y / 2.0);
            p.galley(pos2(x, y), g, text);
            if self.arrow {
                let at = Rect::from_center_size(pos2(x + w + 11.0, rect.center().y + 0.5), vec2(12.0, 12.0));
                icon_at(p, Icon::ChevronDown, at, t.dim);
            }
        }
        if self.help.is_empty() && self.keys.is_empty() { r } else { tip(r, self.text, self.keys, self.help) }
    }
}

/// A plain button; true when it was clicked.
pub fn button(ui: &mut Ui, text: &str) -> bool {
    Btn::new(text).show(ui).clicked()
}

/// A square button with an icon: `IconBtn::new(Icon::Snap, "Snapping").on(snap).show(ui).clicked()`. The name is the
/// tooltip and what a screen reader says.
#[must_use = "it only appears with show()"]
pub struct IconBtn<'a> {
    icon: Icon,
    name: &'a str,
    on: bool,
    enabled: bool,
    size: f32,
    glyph: f32,
    color: Option<Color32>,
    keys: &'a str,
    help: &'a str,
}

impl<'a> IconBtn<'a> {
    pub fn new(icon: Icon, name: &'a str) -> IconBtn<'a> {
        IconBtn {
            icon,
            name,
            on: false,
            enabled: true,
            size: 26.0,
            glyph: 16.0,
            color: None,
            keys: "",
            help: "",
        }
    }
    /// Shown as switched on.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// 20 points, for headers of tracks and lists.
    pub fn small(mut self) -> Self {
        (self.size, self.glyph) = (20.0, 14.0);
        self
    }
    /// 32 points with a 20 point icon, for the main buttons like Play.
    pub fn big(mut self) -> Self {
        (self.size, self.glyph) = (32.0, 20.0);
        self
    }
    /// Another colour than that of text.
    pub fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }
    /// Shortcut for the tooltip.
    pub fn keys(mut self, keys: &'a str) -> Self {
        self.keys = keys;
        self
    }
    /// One sentence for the tooltip.
    pub fn help(mut self, help: &'a str) -> Self {
        self.help = help;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        if !self.enabled {
            return ui.add_enabled_ui(false, |ui| IconBtn { enabled: true, ..self }.show(ui)).inner;
        }
        let t = theme(ui);
        let (rect, r) = ui.allocate_exact_size(vec2(self.size, self.size), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), self.on, self.name));
        if ui.is_rect_visible(rect) {
            let rest = if self.on { t.accent.gamma_multiply(0.2) } else { t.control.gamma_multiply(0.0) };
            let hover = if self.on { t.accent.gamma_multiply(0.3) } else { t.hover };
            let fill = react(ui, &r, rest, hover, if self.on { hover } else { t.pressed });
            ui.painter().rect_filled(rect, theme::RADIUS, fill);
            focus_ring(ui, &r, rect, theme::RADIUS);
            let h = fade(ui, r.id.with("hover"), r.hovered());
            let rest = theme::mix(t.dim, t.text, 0.45);
            let color = match self.color {
                Some(c) => c,
                None if self.on => theme::mix(t.accent, Color32::WHITE, 0.25),
                None => theme::mix(rest, t.text, h),
            };
            icon_at(
                ui.painter(),
                self.icon,
                Rect::from_center_size(rect.center(), vec2(self.glyph, self.glyph)),
                color,
            );
        }
        tip(r, self.name, self.keys, self.help)
    }
}

/// A square button with an icon; true when it was clicked.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> bool {
    IconBtn::new(icon, name).show(ui).clicked()
}
