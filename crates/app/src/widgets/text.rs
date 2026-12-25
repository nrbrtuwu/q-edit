//! Fields to type text in.
use super::*;
use egui::text::CCursorRange;
use egui::{Key, TextEdit};

/// One line of text; `hint` is shown while it is empty. `lost_focus()` of the response = done typing.
pub fn text_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let w = ui.available_width();
    field(ui, text, hint, w, None).0
}

/// text_field() of a certain width.
pub fn text_field_sized(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    field(ui, text, hint, width, None).0
}

/// A field to search in, with a button that empties it; Esc does so too.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let w = ui.available_width();
    let (mut r, rect) = field(ui, text, hint, w, Some(Icon::Search));
    if !text.is_empty() {
        let t = theme(ui);
        let at = cut_right(rect, 22.0).0;
        let x = ui.interact(at, r.id.with("clear"), Sense::click());
        let color = if x.hovered() { t.text } else { t.dim };
        icon_at(ui.painter(), Icon::Close, Rect::from_center_size(at.center(), vec2(12.0, 12.0)), color);
        x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear"));
        let esc = r.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        if x.clicked() || esc {
            text.clear();
            r.mark_changed();
        }
    }
    r
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32, icon: Option<Icon>) -> (Response, Rect) {
    let t = theme(ui);
    let (rect, back) = ui.allocate_exact_size(vec2(width, t.row), Sense::click());
    let id = back.id.with("text");
    let focused = ui.memory(|m| m.has_focus(id));
    well(ui, rect, &back, &t, focused);
    let mut inner = rect.shrink2(vec2(8.0, 0.0));
    if let Some(i) = icon {
        let at = Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), vec2(14.0, 14.0));
        icon_at(ui.painter(), i, at, t.dim);
        inner = Rect::from_min_max(
            pos2(rect.left() + 25.0, rect.top()),
            pos2(rect.right() - 22.0, rect.bottom()),
        );
    }
    let edit = TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(theme::body())
        .text_color(t.text)
        .hint_text(egui::RichText::new(hint).color(t.faint).font(theme::body()))
        .align(egui::Align2::LEFT_CENTER)
        .desired_width(inner.width());
    let r = ui.place(inner, edit);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), hint));
    if back.clicked() {
        r.request_focus();
    }
    (r.on_hover_cursor(egui::CursorIcon::Text), rect)
}

/// Several lines of text, as high as `rows` lines or more if needed.
pub fn text_area(ui: &mut Ui, text: &mut String, hint: &str, rows: usize) -> Response {
    let t = theme(ui);
    let id = ui.next_auto_id().with("area");
    let focused = ui.memory(|m| m.has_focus(id));
    let line = Stroke::new(1.0, if focused { t.accent } else { t.line });
    let frame = egui::Frame::new()
        .fill(t.input)
        .stroke(line)
        .corner_radius(theme::RADIUS)
        .inner_margin(egui::Margin::symmetric(8, 5));
    let edit = TextEdit::multiline(text)
        .id(id)
        .frame(frame)
        .font(theme::body())
        .text_color(t.text)
        .hint_text(egui::RichText::new(hint).color(t.faint).font(theme::body()))
        .desired_rows(rows)
        .desired_width(f32::INFINITY);
    ui.add(edit)
}

/// A name that becomes a text field on a double-click, or when `start` is true (for a Rename command). The new name
/// once it is typed. `rect` is where the name stands.
pub fn rename(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    name: &str,
    font: FontId,
    color: Color32,
    start: bool,
) -> Option<String> {
    let id = id.with("rename");
    let mut typed: Option<String> = ui.data(|d| d.get_temp(id));
    let edit_id = id.with("edit");
    if typed.is_none() {
        let double = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
        if start || (double && ui.rect_contains_pointer(rect)) {
            let mut state = TextEdit::load_state(ui.ctx(), edit_id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::select_all_str(name)));
            state.store(ui.ctx(), edit_id);
            ui.memory_mut(|m| m.request_focus(edit_id));
            typed = Some(name.to_owned());
        } else {
            text_in(ui.painter(), rect, name, font, color, Align::Min);
            return None;
        }
    }
    let mut text = typed.unwrap_or_default();
    let t = theme(ui);
    let back = Rect::from_center_size(rect.center(), vec2(rect.width() + 8.0, rect.height().min(t.row)));
    ui.painter().rect(back, theme::RADIUS, t.input, Stroke::new(1.0, t.accent), StrokeKind::Inside);
    let edit = TextEdit::singleline(&mut text)
        .id(edit_id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(font)
        .text_color(t.text)
        .align(egui::Align2::LEFT_CENTER)
        .desired_width(rect.width());
    let r = ui.place(rect, edit);
    if r.lost_focus()
        || !(r.has_focus() || r.gained_focus() || start) && ui.memory(|m| m.focused() != Some(edit_id))
    {
        ui.data_mut(|d| d.remove_temp::<String>(id));
        let cancel = ui.input(|i| i.key_pressed(Key::Escape));
        let new = text.trim();
        return (!cancel && !new.is_empty() && new != name).then(|| new.to_owned());
    }
    ui.data_mut(|d| d.insert_temp(id, text));
    None
}
