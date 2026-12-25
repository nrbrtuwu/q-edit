//! The start screen: a new project by shape, the recent ones with their pictures, templates, work saved from a crash.
use crate::App;
use crate::commands;
use crate::dialogs::FrameForm;
use crate::files::{self, ago};
use crate::icons::Icon;
use crate::pictures;
use crate::settings::Memory;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, MenuItem};
use egui::{
    Align, Layout, Margin, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use qedit_core::paths;
use std::path::{Path, PathBuf};

/// A project file that is offered here, with the picture to show for it.
#[derive(Clone, Debug)]
struct Offer {
    name: String,
    file: PathBuf,
    picture: PathBuf,
    /// Seconds since 1970, 0 = unknown.
    when: i64,
}

pub struct State {
    pub form: FrameForm,
    templates: Vec<Offer>,
    recovered: Vec<Offer>,
}

fn changed(f: &Path) -> i64 {
    let time = f.metadata().and_then(|m| m.modified()).ok();
    time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

fn name_of(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn entries(dir: PathBuf) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}

impl State {
    pub fn new(memory: &Memory, first_sets_fps: bool) -> State {
        // a template is a folder with project.qedit and preview.png
        let templates = entries(paths::user_dir().join("templates3"))
            .map(|d| Offer {
                name: name_of(&d),
                file: d.join("project.qedit"),
                picture: d.join("preview.png"),
                when: 0,
            })
            .filter(|o| o.file.exists());
        // only what no running q-edit still works on
        let recovered = qedit_core::autosave::leftovers().into_iter().map(|l| Offer {
            name: name_of(l.project.as_deref().unwrap_or(Path::new("Unsaved project"))),
            picture: l.file.with_extension("jpg"),
            when: changed(&l.file),
            file: l.file,
        });
        let mut s = State {
            form: FrameForm::new(memory, first_sets_fps),
            templates: templates.collect(),
            recovered: recovered.collect(),
        };
        s.templates.sort_by_key(|t| t.name.to_lowercase());
        s.recovered.sort_by_key(|r| -r.when);
        s
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(mut s) = app.start.take() else { return };
    let t = theme(ui);
    let all = ui.max_rect();
    let width = (all.width() - 80.0).min(1140.0);
    let top = all.top() + ((all.height() - 560.0) * 0.42).clamp(24.0, 260.0);
    let page = Rect::from_min_max(
        pos2(all.center().x - width / 2.0, top),
        pos2(all.center().x + width / 2.0, all.bottom()),
    );
    let (left, rest) = w::cut_left(page, 330.0);
    let right = rest.with_min_x(rest.left() + 36.0);

    let mut create = false;
    w::at(ui, left.with_max_y(left.bottom() - 16.0), |ui| {
        let (head, _) = ui.allocate_exact_size(vec2(330.0, 44.0), Sense::hover());
        let (mark, name) = w::cut_left(head, 44.0);
        pictures::logo(ui.painter(), mark);
        let name = name.with_min_x(name.left() + 14.0);
        w::text_in(
            ui.painter(),
            name.with_max_y(name.bottom() - 16.0),
            "q-edit",
            theme::bold(19.0),
            t.text,
            Align::Min,
        );
        let version = format!("Version {}", crate::VERSION);
        w::text_in(
            ui.painter(),
            name.with_min_y(name.top() + 26.0),
            version,
            theme::small(),
            t.dim,
            Align::Min,
        );
        ui.add_space(22.0);
        egui::Frame::new()
            .fill(t.panel)
            .corner_radius(theme::RADIUS_BIG)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(egui::RichText::new("New project").font(theme::bold(14.0)));
                ui.add_space(2.0);
                s.form.show(ui);
                ui.add_space(6.0);
                let wide = ui.available_width();
                create = Btn::new("Create project").primary().width(wide).show(ui).clicked();
                commands::cmd_text_button(ui, app, "new-from-files", "Start from your files…");
            });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (id, text) in
                [("open", "Open a project"), ("preferences", "Preferences"), ("shortcuts", "Shortcuts")]
            {
                if commands::get(id).is_some() {
                    commands::cmd_text_button(ui, app, id, text);
                }
            }
        });
    });

    let mut open: Option<PathBuf> = None;
    let mut forget: Option<PathBuf> = None;
    let mut ui_right = ui.new_child(UiBuilder::new().max_rect(right));
    ScrollArea::vertical().id_salt("start").auto_shrink([false, false]).show(&mut ui_right, |ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        if !s.recovered.is_empty() {
            title(ui, "Recovered work", "Not saved when q-edit stopped the last time.");
            offers(ui, &s.recovered, true, &mut open, &mut forget);
            ui.add_space(14.0);
        }
        title(ui, "Recent projects", "");
        if app.memory.recent.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 250.0), Sense::hover());
            ui.painter().rect(rect, theme::RADIUS_BIG, t.panel, Stroke::NONE, StrokeKind::Inside);
            w::at(ui, rect, |ui| {
                let text = "Projects you save are listed here. Drop a project or media files into this window to \
                            start right away.";
                w::empty(ui, Icon::Film, "No projects yet", text, None);
            });
        } else {
            let list: Vec<Offer> = (app.memory.recent.iter())
                .map(|r| Offer {
                    name: name_of(&r.path),
                    picture: files::poster(&r.path),
                    when: r.opened,
                    file: r.path.clone(),
                })
                .collect();
            offers(ui, &list, false, &mut open, &mut forget);
        }
        if !s.templates.is_empty() {
            ui.add_space(14.0);
            title(ui, "Templates", "New projects that already have something in them.");
            offers(ui, &s.templates, false, &mut open, &mut forget);
        }
        ui.add_space(20.0);
    });

    if create {
        app.memory.frame = Some(s.form.frame());
        app.set_project(s.form.project(), None);
        return;
    }
    // a command may have opened a project meanwhile, or the start screen anew
    if app.start.is_none() {
        app.start = Some(s);
    }
    if let Some(f) = forget {
        app.memory.recent.retain(|r| r.path != f);
    }
    if let Some(f) = open {
        app.open_project(&f);
    }
}

