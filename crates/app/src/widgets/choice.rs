//! On or off, one of several, one from a long list.
use super::*;
use egui::{Key, Modifiers, Popup, PopupCloseBehavior, ScrollArea};

/// A check box with its text.
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let t = theme(ui);
    let g = ui.painter().layout_no_wrap(text.to_owned(), theme::body(), t.text);
    let gap = if text.is_empty() { 0.0 } else { 7.0 };
    let (rect, mut r) = ui.allocate_exact_size(vec2(16.0 + gap + g.size().x, t.row), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, text));
    let b = Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(14.0, 14.0));
    let radius = CornerRadius::same(3);
    let (h, f) = (fade(ui, r.id.with("hover"), r.hovered()), fade(ui, r.id.with("on"), *on));
    let fill =
        theme::mix(theme::mix(t.input, t.control, h), theme::mix(t.accent_fill, Color32::WHITE, h * 0.1), f);
    let line = theme::mix(theme::mix(t.faint, t.dim, h), t.accent_fill, f);
    ui.painter().rect(b, radius, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    if f > 0.0 {
        let c = |x: f32, y: f32| pos2(b.left() + x, b.top() + y);
        let line = egui::epaint::PathStroke::new(1.8, t.on_accent.gamma_multiply(f));
        ui.painter().line(vec![c(3.4, 7.2), c(6.0, 9.8), c(10.6, 4.6)], line);
    }
    focus_ring(ui, &r, b, radius);
    let y = middle(ui.painter(), rect, g.size().y);
    ui.painter().galley(pos2(rect.left() + 16.0 + gap, y), g, t.text);
    r
}

/// A switch without text, for turning whole sections on and off.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let t = theme(ui);
    let (rect, mut r) = ui.allocate_exact_size(vec2(26.0, t.row), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, name));
    let b = Rect::from_center_size(rect.center(), vec2(26.0, 14.0));
    let (h, f) = (fade(ui, r.id.with("hover"), r.hovered()), fade(ui, r.id.with("on"), *on));
    let off = theme::mix(t.pressed, t.faint, h * 0.4);
    ui.painter().rect_filled(b, 7.0, theme::mix(off, theme::mix(t.accent_fill, Color32::WHITE, h * 0.1), f));
    let x = egui::lerp(b.left() + 7.0..=b.right() - 7.0, f);
    ui.painter().circle_filled(
        pos2(x, b.center().y),
        5.0,
        theme::mix(theme::mix(t.dim, t.text, 0.4), Color32::WHITE, f),
    );
    focus_ring(ui, &r, b, CornerRadius::same(7));
    r
}

/// Two to five choices side by side, all visible.
pub fn segmented<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) -> Response {
    let list: Vec<_> = items.iter().map(|(v, name)| (v.clone(), None, *name)).collect();
    segments(ui, value, &list)
}

/// segmented() with icons; the texts become tooltips.
pub fn segmented_icons<T: PartialEq + Clone>(
    ui: &mut Ui,
    value: &mut T,
    items: &[(T, Icon, &str)],
) -> Response {
    let list: Vec<_> = items.iter().map(|(v, icon, name)| (v.clone(), Some(*icon), *name)).collect();
    segments(ui, value, &list)
}

fn segments<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, items: &[(T, Option<Icon>, &str)]) -> Response {
    let t = theme(ui);
    let font = theme::body();
    let widths = |around: f32| -> Vec<f32> {
        let text = |name: &str| (text_width(ui.painter(), name, font.clone()) + around).ceil();
        items.iter().map(|(_, icon, name)| if icon.is_some() { 28.0 } else { text(name) }).collect()
    };
    let mut widths_now = widths(22.0);
    // closer together where there is little room
    let over = widths_now.iter().sum::<f32>() + 4.0 - ui.available_width();
    if over > 0.0 && ui.available_width() > 0.0 {
        widths_now = widths((22.0 - (over / items.len().max(1) as f32).ceil()).max(8.0));
    }
    let widths = widths_now;
    let (rect, mut out) =
        ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 4.0, t.row), Sense::hover());
    ui.painter().rect(rect, theme::RADIUS, t.input, Stroke::new(1.0, t.line), StrokeKind::Inside);
    let mut x = rect.left() + 2.0;
    let mut cells = vec![];
    for ((v, icon, name), w) in items.iter().zip(&widths) {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(*w, rect.height() - 4.0));
        x += w;
        let r = ui.interact(cell, out.id.with(name), Sense::click());
        if r.clicked() && *value != *v {
            *value = v.clone();
            out.mark_changed();
        }
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), *value == *v, *name)
        });
        cells.push((cell, r, *icon, *name));
    }
    if let Some(i) = items.iter().position(|i| i.0 == *value) {
        // the highlight glides to the new place
        let (cell, id) = (cells[i].0, out.id.with("mark"));
        let time = t.anim * 1.4;
        let left = ui.ctx().animate_value_with_time(id, cell.left() - rect.left(), time) + rect.left();
        let width = ui.ctx().animate_value_with_time(id.with("w"), cell.width(), time);
        let mark = Rect::from_min_size(pos2(left, cell.top()), vec2(width, cell.height()));
        ui.painter().rect_filled(mark, CornerRadius::same(3), t.pressed);
    }
    for (i, (cell, r, icon, name)) in cells.into_iter().enumerate() {
        let on = items[i].0 == *value;
        let h = fade(ui, r.id.with("hover"), r.hovered());
        let color = if on { t.text } else { theme::mix(t.dim, t.text, h * 0.8) };
        focus_ring(ui, &r, cell, CornerRadius::same(3));
        match icon {
            Some(icon) => {
                icon_at(ui.painter(), icon, Rect::from_center_size(cell.center(), vec2(16.0, 16.0)), color);
                tip(r, name, "", "");
            }
            None => drop(text_in(ui.painter(), cell, name, font.clone(), color, Align::Center)),
        }
    }
    out
}

