//! The bar at the top: menus, workspaces, the project's name, undo and redo, export.
use crate::App;
use crate::commands;
use crate::dock;
use crate::icons::Icon;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn};
use egui::{Align, Id, Layout, Popup, Rect, Sense, Ui, UiBuilder, pos2, vec2};

pub fn show(app: &mut App, ui: &mut Ui) {
    let bar = ui.max_rect();
    let left = menus(app, ui, bar.with_min_x(bar.left() + 6.0));
    if app.start.is_some() {
        return;
    }
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(bar.with_max_x(bar.right() - 8.0))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 2.0;
    export_and_history(app, &mut right);
    let right_end = right.min_rect().left();

    // the workspaces are in the middle of the window if there is room, else in the middle of what is left
    let names = dock::workspaces(app);
    let widths =
        names.iter().map(|n| w::text_width(ui.painter(), n, theme::body()) + 22.0).sum::<f32>() + 4.0;
    let free = Rect::from_min_max(pos2(left + 12.0, bar.top()), pos2(right_end - 12.0, bar.bottom()));
    let mut now = app.dock.workspace().to_owned();
    let before = now.clone();
    let place = |w: f32| {
        let x = (bar.center().x - w / 2.0).min(free.right() - w).max(free.left());
        Rect::from_center_size(pos2(x + w / 2.0, bar.center().y), vec2(w, 24.0))
    };
    if widths <= free.width() {
        let items: Vec<(String, &str)> = names.iter().map(|n| (n.clone(), n.as_str())).collect();
        w::at(ui, place(widths).expand(2.0), |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(2.0);
                w::segmented(ui, &mut now, &items);
            });
        });
    } else if free.width() > 90.0 {
        w::at(ui, place(110.0f32.min(free.width())), |ui| {
            let selected = names.iter().position(|n| *n == now);
            let current = now.clone();
            if let Some(i) = w::Combo::new(&current)
                .name("Workspace")
                .show(ui, selected, names.len(), |i| names[i].clone())
            {
                now = names[i].clone();
            }
        });
    }
    if now != before {
        app.dock.show_workspace(&now);
    }
}

/// The menu bar; returns where it ends.
fn menus(app: &mut App, ui: &mut Ui, room: Rect) -> f32 {
    let t = theme(ui);
    let mut x = room.left();
    let shown = |name: &str| commands::all().iter().any(|c| c.menu.split('/').next() == Some(name));
    let names: Vec<&str> = commands::MENUS.iter().copied().filter(|n| shown(n)).collect();
    let id = |name: &str| Id::unique("menu bar").with(name);
    let any_open = names.iter().any(|n| Popup::is_id_open(ui.ctx(), id(n)));
    for name in names {
        let width = w::text_width(ui.painter(), name, theme::body()) + 17.0;
        let rect = Rect::from_center_size(pos2(x + width / 2.0, room.center().y), vec2(width, 24.0));
        x += width;
        let r = ui.interact(rect, id(name).with("title"), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, name));
        let mut open = Popup::is_id_open(ui.ctx(), id(name));
        if any_open && !open && r.hovered() {
            Popup::open_id(ui.ctx(), id(name));
            open = true;
        }
        let h = w::fade(ui, r.id.with("hover"), r.hovered() || open);
        ui.painter().rect_filled(rect, theme::RADIUS, theme::mix(t.window, t.control, h));
        let color = theme::mix(theme::mix(t.dim, t.text, 0.5), t.text, h);
        w::text_in(ui.painter(), rect, name, theme::body(), color, Align::Center);
        Popup::menu(&r).id(id(name)).gap(3.0).show(|ui| {
            ui.set_min_width(190.0);
            commands::menu_of(ui, app, name);
        });
    }
    x
}

/// From right to left.
fn export_and_history(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    if let Some(c) = commands::get("export") {
        let keys = app.keys.label("export").to_owned();
        let b = Btn::new("Export").icon(Icon::Export).primary().enabled((c.on)(app)).keys(&keys).help(c.help);
        if b.show(ui).clicked() {
            app.run("export");
        }
        ui.add_space(8.0);
    }
    let (steps, done) = app.ed.steps();
    let next = |i: Option<usize>| i.and_then(|i| steps.get(i)).map_or_else(String::new, |s| format!("{s}."));
    let help = [next(Some(done)), next(done.checked_sub(1))];
    for ((id, icon), help) in [("redo", Icon::Redo), ("undo", Icon::Undo)].into_iter().zip(&help) {
        let c = commands::get(id).expect("in the table");
        let keys = app.keys.label(id).to_owned();
        let b = IconBtn::new(icon, c.name).enabled((c.on)(app)).keys(&keys).help(help);
        if b.show(ui).clicked() {
            app.run(id);
        }
    }
    ui.add_space(8.0);
    let name = app.name();
    let width = w::text_width(ui.painter(), &name, theme::body()).min(200.0);
    let (rect, r) = ui.allocate_exact_size(vec2(width + 14.0, 24.0), Sense::click());
    let (dot, text) = w::cut_left(rect, 14.0);
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = theme::mix(t.dim, t.text, w::fade(ui, r.id.with("hover"), r.hovered()));
    w::text_in(ui.painter(), text, name.as_str(), theme::body(), color, Align::Max);
    let dirty = app.ed.dirty();
    if dirty {
        ui.painter().circle_filled(pos2(dot.left() + 5.0, dot.center().y + 0.5), 2.5, t.warn);
    }
    let place = app.file.as_ref().map(|f| f.to_string_lossy().into_owned());
    let help = match (&place, dirty) {
        (None, _) => "Not saved yet. Click to save it.",
        (_, true) => "Has changes that aren't saved. Click to save them.",
        (Some(p), false) => p.as_str(),
    };
    let keys = app.keys.label("save").to_owned();
    if w::tip(r, &name, &keys, help).clicked() {
        app.run("save");
    }
}
