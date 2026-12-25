//! Lists and grids of tiles in which several things can be selected, with mouse and keyboard.
use super::*;
use egui::{EventFilter, Key, Modifiers, ScrollArea};

/// A selection that knows in which order things were picked; the last one leads (its values are shown when several
/// are selected).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picked<T> {
    items: Vec<T>,
    /// Where a range selected with Shift starts.
    anchor: Option<T>,
}

impl<T: Copy + PartialEq> Picked<T> {
    pub fn new() -> Picked<T> {
        Picked { items: vec![], anchor: None }
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = T> + ExactSizeIterator + '_ {
        self.items.iter().copied()
    }
    pub fn as_slice(&self) -> &[T] {
        &self.items
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn contains(&self, x: T) -> bool {
        self.items.contains(&x)
    }
    /// The one picked last.
    pub fn lead(&self) -> Option<T> {
        self.items.last().copied()
    }
    /// Only this one.
    pub fn only(&mut self, x: T) {
        self.items = vec![x];
        self.anchor = Some(x);
    }
    pub fn set(&mut self, all: impl IntoIterator<Item = T>) {
        self.items.clear();
        self.extend(all);
        self.anchor = self.lead();
    }
    /// Adds things; those already in keep their place.
    pub fn extend(&mut self, more: impl IntoIterator<Item = T>) {
        for x in more {
            if !self.contains(x) {
                self.items.push(x);
            }
        }
    }
    pub fn add(&mut self, x: T) {
        self.remove(x);
        self.items.push(x);
        self.anchor = Some(x);
    }
    pub fn remove(&mut self, x: T) {
        self.items.retain(|y| *y != x);
    }
    pub fn toggle(&mut self, x: T) {
        if self.contains(x) {
            self.remove(x)
        } else {
            self.add(x)
        }
        self.anchor = Some(x);
    }
    pub fn clear(&mut self) {
        self.items.clear();
        self.anchor = None;
    }
    /// Drops what doesn't exist any more.
    pub fn retain(&mut self, keep: impl Fn(T) -> bool) {
        self.items.retain(|x| keep(*x));
    }
    /// From the anchor to x in the order of `all`.
    fn range(&mut self, all: &[T], x: T) {
        let find = |x: T| all.iter().position(|y| *y == x);
        let to = find(x).unwrap_or(0);
        let from = self.anchor.and_then(find).unwrap_or(to);
        let mut part = all[from.min(to)..=from.max(to)].to_vec();
        if from > to {
            part.reverse();
        }
        self.items = part;
    }
}

/// One row or tile while it is drawn.
pub struct Item {
    pub rect: Rect,
    pub selected: bool,
    /// For a context menu (`commands::context`), for dragging (`drag::source`).
    pub response: Response,
}

/// What happened in a list.
#[derive(Default)]
pub struct ListOut {
    /// The selection is another one.
    pub changed: bool,
    /// This one was double-clicked, or Enter was pressed on it.
    pub open: Option<usize>,
    /// F2 on this one.
    pub rename: Option<usize>,
}

/// A list of rows with the given height. `ids` says what is in it, `picked` what is selected, `draw` paints row i.
///
/// Click, Ctrl+click, Shift+click, arrows, Home, End, Ctrl+A, Enter and F2 work by themselves. If `draw` needs the whole
/// `App`, take the selection out for as long: `let mut sel = std::mem::take(&mut app.sel.media);`.
pub fn list<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    ids: &[T],
    height: f32,
    picked: &mut Picked<T>,
    draw: impl FnMut(&mut Ui, usize, &Item),
) -> ListOut {
    grid(ui, id, ids, vec2(f32::INFINITY, height), 0.0, picked, draw)
}

/// Tiles of this size (they get a little wider to fill the row), as many side by side as fit. Otherwise like list().
pub fn tiles<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    ids: &[T],
    size: egui::Vec2,
    picked: &mut Picked<T>,
    draw: impl FnMut(&mut Ui, usize, &Item),
) -> ListOut {
    grid(ui, id, ids, size, 6.0, picked, draw)
}