/// Tabs within a panel, for parts of it like Video and Sound in the inspector. The active one is underlined.
pub fn tabs<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) -> Response {
    let t = theme(ui);
    let (rect, mut out) = ui.allocate_exact_size(vec2(ui.available_width(), t.head), Sense::hover());
    let p = ui.painter().clone();
    p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.line_soft));
    let mut x = rect.left() + 4.0;
    for (v, name) in items {
        let w = text_width(&p, name, theme::bold(12.5)) + 16.0;
        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
        x += w + 2.0;
        let r = ui.interact(cell, out.id.with(name), Sense::click());
        if r.clicked() && *value != *v {
            *value = v.clone();
            out.mark_changed();
        }
        let on = *value == *v;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, ui.is_enabled(), on, *name));
        let h = fade(ui, r.id.with("hover"), r.hovered());
        let (font, color) = if on {
            (theme::bold(12.5), t.text)
        } else {
            (theme::body(), theme::mix(t.dim, t.text, h * 0.8))
        };
        text_in(&p, cell, *name, font, color, Align::Center);
        let f = fade(ui, r.id.with("on"), on);
        if f > 0.0 {
            let line =
                Rect::from_center_size(pos2(cell.center().x, cell.bottom() - 1.0), vec2((w - 14.0) * f, 2.0));
            p.rect_filled(line, 1.0, t.accent);
        }
        focus_ring(ui, &r, cell.shrink(3.0), theme::RADIUS);
    }
    out
}

/// A button that opens a list to choose from; long lists can be searched by typing.
#[must_use = "it only appears with show()"]
pub struct Combo<'a> {
    current: &'a str,
    name: &'a str,
    width: Option<f32>,
    search: Option<&'a str>,
}

#[derive(Clone, Default)]
struct ComboState {
    filter: String,
    /// Place of the highlighted row among those that match.
    at: usize,
    top: f32,
    fresh: bool,
}

