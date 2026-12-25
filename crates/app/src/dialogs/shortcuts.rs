//! All shortcuts, by menu, in columns.
use crate::App;
use crate::commands;
use crate::overlay::Dialog;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Layout, ScrollArea, Sense, Ui, vec2};
use std::borrow::Cow;

#[derive(Default)]
pub struct Shortcuts {
    filter: String,
    /// Of the whole list, so that the window doesn't jump while someone types.
    height: f32,
}

/// A title, then names with their keys.
type Group = (&'static str, Vec<(String, String)>);

impl Dialog for Shortcuts {
    fn title(&self) -> Cow<'static, str> {
        "Shortcuts".into()
    }
    fn width(&self) -> f32 {
        860.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let r = w::search_field(ui, &mut self.filter, "Search");
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        let filter = self.filter.to_lowercase();
        // one group per menu, plus those that are in no menu
        let mut groups: Vec<Group> = vec![];
        for menu in commands::MENUS.iter().copied().chain([""]) {
            let mut all: Vec<_> = (commands::all().iter())
                .filter(|c| c.menu.split('/').next() == Some(menu))
                .filter(|c| !app.keys.label(c.id).is_empty())
                .map(|c| (c.at, c.name.trim_end_matches('…').to_owned(), app.keys.all_of(c.id).join("  ")))
                .filter(|(_, name, keys)| {
                    (name.to_lowercase() + " " + &keys.to_lowercase()).contains(&filter)
                })
                .collect();
            all.sort_by_key(|c| c.0);
            if !all.is_empty() {
                let title = if menu.is_empty() { "Workspaces" } else { menu };
                groups.push((title, all.into_iter().map(|c| (c.1, c.2)).collect()));
            }
        }
        ui.add_space(6.0);
        let height = (ui.ctx().content_rect().height() - 170.0).clamp(200.0, 640.0);
        let area = ScrollArea::vertical().max_height(height).auto_shrink([false, true]);
        let list = area.show(ui, |ui| {
            const COLS: usize = 3;
            let width = (ui.available_width() - 2.0 * 28.0) / COLS as f32;
            let lines = |g: &Group| g.1.len() as f32 + 1.8;
            let limit = groups.iter().map(lines).sum::<f32>() / COLS as f32;
            let mut columns: Vec<Vec<&Group>> = vec![vec![]; COLS];
            let (mut col, mut sum) = (0, 0.0);
            for g in &groups {
                if sum > 0.0 && sum + lines(g) / 2.0 > limit && col + 1 < COLS {
                    (col, sum) = (col + 1, 0.0);
                }
                sum += lines(g);
                columns[col].push(g);
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(28.0, 0.0);
                for groups in &columns {
                    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(width);
                        for (title, list) in groups {
                            ui.label(egui::RichText::new(*title).font(theme::bold(12.5)).color(t.text));
                            ui.add_space(3.0);
                            for (name, keys) in list {
                                let (rect, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
                                w::text_in(
                                    ui.painter(),
                                    rect,
                                    name.as_str(),
                                    theme::body(),
                                    t.dim,
                                    Align::Min,
                                );
                                w::text_in(
                                    ui.painter(),
                                    rect,
                                    keys.as_str(),
                                    theme::body(),
                                    t.text,
                                    Align::Max,
                                );
                            }
                            ui.add_space(14.0);
                        }
                    });
                }
            });
        });
        self.height = self.height.max(list.inner_rect.height());
        ui.add_space(self.height - list.inner_rect.height());
        true
    }
}