fn grid<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    ids: &[T],
    size: egui::Vec2,
    gap: f32,
    picked: &mut Picked<T>,
    mut draw: impl FnMut(&mut Ui, usize, &Item),
) -> ListOut {
    let t = theme(ui);
    let mut out = ListOut::default();
    let me = ui.scope_id().with(id);
    let room = ui.available_rect_before_wrap();
    let as_list = size.x.is_infinite();
    let inner = room.width() - if as_list { 0.0 } else { 2.0 * gap + 4.0 };
    let cols = if as_list { 1 } else { ((inner + gap) / (size.x + gap)).floor().max(1.0) as usize };
    let cell = vec2((inner + gap) / cols as f32 - gap, size.y);
    let step = cell.y + gap;
    let rows = ids.len().div_ceil(cols);

    // the empty part below: click = nothing selected
    let back = ui.interact(room, me, Sense::click());
    let focused = ui.memory(|m| m.has_focus(me));
    if back.clicked_by(egui::PointerButton::Primary) {
        ui.memory_mut(|m| m.request_focus(me));
        if !picked.is_empty() && !ui.input(|i| i.modifiers.command || i.modifiers.shift) {
            picked.clear();
            out.changed = true;
        }
    }
    let mut show = None;
    if focused {
        let filter = EventFilter { vertical_arrows: true, horizontal_arrows: cols > 1, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(me, filter));
        crate::commands::pass_keys(ui.ctx(), me);
        let lead = picked.lead().and_then(|x| ids.iter().position(|y| *y == x));
        let page = ((room.height() / step) as usize).max(1) * cols;
        let mut to = None;
        ui.input_mut(|i| {
            let mut key = |k: Key, by: isize| {
                for m in [Modifiers::NONE, Modifiers::SHIFT] {
                    for _ in 0..i.count_and_consume_key(m, k) {
                        let from = to.map(|t: (usize, bool)| t.0).or(lead);
                        let last = ids.len() as isize - 1;
                        let n = from.map_or(if by < 0 { last } else { 0 }, |f| f as isize + by);
                        to = Some((n.clamp(0, last.max(0)) as usize, m == Modifiers::SHIFT));
                    }
                }
            };
            key(Key::ArrowUp, -(cols as isize));
            key(Key::ArrowDown, cols as isize);
            if cols > 1 {
                key(Key::ArrowLeft, -1);
                key(Key::ArrowRight, 1);
            }
            key(Key::PageUp, -(page as isize));
            key(Key::PageDown, page as isize);
            key(Key::Home, -(ids.len() as isize));
            key(Key::End, ids.len() as isize);
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                picked.set(ids.iter().copied());
                out.changed = true;
            }
            if lead.is_some() {
                out.open = lead.filter(|_| i.consume_key(Modifiers::NONE, Key::Enter));
                out.rename = lead.filter(|_| i.consume_key(Modifiers::NONE, Key::F2));
            }
        });
        if let Some((i, more)) = to.filter(|_| !ids.is_empty()) {
            if more {
                picked.range(ids, ids[i])
            } else {
                picked.only(ids[i])
            }
            out.changed = true;
            show = Some(i);
        }
    }
    let area = ScrollArea::vertical().id_salt(id).auto_shrink([false, false]);
    area.show_viewport(ui, |ui, view| {
        let edge = if as_list { 0.0 } else { gap };
        let height = rows as f32 * step + if as_list { 0.0 } else { gap + 4.0 };
        ui.set_height(height.max(view.height()));
        let origin = ui.max_rect().min + vec2(edge, edge);
        let place = |i: usize| {
            let at = origin + vec2((i % cols) as f32 * (cell.x + gap), (i / cols) as f32 * step);
            Rect::from_min_size(at, cell)
        };
        if let Some(i) = show {
            ui.scroll_to_rect(place(i).expand2(vec2(0.0, gap)), None);
        }
        let first = ((view.top() - edge).max(0.0) / step) as usize * cols;
        let last = (((view.bottom() - edge).max(0.0) / step).ceil() as usize * cols).min(ids.len());
        for i in first..last {
            let rect = place(i);
            let r = ui.interact(rect, me.with(i), Sense::click_and_drag());
            let was = picked.contains(ids[i]);
            let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
            // a press selects at once, so that dragging takes the right things along; the click on one of several
            // selected waits for the release
            let pressed = r.hovered() && ui.input(|i| i.pointer.primary_pressed());
            if pressed || r.clicked() || r.secondary_clicked() {
                ui.memory_mut(|m| m.request_focus(me));
            }
            if pressed && ctrl {
                picked.toggle(ids[i]);
                out.changed = true;
            } else if pressed && shift {
                picked.range(ids, ids[i]);
                out.changed = true;
            } else if (pressed && !was) || (r.secondary_clicked() && !was) {
                picked.only(ids[i]);
                out.changed = true;
            } else if r.clicked() && was && !ctrl && !shift && picked.len() > 1 {
                picked.only(ids[i]);
                out.changed = true;
            }
            if r.double_clicked() {
                out.open = Some(i);
            }
            let selected = picked.contains(ids[i]);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, ""));
            let radius = if as_list { CornerRadius::ZERO } else { theme::RADIUS_BIG };
            if as_list {
                let h = fade(ui, r.id.with("hover"), r.hovered());
                let back = if selected { t.selected() } else { theme::mix(t.panel, t.control, h * 0.6) };
                ui.painter().rect_filled(rect, radius, back);
            }
            draw(ui, i, &Item { rect, selected, response: r });
        }
    });
    if focused && as_list {
        ui.painter().rect_stroke(
            room,
            0.0,
            Stroke::new(1.0, t.accent.gamma_multiply(0.35)),
            StrokeKind::Inside,
        );
    }
    out
}

/// The usual ground of a tile in tiles(): call it first in `draw`. The place for a picture of this shape (w/h) and the
/// one for text below it.
pub fn tile_ground(ui: &Ui, item: &Item, text_height: f32) -> (Rect, Rect) {
    let t = theme(ui);
    let h = fade(ui, item.response.id.with("hover"), item.response.hovered());
    let fill = if item.selected { t.selected() } else { theme::mix(t.panel, t.control, h) };
    ui.painter().rect_filled(item.rect, theme::RADIUS_BIG, fill);
    if item.selected {
        let line = Stroke::new(1.5, t.accent);
        ui.painter().rect_stroke(item.rect, theme::RADIUS_BIG, line, StrokeKind::Inside);
    }
    let (text, picture) = cut_bottom(item.rect.shrink(4.0), text_height);
    (picture, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selections_keep_their_order() {
        let all = [1, 2, 3, 4, 5];
        let mut p = Picked::new();
        p.only(2);
        p.add(4);
        p.toggle(5);
        assert_eq!((p.as_slice(), p.lead()), (&[2, 4, 5][..], Some(5)));
        p.toggle(4);
        assert_eq!(p.as_slice(), [2, 5]);
        p.only(4);
        p.range(&all, 2);
        assert_eq!((p.as_slice(), p.lead()), (&[4, 3, 2][..], Some(2)));
        p.range(&all, 5);
        assert_eq!(p.as_slice(), [4, 5]);
        p.retain(|x| x != 5);
        assert_eq!(p.lead(), Some(4));
    }
}
