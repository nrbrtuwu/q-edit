//! The bell in the status bar: every message since q-edit started.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::overlay::{Dialog, Tone, buttons};
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn};
use egui::{ScrollArea, Ui};
use std::borrow::Cow;

pub const CMDS: &[Cmd] = &[Cmd {
    id: "notifications",
    name: "Notifications",
    help: "The messages and finished tasks since q-edit started.",
    menu: "View",
    at: 900,
    icon: Some(Icon::Bell),
    run: |app| app.open(Notices),
    ..Cmd::NEW
}];

/// The button in the status bar, with a dot while there is something unread.
pub(crate) fn bell(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let r = IconBtn::new(Icon::Bell, "Notifications").small().show(ui);
    if app.toasts.unseen > 0 {
        ui.painter().circle_filled(r.rect.right_top() + egui::vec2(-4.0, 5.0), 3.0, t.accent);
    }
    if r.clicked() {
        app.run("notifications");
    }
}

pub struct Notices;

impl Dialog for Notices {
    fn title(&self) -> Cow<'static, str> {
        "Notifications".into()
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        app.toasts.unseen = 0;
        if app.toasts.past.is_empty() {
            w::note(ui, "Nothing yet. Messages and finished tasks are collected here.");
        }
        ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
            for (when, tone, text) in app.toasts.past.iter().rev() {
                let (icon, color) = match tone {
                    Tone::Info => (Icon::Info, t.accent),
                    Tone::Good => (Icon::Success, t.good),
                    Tone::Warn => (Icon::Warning, t.warn),
                    Tone::Error => (Icon::Error, t.error),
                };
                ui.horizontal_top(|ui| {
                    w::icon(ui, icon, 16.0, color);
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(text).color(t.text)).wrap());
                        ui.label(
                            egui::RichText::new(crate::files::ago(*when)).font(theme::small()).color(t.faint),
                        );
                    });
                });
                ui.add_space(4.0);
            }
        });
        match buttons(ui, "Close", true, &["Clear"]) {
            Some(1) => {
                app.toasts.past.clear();
                true
            }
            r => r.is_none(),
        }
    }
}