fn title(ui: &mut Ui, text: &str, more: &str) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(egui::RichText::new(text).font(theme::bold(14.0)).color(t.text));
        ui.label(egui::RichText::new(more).font(theme::small()).color(t.faint));
    });
}

fn offers(
    ui: &mut Ui,
    list: &[Offer],
    recovered: bool,
    open: &mut Option<PathBuf>,
    forget: &mut Option<PathBuf>,
) {
    const GAP: f32 = 12.0;
    let room = ui.available_width();
    let cols = ((room + GAP) / (200.0 + GAP)).floor().max(1.0);
    let width = ((room + GAP) / cols - GAP).min(260.0);
    let size = vec2(width, (width * 9.0 / 16.0 + 46.0).round());
    for row in list.chunks(cols as usize) {
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            ui.set_height(size.y);
            ui.spacing_mut().item_spacing.x = GAP;
            for o in row {
                let r = offer(ui, o, size);
                if r.clicked() {
                    *open = Some(o.file.clone());
                }
                if r.hovered() {
                    w::hint(ui.ctx(), o.file.to_string_lossy());
                }
                r.context_menu(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if MenuItem::new("Open").show(ui).clicked() {
                        *open = Some(o.file.clone());
                    }
                    if MenuItem::new("Show in folder").show(ui).clicked() {
                        crate::window::show_in_folder(&o.file);
                    }
                    if !recovered && o.when > 0 && MenuItem::new("Remove from this list").show(ui).clicked() {
                        *forget = Some(o.file.clone());
                    }
                });
            }
        });
    }
}

fn offer(ui: &mut Ui, o: &Offer, size: egui::Vec2) -> Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &o.name));
    let h = w::fade(ui, r.id.with("hover"), r.hovered());
    let p = ui.painter();
    p.rect_filled(rect, theme::RADIUS_BIG, theme::mix(t.panel, t.control, h));
    w::focus_ring(ui, &r, rect, theme::RADIUS_BIG);
    let (text, picture) = w::cut_bottom(rect, 46.0);
    let radius = egui::CornerRadius { sw: 0, se: 0, ..theme::RADIUS_BIG };
    p.rect_filled(picture, radius, t.input);
    match pictures::file(ui.ctx(), &o.picture) {
        Some(tex) => {
            let size = tex.resolution_vec2();
            let full = size.x / size.y >= picture.width() / picture.height() - 0.01;
            pictures::fit(p, &tex, picture, if full { radius } else { 0.into() });
        }
        None => {
            let at = Rect::from_center_size(picture.center(), vec2(24.0, 24.0));
            w::icon_at(p, Icon::Film, at, theme::mix(t.input, t.faint, 0.7));
        }
    }
    let line = Stroke::new(1.0, theme::mix(t.line_soft, t.line, h));
    p.rect_stroke(rect, theme::RADIUS_BIG, line, StrokeKind::Inside);
    let (name, more) = w::cut_top(text.shrink2(vec2(10.0, 6.0)), 17.0);
    w::text_in(p, name, o.name.as_str(), theme::body(), t.text, Align::Min);
    let folder =
        o.file.parent().and_then(|d| d.file_name()).unwrap_or_default().to_string_lossy().into_owned();
    let when = ago(o.when);
    let more_text = if when.is_empty() { folder } else { format!("{folder}  ·  {when}") };
    w::text_in(p, more, more_text, theme::small(), t.dim, Align::Min);
    r
}