impl<'a> Combo<'a> {
    /// `current`: the text on the button.
    pub fn new(current: &'a str) -> Combo<'a> {
        Combo { current, name: "", width: None, search: None }
    }
    /// What a screen reader calls it.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }
    /// Width of the button; without it, it takes what is there, at most 220.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// A field to search in, with this hint. Lists of more than 14 get one anyway.
    pub fn search(mut self, hint: &'a str) -> Self {
        self.search = Some(hint);
        self
    }
    /// Shows it; `text` names item i of n. The number of the item somebody picked.
    pub fn show(
        self,
        ui: &mut Ui,
        selected: Option<usize>,
        n: usize,
        text: impl Fn(usize) -> String,
    ) -> Option<usize> {
        self.show_with(ui, selected, n, &text, |ui, i, rect| {
            let t = theme(ui);
            text_in(ui.painter(), rect, text(i), theme::body(), t.text, Align::Min);
        })
    }
    /// show() with rows drawn by yourself, like fonts in their own face; `text` is still used for searching.
    pub fn show_with(
        self,
        ui: &mut Ui,
        selected: Option<usize>,
        n: usize,
        text: impl Fn(usize) -> String,
        mut paint: impl FnMut(&mut Ui, usize, Rect),
    ) -> Option<usize> {
        let t = theme(ui);
        let width = self.width.unwrap_or_else(|| ui.available_width().min(220.0)).max(40.0);
        let (rect, r) = ui.allocate_exact_size(vec2(width, t.row), Sense::click());
        let name = name_of(ui, self.name);
        r.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), &name);
            info.current_text_value = Some(self.current.to_owned());
            info
        });
        let id = Popup::default_response_id(&r);
        let open = Popup::is_id_open(ui.ctx(), id);
        let fill = if open { t.pressed } else { react(ui, &r, t.control, t.hover, t.pressed) };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
        focus_ring(ui, &r, rect, theme::RADIUS);
        let (arrow, rest) = cut_right(rect, 22.0);
        icon_at(ui.painter(), Icon::ChevronDown, arrow.shrink2(vec2(5.0, 0.0)), t.dim);
        let label = rest.with_min_x(rest.left() + 9.0);
        if text_in(ui.painter(), label, self.current, theme::body(), t.text, Align::Min) && !open {
            tip(r.clone(), self.current, "", "");
        }

        let state_id = id.with("state");
        if r.clicked() && !open {
            let row = selected.unwrap_or(0);
            let state = ComboState {
                at: row,
                top: (row as f32 - 5.0).max(0.0) * t.row,
                fresh: true,
                ..Default::default()
            };
            ui.data_mut(|d| d.insert_temp(state_id, state));
        }
        let mut picked = None;
        let popup = Popup::from_toggle_button_response(&r)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .frame(theme::popup_frame(&t).inner_margin(egui::Margin::same(4)));
        popup.show(|ui| {
            let mut s: ComboState = ui.data(|d| d.get_temp(state_id)).unwrap_or_default();
            let widest = (0..n.min(300))
                .map(|i| text_width(ui.painter(), &text(i), theme::body()))
                .fold(0.0, f32::max);
            let w = (widest + 46.0).clamp(width - 8.0, 420.0);
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.search.is_some() || n > 14 {
                let old = s.filter.clone();
                let field = search_field(ui, &mut s.filter, self.search.unwrap_or("Search"));
                if s.fresh {
                    field.request_focus();
                }
                if s.filter != old {
                    (s.at, s.top) = (0, 0.0);
                }
                ui.add_space(4.0);
            }
            let words: Vec<String> = s.filter.to_lowercase().split_whitespace().map(str::to_owned).collect();
            let rows: Vec<usize> = (0..n)
                .filter(|i| {
                    let name = if words.is_empty() { String::new() } else { text(*i).to_lowercase() };
                    words.iter().all(|w| name.contains(w))
                })
                .collect();
            let (up, down, enter) = ui.input_mut(|i| {
                let up = i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp);
                let down = i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown);
                (up, down, i.consume_key(Modifiers::NONE, Key::Enter))
            });
            let view = (rows.len() as f32 * t.row).min(t.row * 13.0);
            let moved = up + down > 0;
            s.at = (s.at + down).saturating_sub(up).min(rows.len().saturating_sub(1));
            if moved {
                let y = s.at as f32 * t.row;
                s.top = s.top.clamp((y + t.row - view).max(0.0), y);
            }
            if rows.is_empty() {
                let (rect, _) = ui.allocate_exact_size(vec2(w, t.row * 1.5), Sense::hover());
                text_in(ui.painter(), rect, "Nothing found", theme::body(), t.faint, Align::Center);
            }
            let mut area = ScrollArea::vertical().max_height(view).auto_shrink([false, true]);
            if s.fresh || moved {
                area = area.vertical_scroll_offset(s.top);
            }
            let out = area.show_rows(ui, t.row, rows.len(), |ui, range| {
                for k in range {
                    let i = rows[k];
                    let (rect, r) = ui.allocate_exact_size(vec2(w, t.row), Sense::click());
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::ListBoxOption,
                            true,
                            selected == Some(i),
                            text(i),
                        )
                    });
                    if r.hovered() && ui.input(|i| i.pointer.is_moving()) {
                        s.at = k;
                    }
                    if k == s.at {
                        ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
                    }
                    let (mark, body) = cut_left(rect, 24.0);
                    if selected == Some(i) {
                        icon_at(ui.painter(), Icon::Check, mark.shrink2(vec2(5.0, 0.0)), t.accent);
                    }
                    paint(ui, i, body.with_max_x(body.right() - 8.0));
                    if r.clicked() {
                        picked = Some(i);
                    }
                }
            });
            (s.top, s.fresh) = (out.state.clamped_offset().y, false);
            if enter && let Some(i) = rows.get(s.at) {
                picked = Some(*i);
            }
            ui.data_mut(|d| d.insert_temp(state_id, s));
            if picked.is_some() {
                ui.close();
            }
        });
        picked
    }
}

/// A combo for a fixed list of values: `combo(ui, &mut settings.look.theme, Variant::ALL).changed()`.
pub fn combo<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) -> Response {
    let selected = items.iter().position(|i| i.0 == *value);
    let current = selected.map_or("", |i| items[i].1);
    let before = ui.cursor();
    let mut changed = false;
    let r = ui.scope(|ui| {
        if let Some(i) = Combo::new(current).show(ui, selected, items.len(), |i| items[i].1.into()) {
            changed = selected != Some(i);
            *value = items[i].0.clone();
        }
    });
    let _ = before;
    let mut r = r.response;
    if changed {
        r.mark_changed();
    }
    r
}
