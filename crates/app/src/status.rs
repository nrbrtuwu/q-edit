//! The bar at the bottom: what can be done with what is under the mouse, work in the background, the graphics card.
use crate::App;
use crate::icons::Icon;
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn};
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

/// Figures for the status bar; whoever knows them sets them.
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// Frames that came too late since playing started.
    pub dropped: u32,
    /// Memory for finished frames, used and at most, in bytes.
    pub cache: Option<(u64, u64)>,
    /// Name of the graphics card.
    pub card: String,
    /// Vulkan, Direct3D 12 or OpenGL.
    pub backend: String,
}

/// "820 MB", "3.4 GB".
pub fn bytes(n: u64) -> String {
    let n = n as f64;
    match n {
        ..1e3 => format!("{n} B"),
        ..1e6 => format!("{:.0} KB", n / 1e3),
        ..1e9 => format!("{:.0} MB", n / 1e6),
        ..1e12 => format!("{:.1} GB", n / 1e9),
        _ => format!("{:.1} TB", n / 1e12),
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let bar = ui.max_rect().shrink2(vec2(10.0, 0.0));
    let mut right = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 16.0;
    let ui = &mut right;
    let mut s = app.status.clone();
    let look = app.settings.look.clone();
    crate::dialogs::notices::bell(app, ui);
    if !look.status_card {
        s.card.clear();
    }
    if !look.status_cache {
        s.cache = None;
    }
    if !look.status_dropped {
        s.dropped = 0;
    }
    if look.status_format && app.start.is_none() {
        let q = app.ed.project().seq();
        let text = format!("{} x {}, {:.5} fps", q.width, q.height, q.fps.as_f64());
        figure(ui, Icon::Film, &text.replace(".00000", ""), t.faint);
    }
    if !s.card.is_empty() {
        let short =
            s.card.trim_start_matches("AMD ").trim_start_matches("NVIDIA ").trim_start_matches("Intel(R) ");
        let r = figure(ui, Icon::Gpu, short, t.faint);
        w::tip(r, "Graphics card", "", &format!("{} with {}.", s.card, s.backend));
    }
    if let Some((used, most)) = s.cache {
        let r = figure(ui, Icon::Memory, &bytes(used), t.faint);
        w::tip(r, "Finished frames in memory", "", &format!("{} of at most {}.", bytes(used), bytes(most)));
    }
    // a few at the start are normal and nobody sees them
    if s.dropped >= 10 {
        let r = figure(ui, Icon::Warning, &format!("{} dropped", s.dropped), t.warn);
        w::tip(r, "Dropped frames", "", "The picture couldn't keep up. A lower preview quality helps.");
    }
    jobs(app, ui);
    let end = ui.min_rect().left() - 16.0;
    let tip = || crate::dialogs::help::status_tip(app);
    if let Some(hint) = w::current_hint(ui.ctx()).filter(|_| look.status_hints).or_else(tip) {
        let room = Rect::from_min_max(bar.min, pos2(end, bar.bottom()));
        let text = hint.lines().next().unwrap_or("").to_owned();
        w::text_in(ui.painter(), room, text, theme::small(), t.dim, Align::Min);
    }
}

fn figure(ui: &mut Ui, icon: Icon, text: &str, color: egui::Color32) -> egui::Response {
    let width = w::text_width(ui.painter(), text, theme::small());
    let (rect, r) = ui.allocate_exact_size(vec2(width + 21.0, 20.0), Sense::hover());
    let (i, rest) = w::cut_left(rect, 21.0);
    w::icon_at(
        ui.painter(),
        icon,
        Rect::from_center_size(pos2(i.left() + 8.0, i.center().y), vec2(16.0, 16.0)),
        color,
    );
    w::text_in(ui.painter(), rest, text, theme::small(), color, Align::Min);
    r
}

/// The oldest task with its progress; a click lists all of them.
fn jobs(app: &mut App, ui: &mut Ui) {
    let list = app.jobs.list().to_vec();
    let Some(first) = list.first() else { return };
    let t = theme(ui);
    let mut text = first.name().to_owned();
    if let Some(p) = first.part() {
        text += &format!(" {:.0} %", (p * 100.0).floor());
    }
    if list.len() > 1 {
        text += &format!(" and {} more", list.len() - 1);
    }
    let width = w::text_width(ui.painter(), &text, theme::small());
    let (rect, r) = ui.allocate_exact_size(vec2(width + 78.0, 20.0), Sense::click());
    ui.painter().rect_filled(rect, theme::RADIUS, w::react(ui, &r, t.window, t.control, t.pressed));
    let (bar, rest) = w::cut_right(rect.shrink2(vec2(6.0, 0.0)), 56.0);
    w::text_in(ui.painter(), rest, text, theme::small(), t.dim, Align::Min);
    let line = Rect::from_center_size(bar.center() + vec2(2.0, 0.0), vec2(52.0, 4.0));
    w::at(ui, line, |ui| w::progress(ui, first.part(), 52.0));
    w::popup(&w::tip(r, "Work in the background", "", "Click to see all of it."), |ui| {
        ui.set_width(300.0);
        for job in &list {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(268.0);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(job.name());
                    w::progress(ui, job.part(), 268.0);
                    let note = job.text();
                    if !note.is_empty() {
                        w::note(ui, &note);
                    }
                });
                if job.can_cancel() {
                    let b = IconBtn::new(Icon::Close, "Cancel").small().enabled(!job.cancelled());
                    if b.show(ui).clicked() {
                        job.cancel();
                    }
                }
            });
        }
    });
}
