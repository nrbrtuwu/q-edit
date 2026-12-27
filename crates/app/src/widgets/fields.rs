//! Numbers: fields to drag and type in, sliders, a dial.
use super::*;
use egui::text::CCursorRange;
use egui::{CursorIcon, Key, TextEdit};
use qedit_core::{Meta, Unit};
use std::f64::consts::TAU;

/// The range and look of a number that isn't in the tables of `qedit_core`: `Meta { unit: Unit::Px,
/// ..number(0.0, 0.0, 100.0) }`. Steps of 1, no decimals.
pub const fn number(default: f64, min: f64, max: f64) -> Meta {
    Meta {
        name: "",
        unit: Unit::None,
        default,
        min,
        max,
        soft_min: min,
        soft_max: max,
        step: 1.0,
        decimals: 0,
    }
}

/// How a unit is written after a number.
pub fn unit_text(u: Unit) -> &'static str {
    match u {
        Unit::None | Unit::Switch => "",
        Unit::Px => "px",
        Unit::Percent => "%",
        Unit::Degrees => "°",
        Unit::Decibel => "dB",
        Unit::Times => "x",
        Unit::Stops => "EV",
        Unit::Semitones => "st",
        Unit::Seconds => "s",
    }
}

/// "1920", "-0.5": without needless signs like "-0".
pub fn number_text(v: f64, m: &Meta) -> String {
    let s = format!("{v:.*}", m.decimals);
    if s.trim_start_matches('-').bytes().all(|b| matches!(b, b'0' | b'.')) { s.replace('-', "") } else { s }
}

/// Works out what people type into a number field: "1920/2", "(3+4)*2", "12,5 %". None = it isn't a number.
pub fn calculate(text: &str) -> Option<f64> {
    struct Reader<'a>(&'a [u8]);
    impl Reader<'_> {
        fn peek(&mut self) -> u8 {
            self.0 = self.0.trim_ascii_start();
            self.0.first().copied().unwrap_or(0)
        }
        fn eat(&mut self, c: u8) -> bool {
            let yes = self.peek() == c;
            if yes {
                self.0 = &self.0[1..];
            }
            yes
        }
        fn sum(&mut self) -> Option<f64> {
            let mut v = self.product()?;
            loop {
                if self.eat(b'+') {
                    v += self.product()?;
                } else if self.eat(b'-') {
                    v -= self.product()?;
                } else {
                    return Some(v);
                }
            }
        }
        fn product(&mut self) -> Option<f64> {
            let mut v = self.value()?;
            loop {
                if self.eat(b'*') {
                    v *= self.value()?;
                } else if self.eat(b'/') {
                    v /= self.value()?;
                } else {
                    return Some(v);
                }
            }
        }
        fn value(&mut self) -> Option<f64> {
            if self.eat(b'-') {
                return Some(-self.value()?);
            }
            if self.eat(b'+') {
                return self.value();
            }
            if self.eat(b'(') {
                let v = self.sum()?;
                return self.eat(b')').then_some(v);
            }
            self.peek();
            let n = self.0.iter().take_while(|b| b.is_ascii_digit() || **b == b'.').count();
            let v = std::str::from_utf8(&self.0[..n]).ok()?.parse().ok()?;
            self.0 = &self.0[n..];
            Some(v)
        }
    }
    let text = text.trim().replace(',', ".").replace('−', "-");
    let text = text.trim_end_matches(|c: char| c.is_alphabetic() || matches!(c, '%' | '°' | ' '));
    let mut r = Reader(text.as_bytes());
    let v = r.sum()?;
    (r.peek() == 0 && v.is_finite()).then_some(v)
}

fn round_to(v: f64, step: f64) -> f64 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

