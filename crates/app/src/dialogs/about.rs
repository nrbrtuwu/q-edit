//! About q-edit: version, what it runs on and the licences of the parts.
use crate::App;
use crate::overlay::{Dialog, buttons};
use crate::pictures;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Sense, Ui, vec2};
use parking_lot::Mutex;
use std::borrow::Cow;
use std::sync::Arc;

/// (part, what it does, licence)
const PARTS: &[(&str, &str, &str)] = &[
    ("FFmpeg", "Reads and writes video and sound", "GPL 3"),
    ("whisper.cpp", "Captions from speech", "MIT"),
    ("wgpu", "Draws with the graphics card", "MIT or Apache 2"),
    ("egui and eframe", "The interface", "MIT or Apache 2"),
    ("cpal", "Plays and records sound", "Apache 2"),
    ("resvg", "The icons", "MIT or Apache 2"),
    ("Montserrat", "The font of captions", "SIL Open Font License"),
];

#[derive(Default)]
pub struct About {
    /// FFmpeg's version, once it answered.
    ffmpeg: Option<Arc<Mutex<String>>>,
}

fn ffmpeg_version() -> String {
    let Ok(mut c) = qedit_media::ffmpeg(true) else { return "Not found".into() };
    let Ok(out) = c.arg("-version").output() else { return "Not found".into() };
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().nth(2).unwrap_or("Unknown").to_owned()
}

impl Dialog for About {
    fn title(&self) -> Cow<'static, str> {
        "About q-edit".into()
    }
    fn width(&self) -> f32 {
        460.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let version = self.ffmpeg.get_or_insert_with(|| {
            let found = Arc::new(Mutex::new(String::new()));
            let out = found.clone();
            app.jobs.quietly(
                move |_| {
                    *out.lock() = ffmpeg_version();
                    Ok(())
                },
                |app, _| app.ctx.request_repaint(),
            );
            found
        });
        let version = version.lock().clone();
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
        let (mark, name) = w::cut_left(head, 56.0);
        pictures::logo(ui.painter(), mark.shrink(2.0));
        let name = name.with_min_x(name.left() + 14.0);
        let top = name.with_max_y(name.center().y + 4.0);
        let title = format!("q-edit {}", crate::VERSION);
        w::text_in(ui.painter(), top, title, theme::bold(17.0), t.text, Align::Min);
        let line = "A video editor for Windows, free and open source.";
        w::text_in(ui.painter(), name.with_min_y(name.center().y), line, theme::body(), t.dim, Align::Min);
        ui.add_space(8.0);
        w::separator(ui);
        ui.add_space(4.0);
        let s = &app.status;
        if !s.card.is_empty() {
            w::row(ui, "Graphics", |ui| ui.label(&s.card));
            w::row(ui, "Interface", |ui| ui.label(&s.backend));
        }
        w::row(ui, "FFmpeg", |ui| ui.label(if version.is_empty() { "Asking…" } else { &version }));
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Built with").font(theme::bold(12.5)).color(t.text));
        for (part, what, licence) in PARTS {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
            let (name, rest) = w::cut_left(rect, 110.0);
            w::text_in(ui.painter(), name, *part, theme::body(), t.text, Align::Min);
            w::text_in(ui.painter(), rest, *what, theme::small(), t.dim, Align::Min);
            w::text_in(ui.painter(), rest, *licence, theme::small(), t.faint, Align::Max);
        }
        match buttons(ui, "Close", true, &["Page on GitHub"]) {
            Some(1) => {
                crate::window::open_link(crate::window::HOME_PAGE);
                true
            }
            r => r.is_none(),
        }
    }
}
