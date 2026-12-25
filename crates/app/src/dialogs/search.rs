//! Find a command: type a few letters, press Enter.
use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::overlay::Dialog;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Key, Modifiers, Rect, ScrollArea, Sense, Ui, vec2};
use std::borrow::Cow;

#[derive(Default)]
pub struct Search {
    text: String,
    at: usize,
}

/// How well a command fits the words typed; None = not at all.
fn rank(c: &Cmd, words: &[String]) -> Option<usize> {
    let name = c.name.to_lowercase();
    let more = format!("{} {} {}", c.menu, c.help, c.id).to_lowercase();
    let mut sum = 0;
    for word in words {
        sum += if name.starts_with(word) {
            0
        } else if name.split([' ', '-']).any(|n| n.starts_with(word)) {
            1
        } else if name.contains(word) {
            2
        } else if more.contains(word) {
            5
        } else {
            return None;
        };
    }
    Some(sum)
}

impl Dialog for Search {
    fn title(&self) -> Cow<'static, str> {
        "".into()
    }
    fn width(&self) -> f32 {
        520.0
    }
    fn at_top(&self) -> bool {
        true
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let (up, down, enter) = ui.input_mut(|i| {
            let up = i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp);
            let down = i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown);
            (up, down, i.consume_key(Modifiers::NONE, Key::Enter))
        });
        let r = w::search_field(ui, &mut self.text, "What do you want to do?");
        if r.changed() {
            self.at = 0;
        }
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        let words: Vec<String> = self.text.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let mut found: Vec<(usize, &'static Cmd)> = (commands::all().iter())
            .filter(|c| c.id != "search")
            .filter_map(|c| Some((rank(c, &words)?, *c)))
            .collect();
        // what can be done right now comes first
        found.sort_by_key(|(rank, c)| (!(c.on)(app), *rank));
        self.at = (self.at + down).saturating_sub(up).min(found.len().saturating_sub(1));
        ui.add_space(4.0);
        let mut run = None;
        ScrollArea::vertical().max_height(t.row * 13.0).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if found.is_empty() {
                let text = "Nothing is called that. Try another word.";
                w::empty(ui, Icon::Search, "No such command", text, None);
            }
            for (i, (_, c)) in found.iter().enumerate() {
                let on = (c.on)(app);
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), t.row + 2.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, on, c.name));
                if r.hovered() && ui.input(|i| i.pointer.is_moving()) {
                    self.at = i;
                }
                if i == self.at {
                    ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
                    if up + down > 0 {
                        ui.scroll_to_rect(rect, None);
                    }
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let row = rect.shrink2(vec2(8.0, 0.0));
                let (icon, rest) = w::cut_left(row, 24.0);
                let color = if on { t.text } else { t.faint };
                let at = Rect::from_center_size(icon.left_center() + vec2(8.0, 0.0), vec2(16.0, 16.0));
                w::icon_at(
                    ui.painter(),
                    c.icon.unwrap_or(Icon::Command),
                    at,
                    if on { t.dim } else { t.faint },
                );
                let keys = app.keys.label(c.id);
                w::text_in(ui.painter(), rest, keys, theme::small(), t.faint, Align::Max);
                let rest =
                    rest.with_max_x(rest.right() - w::text_width(ui.painter(), keys, theme::small()) - 12.0);
                let name = c.name.trim_end_matches('…');
                let end = w::text_width(ui.painter(), name, theme::body()) + 10.0;
                w::text_in(ui.painter(), rest, name, theme::body(), color, Align::Min);
                let place = c.menu.replace('/', ", ");
                w::text_in(
                    ui.painter(),
                    w::cut_left(rest, end).1,
                    place,
                    theme::small(),
                    t.faint,
                    Align::Min,
                );
                if r.clicked() || (enter && i == self.at) {
                    run = Some((*c, on));
                }
            }
        });
        match run {
            Some((c, true)) => {
                app.run(c.id);
                false
            }
            Some((c, false)) => {
                app.toasts.info(format!("\"{}\" makes no sense right now.", c.name.trim_end_matches('…')));
                false
            }
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_match_comes_first() {
        let find = |text: &str| {
            let words: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
            let all = commands::all().iter().filter_map(|c| Some((rank(c, &words)?, c.id)));
            all.min_by_key(|f| f.0).map(|f| f.1)
        };
        assert_eq!(find("und"), Some("undo"));
        assert_eq!(find("save as"), Some("save-as"));
        assert_eq!(find("frame rate"), Some("project-settings"));
        assert_eq!(find("xyzzy"), None);
    }
}
