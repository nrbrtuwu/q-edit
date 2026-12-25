//! Tabs of the sequences that are open, above the tools; only there when there are several.
use super::menus::{self, Menu};
use super::{Rename, commands};
use crate::App;
use crate::commands as cmds;
use crate::icons::Icon;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Rect, Sense, Stroke, Ui, pos2, vec2};

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let all = ui.max_rect();
    let paint = ui.painter().clone();
    paint.rect_filled(all, 0.0, t.header);
    let p = app.ed.project().clone();
    let tabs = app.ui.timeline.tabs.clone();
    let most = ((all.width() - 40.0) / tabs.len().max(1) as f32).clamp(50.0, 200.0);
    let mut x = all.left();
    for id in tabs {
        let Some(s) = p.sequence(id) else { continue };
        let active = id == p.active;
        let width = (w::text_width(&paint, &s.name, theme::body()) + 58.0).min(most);
        let r = Rect::from_min_size(pos2(x, all.top()), vec2(width, all.height()));
        x += width + 1.0;
        let tab = ui.interact(r, ui.scope_id().with(("sequence", id)), Sense::click());
        tab.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, &s.name));
        let hot = w::fade(ui, tab.id.with("hover"), tab.contains_pointer());
        let fill = if active { t.panel } else { theme::mix(t.header, t.hover, hot * 0.6) };
        paint.rect_filled(r, 0.0, fill);
        let color = if active { t.text } else { theme::mix(t.dim, t.text, hot) };
        if active {
            paint.hline(r.x_range(), r.top() + 1.0, Stroke::new(2.0, t.accent));
        }
        let (icon, rest) = w::cut_left(r.shrink2(vec2(9.0, 0.0)), 14.0);
        w::icon_at(&paint, Icon::Sequence, Rect::from_center_size(icon.center(), vec2(13.0, 13.0)), color);
        let (close, name) = w::cut_right(rest.with_min_x(rest.left() + 6.0), 18.0);
        let start = app.ui.timeline.rename == Some(Rename::Sequence(id));
        if start {
            app.ui.timeline.rename = None;
        }
        let font = if active { theme::bold(12.5) } else { theme::body() };
        if let Some(new) = w::rename(ui, tab.id, name, &s.name, font, color, start) {
            app.ed.edit("Rename sequence", |p| {
                if let Some(s) = p.sequences.iter_mut().find(|s| s.id == id) {
                    s.name = new;
                }
            });
        }
        let close = Rect::from_center_size(close.center() + vec2(3.0, 0.0), vec2(16.0, 16.0));
        let mut shut = tab.middle_clicked();
        if tab.contains_pointer() || active {
            let c = ui.interact(close, tab.id.with("close"), Sense::click());
            c.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close tab"));
            if c.hovered() {
                paint.rect_filled(close, 3.0, t.hover);
            }
            let ink = if c.hovered() { t.text } else { t.faint };
            w::icon_at(&paint, Icon::Close, Rect::from_center_size(close.center(), vec2(10.0, 10.0)), ink);
            shut |= c.clicked();
        }
        if shut {
            close_tab(app, id);
        } else if tab.clicked() {
            commands::open_sequence(app, id);
        }
        if tab.secondary_clicked() {
            app.ui.timeline.menu = Menu::Sequence(id);
        }
        tab.context_menu(|ui| menus::show(app, ui));
    }
    let plus = Rect::from_min_size(pos2(x + 4.0, all.top()), vec2(24.0, all.height()));
    w::at(ui, plus, |ui| {
        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
            cmds::cmd_button_small(ui, app, "sequence-new");
        });
    });
}

/// Closes a tab; the sequence stays in the project.
pub(super) fn close_tab(app: &mut App, id: qedit_core::SeqId) {
    let active = app.ed.project().active;
    let tabs = &mut app.ui.timeline.tabs;
    if tabs.len() < 2 {
        return;
    }
    let at = tabs.iter().position(|t| *t == id).unwrap_or(0);
    tabs.retain(|t| *t != id);
    let next = tabs[at.min(tabs.len() - 1)];
    if id == active {
        commands::open_sequence(app, next);
    }
}