/// Joins nudges by wheel or keys that follow each other closely into one edit: (started, ended).
fn nudges(ui: &Ui, id: Id, nudged: bool) -> (bool, bool) {
    const PAUSE: f64 = 0.6;
    let (id, now) = (id.with("nudge"), ui.input(|i| i.time));
    let until: Option<f64> = ui.data(|d| d.get_temp(id));
    if nudged {
        ui.data_mut(|d| d.insert_temp(id, now + PAUSE));
        ui.ctx().request_repaint_after_secs(PAUSE as f32 + 0.02);
        return (until.is_none(), false);
    }
    let over = until.is_some_and(|u| now >= u);
    if over {
        ui.data_mut(|d| d.remove_temp::<f64>(id));
    }
    (false, over)
}

#[derive(Clone)]
struct Typing {
    text: String,
    since: f64,
    fresh: bool,
}

/// A number to drag sideways (Shift: finer, Ctrl: coarser), to click and type in (with simple maths) or to turn with
/// the wheel while typing; a double-click resets it.
#[must_use = "it only appears with show()"]
pub struct NumberField<'a> {
    value: &'a mut f64,
    meta: Meta,
    width: f32,
    mixed: bool,
    name: &'a str,
    unit: &'a str,
}

impl<'a> NumberField<'a> {
    pub fn new(value: &'a mut f64, meta: &Meta) -> NumberField<'a> {
        NumberField {
            value,
            meta: *meta,
            width: 68.0,
            mixed: false,
            name: meta.name,
            unit: unit_text(meta.unit),
        }
    }
    /// A unit that isn't in the tables.
    pub fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// Several things with different values: shows a dash until it is changed.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }
    /// What a screen reader calls it; the name from the table otherwise.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Edit {
        let (t, m) = (theme(ui), self.meta);
        let (rect, mut r) = ui.allocate_exact_size(vec2(self.width, t.row), Sense::click_and_drag());
        let (typing_id, from_id) = (r.id.with("typing"), r.id.with("from"));
        let mut typing: Option<Typing> = ui.data(|d| d.get_temp(typing_id));
        let before = *self.value;
        let (started, ended);
        let tabbed_in = r.gained_focus() && !r.is_pointer_button_down_on();
        let now = ui.input(|i| i.time);
        if typing.is_none() && ui.is_enabled() && (r.clicked() || tabbed_in) {
            typing = Some(Typing { text: number_text(before, &m), since: now, fresh: true });
        }
        if let Some(mut state) = typing.take() {
            let edit_id = r.id.with("edit");
            if state.fresh {
                let mut cursor = TextEdit::load_state(ui.ctx(), edit_id).unwrap_or_default();
                cursor.cursor.set_char_range(Some(CCursorRange::select_all_str(&state.text)));
                cursor.store(ui.ctx(), edit_id);
                ui.memory_mut(|mem| mem.request_focus(edit_id));
            }
            well(ui, rect, &r, &t, true);
            let up = ui.input_mut(|i| i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowUp)) as f64;
            let down =
                ui.input_mut(|i| i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowDown)) as f64;
            let wheel = if r.contains_pointer() { wheel_steps(ui, r.id) } else { 0.0 };
            let turned = up - down + wheel;
            if turned != 0.0 {
                let from = calculate(&state.text).unwrap_or(before);
                *self.value = round_to(
                    from + turned * m.step * speed(ui),
                    m.step.min(10f64.powi(-(m.decimals as i32))),
                )
                .clamp(m.min, m.max);
                state.text = number_text(*self.value, &m);
            }
            let inner = rect.shrink2(vec2(6.0, 0.0));
            let edit = TextEdit::singleline(&mut state.text)
                .id(edit_id)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(theme::body())
                .text_color(t.text)
                .align(egui::Align2::RIGHT_CENTER)
                .desired_width(inner.width());
            let e = ui.place(inner, edit);
            let (cancel, twice) = ui.input(|i| {
                let twice = i.pointer.button_double_clicked(egui::PointerButton::Primary);
                (i.key_pressed(Key::Escape), twice && now - state.since < 0.5)
            });
            let done = !state.fresh && !e.has_focus();
            if twice && rect.contains(ui.input(|i| i.pointer.interact_pos()).unwrap_or_default()) {
                *self.value = m.default;
                (started, ended) = (true, true);
                ui.memory_mut(|mem| mem.surrender_focus(edit_id));
            } else if done {
                if !cancel && let Some(v) = calculate(&state.text) {
                    // what was typed counts exactly, also between the steps
                    if number_text(v, &m) != number_text(before, &m) || self.mixed {
                        *self.value = v.clamp(m.min, m.max);
                    }
                }
                (started, ended) = (true, true);
            } else {
                let (s, e) = nudges(ui, r.id, turned != 0.0);
                (started, ended) = (s, e);
                typing = Some(Typing { fresh: false, ..state });
            }
        } else {
            started = r.drag_started();
            if started {
                ui.data_mut(|d| d.insert_temp(from_id, before));
            }
            if r.dragged() {
                let raw: f64 = ui.data(|d| d.get_temp(from_id)).unwrap_or(before);
                let raw = (raw + r.drag_delta().x as f64 * m.step * speed(ui)).clamp(m.min, m.max);
                ui.data_mut(|d| d.insert_temp(from_id, raw));
                let fine = ui.input(|i| i.modifiers.shift);
                let step = if fine { 10f64.powi(-(m.decimals as i32)) } else { m.step };
                *self.value = round_to(raw, step).clamp(m.min, m.max);
            }
            ended = r.drag_stopped();
            r = r.on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
            if r.hovered() {
                hint(
                    ui.ctx(),
                    "Drag sideways to change it. Shift: finer, Ctrl: coarser. Click to type, double-click to reset.",
                );
            }
            well(ui, rect, &r, &t, r.dragged());
            focus_ring(ui, &r, rect, theme::RADIUS);
            let inner = rect.shrink2(vec2(7.0, 0.0));
            let p = ui.painter();
            if self.mixed && !r.dragged() {
                text_in(p, inner, "–", theme::body(), t.dim, Align::Max);
            } else {
                let unit = self.unit;
                let shown = number_text(*self.value, &m);
                let changed = shown != number_text(m.default, &m);
                let gap = if matches!(m.unit, Unit::Percent | Unit::Degrees) { 1.0 } else { 3.0 };
                let w = if unit.is_empty() { 0.0 } else { text_width(p, unit, theme::small()) + gap };
                text_in(p, inner, unit, theme::small(), t.faint, Align::Max);
                let left = Rect::from_min_max(inner.min, pos2(inner.right() - w, inner.bottom()));
                let color = if changed { t.text } else { theme::mix(t.dim, t.text, 0.25) };
                text_in(p, left, shown, theme::body(), color, Align::Max);
            }
        }
        ui.data_mut(|d| match typing {
            Some(s) => {
                d.insert_temp(typing_id, s);
            }
            None => d.remove::<Typing>(typing_id),
        });
        let enabled = ui.is_enabled();
        let name = name_of(ui, self.name);
        r.widget_info(|| egui::WidgetInfo::slider(enabled, *self.value, &name));
        let changed = *self.value != before;
        if changed {
            r.mark_changed();
        }
        Edit { response: r, started: started && (changed || !ended), changed, ended }
    }
}

