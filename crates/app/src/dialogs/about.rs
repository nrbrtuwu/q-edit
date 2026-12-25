//! About q-edit: version, licences, what it runs on.
use crate::App;
use crate::overlay::{Dialog, buttons};
use crate::pictures;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Sense, Ui, vec2};
use std::borrow::Cow;

pub struct About;

impl Dialog for About {
    fn title(&self) -> Cow<'static, str> {
        "About q-edit".into()
    }
    fn width(&self) -> f32 {
        400.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
        let (mark, name) = w::cut_left(head, 56.0);
        pictures::logo(ui.painter(), mark.shrink(2.0));
        let name = name.with_min_x(name.left() + 14.0);
        let top = name.with_max_y(name.center().y + 4.0);
        w::text_in(
            ui.painter(),
            top,
            format!("q-edit {}", crate::VERSION),
            theme::bold(17.0),
            t.text,
            Align::Min,
        );
        let line = "A video editor for Windows, free and open source.";
        w::text_in(ui.painter(), name.with_min_y(name.center().y), line, theme::body(), t.dim, Align::Min);
        ui.add_space(8.0);
        w::separator(ui);
        ui.add_space(4.0);
        let s = &app.status;
        if !s.card.is_empty() {
            w::row(ui, "Graphics", |ui| ui.label(format!("{} ({})", s.card, s.backend)));
        }
        w::row(ui, "Based on", |ui| ui.label("FFmpeg (GPL), wgpu, egui, whisper.cpp"));
        w::row(ui, "Font", |ui| ui.label("Montserrat (SIL Open Font License)"));
        match buttons(ui, "Close", true, &["Page on GitHub"]) {
            Some(1) => {
                crate::window::open_link(crate::window::HOME_PAGE);
                true
            }
            r => r.is_none(),
        }
    }
}
