//! Menus and popups. Menus of commands are made by `commands::menu`; these are the pieces for others.
use super::*;
use egui::containers::menu::{MenuState, SubMenu};
use egui::{Popup, PopupCloseBehavior};

/// A line of a menu: `MenuItem::new("Rename").icon(Icon::Edit).keys("F2").show(ui).clicked()`.
#[must_use = "it only appears with show()"]
pub struct MenuItem<'a> {
    text: &'a str,
    icon: Option<Icon>,
    dot: Option<Color32>,
    keys: &'a str,
    enabled: bool,
    checked: bool,
    danger: bool,
    arrow: bool,
}

impl<'a> MenuItem<'a> {
    pub fn new(text: &'a str) -> MenuItem<'a> {
        MenuItem {
            text,
            icon: None,
            dot: None,
            keys: "",
            enabled: true,
            checked: false,
            danger: false,
            arrow: false,
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// A coloured dot instead of an icon, for labels.
    pub fn dot(mut self, color: Color32) -> Self {
        self.dot = Some(color);
        self
    }
    pub fn keys(mut self, keys: &'a str) -> Self {
        self.keys = keys;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// Shows a check mark in place of the icon.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    /// Takes something away for good.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    /// The width it needs; a menu is as wide as its widest item.
    pub fn width(&self, p: &Painter) -> f32 {
        let keys = if self.keys.is_empty() { 0.0 } else { text_width(p, self.keys, theme::small()) + 28.0 };
        30.0 + text_width(p, self.text, theme::body()) + keys + if self.arrow { 26.0 } else { 14.0 }
    }
    pub fn show(self, ui: &mut Ui) -> Response {
        if !self.enabled {
            return ui.add_enabled_ui(false, |ui| MenuItem { enabled: true, ..self }.show(ui)).inner;
        }
        let t = theme(ui);
        let least = self.width(ui.painter()).max(150.0);
        let room = if ui.is_sizing_pass() { ui.min_rect().width() } else { ui.available_width() };
        let (rect, r) = ui.allocate_exact_size(vec2(least.max(room), t.row), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, ui.is_enabled(), self.text));
        let p = ui.painter();
        let open = self.arrow && {
            let id = SubMenu::id_from_widget_id(r.id);
            MenuState::from_ui(ui, |state, _| state.open_item == Some(id))
        };
        if (r.hovered() || r.has_focus() || open) && ui.is_enabled() {
            p.rect_filled(
                rect,
                theme::RADIUS,
                if self.danger { t.error.gamma_multiply(0.22) } else { t.hover },
            );
        }
        let color = if self.danger { t.error } else { t.text };
        let (mark, mut rest) = cut_left(rect, 30.0);
        let mark = Rect::from_center_size(mark.center() + vec2(0.0, 0.0), vec2(16.0, 16.0));
        if self.checked {
            icon_at(p, Icon::Check, mark, t.accent);
        } else if let Some(c) = self.dot {
            p.circle_filled(mark.center(), 5.0, c);
        } else if let Some(i) = self.icon {
            icon_at(p, i, mark, if self.danger { t.error } else { theme::mix(t.dim, t.text, 0.25) });
        }
        if self.arrow {
            let (arrow, left) = cut_right(rest, 22.0);
            icon_at(p, Icon::ChevronRight, arrow.shrink2(vec2(5.0, 0.0)), t.dim);
            rest = left;
        }
        rest.max.x -= 8.0;
        text_in(p, rest, self.keys, theme::small(), t.faint, Align::Max);
        text_in(p, rest, self.text, theme::body(), color, Align::Min);
        r
    }
}

/// A line with an icon in a menu; true when it was picked.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, text: &str) -> bool {
    MenuItem { icon, ..MenuItem::new(text) }.show(ui).clicked()
}

/// A line of a menu that opens another menu beside it.
pub fn submenu(ui: &mut Ui, icon: Option<Icon>, text: &str, content: impl FnOnce(&mut Ui)) {
    let r = MenuItem { icon, arrow: true, ..MenuItem::new(text) }.show(ui);
    SubMenu::new().show(ui, &r, content);
}

/// A line between two groups of a menu.
pub fn menu_line(ui: &mut Ui) {
    let w = if ui.is_sizing_pass() { ui.min_rect().width() } else { ui.available_width() };
    let (rect, _) = ui.allocate_exact_size(vec2(w, 9.0), Sense::hover());
    ui.painter().hline(
        rect.shrink2(vec2(4.0, 0.0)).x_range(),
        rect.center().y,
        Stroke::new(1.0, theme(ui).line),
    );
}

/// Opens a menu below a button of yours when that is clicked; picking something closes it.
/// `menu_below(&Btn::new("Fit").arrow().show(ui), |ui| { ... })`
pub fn menu_below(button: &Response, content: impl FnOnce(&mut Ui)) {
    Popup::menu(button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        content(ui);
    });
}

/// Opens a popup below a button of yours when that is clicked; it stays open until somebody clicks elsewhere or
/// `ui.close()` is called in it.
pub fn popup<R>(button: &Response, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let t = theme::of(&button.ctx);
    Popup::from_toggle_button_response(button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(theme::popup_frame(&t))
        .show(content)
        .map(|r| r.inner)
}