/// 0.1 with Shift, 10 with Ctrl.
fn speed(ui: &Ui) -> f64 {
    ui.input(|i| {
        if i.modifiers.shift {
            0.1
        } else if i.modifiers.command {
            10.0
        } else {
            1.0
        }
    })
}

/// Whole steps of the wheel over a control, which then doesn't scroll the panel.
fn wheel_steps(ui: &Ui, id: Id) -> f64 {
    let id = id.with("wheel");
    let moved = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
    let sum = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + moved;
    let steps = (sum / 40.0).trunc();
    ui.data_mut(|d| d.insert_temp(id, sum - steps * 40.0));
    steps as f64
}

/// Just the bar of a slider. It is filled from the default to the value and sticks a little to the default.
pub fn slider_bar(ui: &mut Ui, value: &mut f64, m: &Meta, width: f32) -> Edit {
    let t = theme(ui);
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, t.row), Sense::drag());
    let rail = rect.shrink2(vec2(6.0, 0.0));
    let before = *value;
    r.widget_info(|| egui::WidgetInfo::slider(true, before, "Slider"));
    let span = m.soft_max - m.soft_min;
    let x_of = |v: f64| rail.left() + (((v - m.soft_min) / span).clamp(0.0, 1.0) as f32) * rail.width();
    let (shift, twice) =
        ui.input(|i| (i.modifiers.shift, i.pointer.button_double_clicked(egui::PointerButton::Primary)));
    if r.dragged()
        && let Some(p) = r.interact_pointer_pos()
    {
        if shift {
            let raw: f64 = ui.data(|d| d.get_temp(r.id)).unwrap_or(before);
            let raw = raw + r.drag_delta().x as f64 / rail.width() as f64 * span * 0.1;
            ui.data_mut(|d| d.insert_temp(r.id, raw));
            *value = round_to(raw, 10f64.powi(-(m.decimals as i32))).clamp(m.soft_min, m.soft_max);
        } else {
            let v = m.soft_min + ((p.x - rail.left()) / rail.width()).clamp(0.0, 1.0) as f64 * span;
            let sticks = (p.x - x_of(m.default)).abs() < 5.0;
            *value = if sticks { m.default } else { round_to(v, m.step).clamp(m.soft_min, m.soft_max) };
            ui.data_mut(|d| d.insert_temp(r.id, *value));
        }
    }
    if twice && r.contains_pointer() {
        *value = m.default;
    }
    let mut keyed = false;
    if r.has_focus() {
        let filter = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
        ui.memory_mut(|mem| mem.set_focus_lock_filter(r.id, filter));
        let steps = ui.input_mut(|i| {
            i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowRight) as f64
                - i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowLeft) as f64
        });
        keyed = steps != 0.0;
        *value = (*value + steps * m.step).clamp(m.min, m.max);
    }
    let (key_start, key_end) = nudges(ui, r.id, keyed);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (y, hot) = (rect.center().y, fade(ui, r.id.with("hover"), r.hovered() || r.dragged()));
        let bar = |a: f32, b: f32| Rect::from_min_max(pos2(a.min(b), y - 1.5), pos2(a.max(b), y + 1.5));
        p.rect_filled(bar(rail.left(), rail.right()), 1.5, theme::mix(t.pressed, t.faint, hot * 0.25));
        let (x, home) = (x_of(*value), x_of(m.default));
        p.rect_filled(bar(home, x), 1.5, t.accent);
        if m.default > m.soft_min && m.default < m.soft_max {
            p.vline(home, y - 5.0..=y - 3.0, Stroke::new(1.0, t.faint));
        }
        let knob = theme::mix(theme::mix(t.dim, t.text, 0.5), Color32::WHITE, hot);
        p.circle(pos2(x, y), 5.0 + hot, knob, Stroke::new(2.0, t.panel));
        focus_ring(ui, &r, rect.shrink2(vec2(0.0, 3.0)), theme::RADIUS);
    }
    let enabled = ui.is_enabled();
    let name = name_of(ui, m.name);
    r.widget_info(|| egui::WidgetInfo::slider(enabled, *value, &name));
    let changed = *value != before;
    if changed {
        r.mark_changed();
    }
    let (started, ended) = (r.drag_started() || key_start, r.drag_stopped() || key_end || (twice && changed));
    Edit { started, changed, ended, response: r }
}

/// Slider and number for one value, as wide as there is room: the usual control of the inspector. The slider covers
/// the soft range, typing the whole one.
pub fn slider(ui: &mut Ui, value: &mut f64, meta: &Meta) -> Edit {
    slider_mixed(ui, value, meta, false)
}

/// slider() for several things at once whose values may differ.
pub fn slider_mixed(ui: &mut Ui, value: &mut f64, meta: &Meta, mixed: bool) -> Edit {
    const NUMBER: f32 = 66.0;
    let room = ui.available_width() - NUMBER - ui.spacing().item_spacing.x;
    if room < 40.0 {
        let w = ui.available_width().min(NUMBER);
        return NumberField::new(value, meta).width(w).mixed(mixed).show(ui);
    }
    let bar = slider_bar(ui, value, meta, room);
    let field = NumberField::new(value, meta).width(NUMBER).mixed(mixed && !bar.changed).show(ui);
    bar.or(field)
}

/// A round dial for an angle in degrees; it can be turned any number of times.
pub fn dial(ui: &mut Ui, degrees: &mut f64, size: f32) -> Edit {
    let t = theme(ui);
    let (rect, mut r) = ui.allocate_exact_size(vec2(size, size), Sense::drag());
    let (c, before) = (rect.center(), *degrees);
    if r.dragged()
        && let Some(p) = r.interact_pointer_pos()
        && (p - c).length() > 2.0
    {
        let now = (p - c).angle() as f64;
        let last = (p - r.drag_delta() - c).angle() as f64;
        let turn = if r.drag_started() { 0.0 } else { (now - last + TAU * 1.5).rem_euclid(TAU) - TAU / 2.0 };
        let raw: f64 =
            if r.drag_started() { before } else { ui.data(|d| d.get_temp(r.id)).unwrap_or(before) };
        let raw = raw + turn.to_degrees();
        ui.data_mut(|d| d.insert_temp(r.id, raw));
        let near = round_to(raw, 45.0);
        let free = ui.input(|i| i.modifiers.shift);
        *degrees = if !free && (raw - near).abs() < 3.0 { near } else { round_to(raw, 0.1) };
    }
    let twice =
        r.contains_pointer() && ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
    if twice {
        *degrees = 0.0;
    }
    let hot = fade(ui, r.id.with("hover"), r.hovered() || r.dragged());
    let radius = size / 2.0 - 1.0;
    ui.painter().circle(c, radius, t.input, Stroke::new(1.0, theme::mix(t.line, t.faint, hot)));
    let dir = egui::Vec2::angled((*degrees - 90.0).to_radians() as f32);
    let color = if *degrees == 0.0 { t.dim } else { t.accent };
    ui.painter().line_segment([c + dir * radius * 0.3, c + dir * (radius - 3.0)], Stroke::new(2.0, color));
    r.widget_info(|| egui::WidgetInfo::slider(true, *degrees, "Angle"));
    let changed = *degrees != before;
    if changed {
        r.mark_changed();
    }
    let (started, ended) = (r.drag_started(), r.drag_stopped() || (twice && changed));
    Edit { started, changed, ended, response: r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_fields_calculate() {
        for (text, v) in [
            ("1920/2", 960.0),
            (" 12,5 % ", 12.5),
            ("-3.5dB", -3.5),
            ("2*(3+4)-1", 13.0),
            ("--5", 5.0),
            ("10 - 4 - 3", 3.0),
            ("90°", 90.0),
            (".5", 0.5),
            ("−8 px", -8.0),
        ] {
            assert_eq!(calculate(text), Some(v), "{text}");
        }
        for text in ["", "abc", "1/0", "2+", "(1", "1 2", "1..2", "*3"] {
            assert_eq!(calculate(text), None, "{text}");
        }
    }

    #[test]
    fn numbers_are_written_plainly() {
        let m = Meta { decimals: 1, ..number(0.0, -10.0, 10.0) };
        assert_eq!(number_text(-0.04, &m), "0.0");
        assert_eq!(number_text(-0.06, &m), "-0.1");
        assert_eq!(number_text(1920.0, &number(0.0, 0.0, 1.0)), "1920");
    }
}
