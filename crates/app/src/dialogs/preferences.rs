//! The preferences window: every field of [`crate::settings::Settings`], with the texts of `settings::HELP`. Groups at
//! the left, a search over all of them, and every change takes effect at once.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::overlay::{Ask, Dialog, buttons};
use crate::settings::*;
use crate::status::bytes;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn};
use egui::{Align, Layout, ScrollArea, Sense, Ui, vec2};
use qedit_core::{Color, Label, TransitionKind, paths};
use serde::Serialize;
use serde_json::Value;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

pub const CMDS: &[Cmd] = &[Cmd {
    id: "preferences",
    name: "Preferences…",
    help: "Every choice q-edit offers, with a search.",
    menu: "File",
    at: 500,
    icon: Some(Icon::Settings),
    keys: &["Ctrl+Comma"],
    typing: true,
    run: |app| app.open(Preferences::default()),
    ..Cmd::NEW
}];

/// The groups, as at the left of the window.
const GROUPS: &[(&str, &str)] = &[
    ("general", "General"),
    ("look", "Look"),
    ("timeline", "Timeline"),
    ("editing", "Editing"),
    ("playback", "Playback"),
    ("sound", "Sound"),
    ("captions", "Captions"),
    ("files", "Files"),
    ("export", "Export"),
];

/// The control of a setting.
#[derive(Clone)]
enum Kind {
    Check,
    Pick(Vec<(Value, String)>),
    /// Smallest, largest, figures after the point, what it counts in.
    Number(f64, f64, usize, &'static str),
    Color,
    Text(&'static str),
    Folder,
    Output,
    Input,
}

/// (field, label, control) of a group.
type Rows = Vec<(&'static str, &'static str, Kind)>;
/// Names of the devices to play on and to record from.
type Devices = std::sync::Arc<parking_lot::Mutex<(Vec<String>, Vec<String>)>>;

/// One setting as the window shows it.
pub struct Item {
    pub group: &'static str,
    pub field: &'static str,
    /// Its label.
    pub name: &'static str,
    kind: Kind,
}

fn pick<T: Serialize>(all: &[(T, &str)]) -> Kind {
    Kind::Pick(
        all.iter().map(|(v, n)| (serde_json::to_value(v).unwrap_or_default(), n.to_string())).collect(),
    )
}

/// Every setting there is, in the order shown.
pub fn items() -> Vec<Item> {
    use Kind::{Check, Color as Paint, Folder, Number, Text};
    let transitions: Vec<(TransitionKind, &str)> = TransitionKind::ALL.iter().map(|t| (t.0, t.2)).collect();
    let labels: Vec<(Label, String)> = [
        Label::None,
        Label::Red,
        Label::Orange,
        Label::Yellow,
        Label::Green,
        Label::Teal,
        Label::Blue,
        Label::Purple,
        Label::Pink,
        Label::Gray,
    ]
    .map(|l| (l, format!("{l:?}")))
    .into();
    let labels: Vec<(Label, &str)> = labels.iter().map(|(l, n)| (*l, n.as_str())).collect();
    let languages = [
        ("auto", "Find out"),
        ("en", "English"),
        ("hu", "Hungarian"),
        ("de", "German"),
        ("es", "Spanish"),
        ("fr", "French"),
        ("it", "Italian"),
        ("pt", "Portuguese"),
        ("pl", "Polish"),
        ("ru", "Russian"),
        ("ja", "Japanese"),
        ("zh", "Chinese"),
    ];
    let groups: Vec<(&str, Rows)> = vec![
        (
            "general",
            vec![
                ("start", "At the start", pick(StartWith::ALL)),
                ("ask_before_closing", "Ask before closing", Check),
                ("autosave", "Autosave every", Number(0.0, 600.0, 0, "s")),
                ("save_automatically", "Autosave the project file", Check),
                ("backups", "Older versions kept", Number(0.0, 100.0, 0, "")),
                ("recent_count", "Recent projects", Number(1.0, 100.0, 0, "")),
                ("forget_missing", "Forget missing projects", Check),
                ("undo_steps", "Undo steps", Number(10.0, 2000.0, 0, "")),
                ("confirm_quit_jobs", "Ask before stopping work", Check),
                ("job_sound", "Sound after long tasks", Check),
                ("job_flash", "Flash the taskbar", Check),
                ("tips", "Show tips", Check),
                ("whats_new", "Show what is new", Check),
            ],
        ),
        (
            "look",
            vec![
                ("theme", "Greys", pick(Variant::ALL)),
                ("accent", "Accent colour", Paint),
                ("scale", "Size of everything", Number(0.7, 2.5, 2, "x")),
                ("density", "Room", pick(Density::ALL)),
                ("animations", "Animations", Check),
                ("timecode", "Times", pick(TimeStyle::ALL)),
                ("tooltips", "Tooltips", Check),
                ("tooltip_delay", "Tooltips after", Number(0.0, 5.0, 2, "s")),
                ("tooltip_keys", "Shortcuts in tooltips", Check),
                ("menu_icons", "Icons in menus", Check),
                ("menu_keys", "Shortcuts in menus", Check),
                ("playhead", "Playhead colour", Paint),
                ("video_color", "Video clips", Paint),
                ("picture_color", "Picture clips", Paint),
                ("sound_color", "Sound clips", Paint),
                ("text_color", "Title and caption clips", Paint),
                ("messages_at", "Messages show at", pick(Corner::ALL)),
                ("messages_time", "Messages stay", Number(0.25, 5.0, 2, "x")),
                ("dim_behind", "Darken behind dialogs", Number(0.0, 0.9, 2, "")),
                ("status_hints", "Status bar: hints", Check),
                ("status_format", "Status bar: size and rate", Check),
                ("status_card", "Status bar: graphics card", Check),
                ("status_cache", "Status bar: memory", Check),
                ("status_dropped", "Status bar: dropped frames", Check),
            ],
        ),
        (
            "timeline",
            vec![
                ("thumbnails", "Pictures on clips", pick(Thumbs::ALL)),
                ("waveforms", "Sound on clips", pick(Wave::ALL)),
                ("clip_names", "Names on clips", Check),
                ("clip_colors", "Clip colours show the", pick(ClipColor::ALL)),
                ("video_height", "Video track height", Number(24.0, 160.0, 0, "pt")),
                ("audio_height", "Audio track height", Number(24.0, 160.0, 0, "pt")),
                ("fit_tracks", "Fit all tracks", Check),
                ("ruler", "Ruler counts in", pick(Ruler::ALL)),
                ("follow", "While playing", pick(Follow::ALL)),
                ("wheel", "Mouse wheel", pick(Wheel::ALL)),
                ("wheel_reverse", "Reverse the wheel", Check),
                ("wheel_speed", "Wheel speed", Number(0.1, 5.0, 2, "x")),
                ("zoom_at", "Zoom around the", pick(ZoomAt::ALL)),
                ("double_click", "Double click on a clip", pick(DoubleClick::ALL)),
                ("click_seeks", "Click moves the playhead", Check),
                ("linked", "Linked selection", Check),
                ("select_follows", "Selection follows playhead", Check),
                ("snap", "Snapping", Check),
                ("snap_reach", "Snapping distance", Number(2.0, 40.0, 0, "pt")),
                ("snap_clips", "Snap to clips", Check),
                ("snap_playhead", "Snap to the playhead", Check),
                ("snap_markers", "Snap to markers", Check),
                ("snap_marks", "Snap to in and out", Check),
                ("snap_beats", "Snap to beats", Check),
                ("beats", "Beats on clips", Check),
            ],
        ),
        (
            "editing",
            vec![
                ("space", "Space bar", pick(SpaceKey::ALL)),
                ("arrow_seconds", "Arrow keys jump", Number(0.1, 60.0, 1, "s")),
                ("arrow_seconds_big", "With Shift", Number(0.1, 600.0, 1, "s")),
                ("nudge", "Nudge by", Number(1.0, 100.0, 0, "frames")),
                ("nudge_big", "Large nudge", Number(1.0, 1000.0, 0, "frames")),
                ("drop", "Dropping a clip", pick(DropMode::ALL)),
                ("close_gaps", "Delete closes the gap", Check),
                ("paste_moves_playhead", "Paste moves the playhead", Check),
                ("select_new", "Select new clips", Check),
                ("fit", "Pictures of another shape", pick(FitMode::ALL)),
                ("first_sets_fps", "First video sets the rate", Check),
                ("still", "Picture length", Number(0.1, 600.0, 1, "s")),
                ("title", "Title length", Number(0.1, 600.0, 1, "s")),
                ("transition", "Transition length", Number(0.05, 10.0, 2, "s")),
                ("crossfade", "Crossfade length", Number(0.01, 10.0, 2, "s")),
                ("default_transition", "Usual transition", pick(&transitions)),
                ("marker_color", "New marker colour", pick(&labels)),
                ("marker_number", "Number new markers", Check),
                ("marker_ask", "Name new markers at once", Check),
                ("smooth_slow", "New slow motion", pick(&qedit_core::Between::ALL)),
                ("hit_strength", "Strength of hits", Number(10.0, 200.0, 0, "%")),
                ("hit_length", "Length of hits", Number(0.05, 3.0, 2, "s")),
            ],
        ),
        (
            "playback",
            vec![
                ("quality", "Preview quality", pick(Quality::ALL)),
                ("use_proxies", "Use small copies", Check),
                ("repeat", "Loop", Check),
                ("stop_returns", "Stop goes back", Check),
                ("scrub_sound", "Sound while scrubbing", Check),
                ("pre_roll", "Play around: before", Number(0.0, 30.0, 1, "s")),
                ("post_roll", "Play around: after", Number(0.0, 30.0, 1, "s")),
                ("cache_mb", "Frame memory", Number(128.0, 16384.0, 0, "MB")),
                ("hardware_decoding", "Hardware decoding", Check),
                ("backend", "Graphics interface", pick(Backend::ALL)),
                ("card", "Graphics card", Text("The fastest one")),
            ],
        ),
        (
            "sound",
            vec![
                ("output", "Play on", Kind::Output),
                ("input", "Microphone", Kind::Input),
                ("volume", "Preview volume", Number(0.0, 100.0, 0, "%")),
                ("meter_scale", "Meter scale", pick(MeterScale::ALL)),
                ("loudness", "Loudness target", Number(-31.0, -6.0, 1, "LUFS")),
                ("count_down", "Count down", Number(0.0, 10.0, 0, "s")),
            ],
        ),
        (
            "captions",
            vec![
                ("model", "Speech model", pick(SpeechModel::ALL)),
                ("language", "Language", pick(&languages)),
                ("max_chars", "Characters per line", Number(8.0, 80.0, 0, "")),
                ("style", "Text style", Text("The plain one")),
            ],
        ),
        (
            "files",
            vec![
                ("project_name", "New project name", Text("Untitled")),
                ("project_folder", "Projects folder", Folder),
                ("import_folder", "Import from", Folder),
                ("export_folder", "Export to", Folder),
                ("proxies", "Small copies for", pick(Proxies::ALL)),
                ("cache_gb", "Cache limit", Number(1.0, 500.0, 0, "GB")),
                ("cache_days", "Keep cached files", Number(0.0, 365.0, 0, "days")),
                ("cache_clear_on_exit", "Empty cache on closing", Check),
            ],
        ),
        (
            "export",
            vec![
                ("after", "When done", pick(AfterExport::ALL)),
                ("chime", "Sound when done", Check),
                ("low_priority", "Run quietly", Check),
                ("encoder", "Video encoder", Text("The fastest one")),
            ],
        ),
    ];
    let make = |(group, rows): (&'static str, Rows)| {
        rows.into_iter().map(move |(field, name, kind)| Item { group, field, name, kind })
    };
    // the lists above borrow their names for the groups only
    groups
        .into_iter()
        .flat_map(|(g, rows)| make((GROUPS.iter().find(|k| k.0 == g).map_or("general", |k| k.0), rows)))
        .collect()
}

/// The sentence that explains a setting.
pub fn help_of(group: &str, field: &str) -> &'static str {
    HELP.iter().find(|h| h.0 == group && h.1 == field).map_or("", |h| h.2.trim())
}

#[derive(Default)]
pub struct Preferences {
    group: usize,
    search: String,
    /// A setting to scroll to and highlight: (group, field).
    jump: Option<(&'static str, &'static str)>,
    lit: Option<(&'static str, &'static str)>,
    /// Devices to play on and to record from, once they were listed.
    devices: Option<Devices>,
    cache: Option<std::sync::Arc<parking_lot::Mutex<Option<u64>>>>,
}

impl Preferences {
    /// Opens at this setting, as from the command search.
    pub fn at(group: &'static str, field: &'static str) -> Preferences {
        let g = GROUPS.iter().position(|g| g.0 == group).unwrap_or(0);
        Preferences { group: g, jump: Some((group, field)), lit: Some((group, field)), ..Default::default() }
    }

    fn gather(&mut self, app: &mut App) {
        if self.devices.is_none() {
            let found = std::sync::Arc::new(parking_lot::Mutex::new((vec![], vec![])));
            self.devices = Some(found.clone());
            app.jobs.quietly(
                move |_| {
                    *found.lock() = (qedit_audio::devices(), qedit_audio::inputs());
                    Ok(())
                },
                |app, _| app.ctx.request_repaint(),
            );
        }
        if self.cache.is_none() {
            self.measure(app, false);
        }
    }

    fn measure(&mut self, app: &mut App, clear: bool) {
        let size = std::sync::Arc::new(parking_lot::Mutex::new(None));
        self.cache = Some(size.clone());
        app.jobs.quietly(
            move |_| {
                if clear {
                    crate::keeping::prune(&paths::cache_dir(), std::time::Duration::ZERO);
                }
                *size.lock() = Some(folder_size(&paths::cache_dir()));
                Ok(())
            },
            |app, _| app.ctx.request_repaint(),
        );
    }
}

fn folder_size(dir: &Path) -> u64 {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter_map(|e| Some((e.path(), e.metadata().ok()?)))
        .map(|(p, m)| if m.is_dir() { folder_size(&p) } else { m.len() })
        .sum()
}

fn value(s: &Settings) -> Value {
    serde_json::to_value(s).expect("plain data")
}

/// Puts `v` into one field; a value the field can't take changes nothing.
pub fn put(app: &mut App, group: &str, field: &str, v: Value) {
    let mut all = value(&app.settings);
    all[group][field] = v;
    match serde_json::from_value(all) {
        Ok(s) => app.settings = s,
        Err(e) => log::error!("setting {group}.{field}: {e}"),
    }
}

impl Dialog for Preferences {
    fn title(&self) -> Cow<'static, str> {
        "Preferences".into()
    }
    fn width(&self) -> f32 {
        860.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        self.gather(app);
        let items = items();
        let (now, usual) = (value(&app.settings), value(&Settings::default()));
        let changed = |i: &Item| now[i.group][i.field] != usual[i.group][i.field];
        let r = w::search_field(ui, &mut self.search, "Search all settings");
        if r.changed() {
            self.lit = None;
        }
        let needle = self.search.trim().to_lowercase();
        let found = |i: &Item| {
            let group = GROUPS.iter().find(|g| g.0 == i.group).map_or("", |g| g.1);
            let text = format!("{group} {} {}", i.name, help_of(i.group, i.field)).to_lowercase();
            needle.split_whitespace().all(|word| text.contains(word))
        };
        ui.add_space(8.0);
        let height = (ui.ctx().content_rect().height() - 220.0).clamp(160.0, 560.0);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let (left, right) = w::cut_left(area, 150.0);
        w::at(ui, left, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (n, (id, name)) in GROUPS.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(140.0, t.row + 2.0), Sense::click());
                let here = needle.is_empty() && self.group == n;
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, here, *name));
                let back = if here {
                    t.selected()
                } else if r.hovered() {
                    t.hover
                } else {
                    t.popup
                };
                ui.painter().rect_filled(rect, theme::RADIUS, back);
                let text = rect.shrink2(vec2(10.0, 0.0));
                w::text_in(ui.painter(), text, *name, theme::body(), t.text, Align::Min);
                if items.iter().any(|i| i.group == *id && changed(i)) {
                    ui.painter().circle_filled(text.right_center(), 2.5, t.accent);
                }
                if r.clicked() {
                    (self.group, self.lit) = (n, None);
                    self.search.clear();
                }
            }
        });
        let shown: Vec<&Item> = items
            .iter()
            .filter(|i| if needle.is_empty() { i.group == GROUPS[self.group].0 } else { found(i) })
            .collect();
        w::at(ui, right.with_min_x(right.left() + 10.0), |ui| {
            let id = ("preferences", self.group, needle.is_empty());
            ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if shown.is_empty() {
                    w::empty(ui, Icon::Search, "No such setting", "Try another word.", None);
                }
                let mut group = "";
                for i in &shown {
                    if !needle.is_empty() && group != i.group {
                        group = i.group;
                        let name = GROUPS.iter().find(|g| g.0 == group).map_or("", |g| g.1);
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(name).font(theme::bold(12.5)).color(t.text));
                    }
                    self.row(
                        app,
                        ui,
                        i,
                        &now[i.group][i.field],
                        changed(i).then(|| usual[i.group][i.field].clone()),
                    );
                }
                if needle.is_empty() {
                    self.extras(app, ui, GROUPS[self.group].0);
                }
            });
        });
        let group = GROUPS[self.group].0;
        let reset = format!("Reset {}", GROUPS[self.group].1.to_lowercase());
        match buttons(ui, "Close", true, &["Export…", "Import…", "Reset all", &reset]) {
            Some(0) => return false,
            Some(1) => export(app),
            Some(2) => import(app),
            Some(3) => {
                let text = "Every setting goes back to how q-edit came. Shortcuts stay.";
                app.open(Ask::new("Reset all settings?", text).button("Reset", |app| {
                    let keys = std::mem::take(&mut app.settings.shortcuts);
                    app.settings = Settings { shortcuts: keys, ..Default::default() };
                }));
            }
            Some(4) => {
                for i in items.iter().filter(|i| i.group == group) {
                    put(app, group, i.field, usual[group][i.field].clone());
                }
            }
            _ => {}
        }
        true
    }
}

impl Preferences {
    /// One line: name and explanation at the left, the control and the reset button at the right.
    fn row(&mut self, app: &mut App, ui: &mut Ui, i: &Item, now: &Value, usual: Option<Value>) {
        let t = theme(ui);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 42.0), Sense::hover());
        if self.jump == Some((i.group, i.field)) {
            ui.scroll_to_rect(rect, Some(Align::Center));
            self.jump = None;
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        if self.lit == Some((i.group, i.field)) {
            ui.painter().rect_filled(rect, theme::RADIUS, t.selected());
        } else if r.contains_pointer() {
            ui.painter().rect_filled(rect, theme::RADIUS, t.hover.gamma_multiply(0.5));
        }
        let inner = rect.shrink2(vec2(8.0, 3.0));
        let (end, rest) = w::cut_right(inner, 24.0);
        let (control, text) = w::cut_right(rest.with_max_x(rest.right() - 6.0), 230.0);
        let (top, bottom) = w::cut_top(text, 19.0);
        w::text_in(ui.painter(), top, i.name, theme::body(), t.text, Align::Min);
        if usual.is_some() {
            let x = top.left() + w::text_width(ui.painter(), i.name, theme::body()) + 8.0;
            ui.painter().circle_filled(egui::pos2(x, top.center().y), 2.5, t.accent);
        }
        let help = help_of(i.group, i.field);
        w::text_in(
            ui.painter(),
            bottom.with_max_x(bottom.right() - 8.0),
            help,
            theme::small(),
            t.dim,
            Align::Min,
        );
        ui.interact(text, ui.scope_id().with((i.group, i.field, "help")), Sense::hover()).on_hover_text(help);
        let mut set = None;
        w::at(ui, control, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                set = self.control(app, ui, i, now);
            });
        });
        if let Some(usual) = usual {
            w::at(ui, end, |ui| {
                ui.centered_and_justified(|ui| {
                    if IconBtn::new(Icon::Reset, &format!("Reset {}", i.name)).small().show(ui).clicked() {
                        set = Some(usual);
                    }
                });
            });
        }
        if let Some(v) = set {
            put(app, i.group, i.field, v);
        }
    }

    /// The control of a setting; returns the new value when it was changed.
    fn control(&mut self, app: &mut App, ui: &mut Ui, i: &Item, now: &Value) -> Option<Value> {
        let text = now.as_str().unwrap_or("").to_owned();
        match &i.kind {
            Kind::Check => {
                let mut on = now.as_bool().unwrap_or(false);
                w::switch(ui, &mut on, i.name).changed().then_some(Value::from(on))
            }
            Kind::Pick(all) => {
                let at = all.iter().position(|a| a.0 == *now);
                let current = at.map_or_else(|| text.clone(), |n| all[n].1.clone());
                let combo = w::Combo::new(&current).name(i.name).width(200.0);
                combo.show(ui, at, all.len(), |n| all[n].1.clone()).map(|n| all[n].0.clone())
            }
            &Kind::Number(min, max, decimals, unit) => {
                let mut v = now.as_f64().unwrap_or(min);
                let meta = qedit_core::Meta {
                    decimals,
                    step: 10f64.powi(-(decimals as i32)),
                    ..w::number(min, min, max)
                };
                let e = w::NumberField::new(&mut v, &meta).name(i.name).unit(unit).width(90.0).show(ui);
                let v = v.clamp(min, max);
                e.changed.then(|| if decimals == 0 { Value::from(v.round() as i64) } else { Value::from(v) })
            }
            Kind::Color => {
                let mut c: Color = serde_json::from_value(now.clone()).unwrap_or(Color::rgb(0, 0, 0));
                let e = w::swatch(ui, &mut c, i.name, false);
                e.changed.then(|| serde_json::to_value(c).unwrap_or_default())
            }
            Kind::Text(hint) => {
                let mut s = text;
                let r = w::text_field_sized(ui, &mut s, hint, 200.0);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, i.name));
                r.changed().then_some(Value::from(s))
            }
            Kind::Folder => {
                let (group, field) = (i.group, i.field);
                if Btn::new("Browse…").small().show(ui).clicked() {
                    app.ask_folder("settings", i.name, move |app, f| {
                        put(app, group, field, serde_json::to_value(f).unwrap_or_default());
                    });
                }
                let shown = if text.is_empty() { "Not set".to_owned() } else { short_path(&text) };
                let r = ui.add(egui::Label::new(egui::RichText::new(shown).color(theme(ui).dim)).truncate());
                if !text.is_empty() {
                    r.on_hover_text(text);
                }
                None
            }
            Kind::Output | Kind::Input => {
                let found = self.devices.as_ref().map(|d| d.lock().clone()).unwrap_or_default();
                let mut all = vec![String::new()];
                all.extend(if matches!(i.kind, Kind::Output) { found.0 } else { found.1 });
                if !all.contains(&text) {
                    all.push(text.clone());
                }
                let named = |n: usize| {
                    if all[n].is_empty() { "The one Windows uses".to_owned() } else { all[n].clone() }
                };
                let at = all.iter().position(|a| *a == text);
                let current = named(at.unwrap_or(0));
                let combo = w::Combo::new(&current).name(i.name).width(220.0);
                combo.show(ui, at, all.len(), named).map(|n| Value::from(all[n].clone()))
            }
        }
    }

    /// What belongs to a group and isn't a setting.
    fn extras(&mut self, app: &mut App, ui: &mut Ui, group: &str) {
        ui.add_space(8.0);
        if group == "files" {
            let size = self.cache.as_ref().and_then(|c| *c.lock());
            let text = size.map_or_else(|| "Measuring…".into(), bytes);
            w::row(ui, "Cache on the disk", |ui| {
                ui.label(text);
                if Btn::new("Clear").small().show(ui).clicked() {
                    self.measure(app, true);
                }
                if Btn::new("Open folder").small().show(ui).clicked() {
                    crate::window::open_folder(&paths::cache_dir());
                }
            });
        }
        if group == "playback" {
            let s = &app.status;
            if !s.card.is_empty() {
                w::note(ui, &format!("Drawing with {} through {}.", s.card, s.backend));
            }
            w::note(ui, "Another card or interface is used from the next start on.");
        }
    }
}

/// The last two parts of a long path.
fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    if parts.len() <= 3 { path.to_owned() } else { format!("…\\{}", parts[parts.len() - 2..].join("\\")) }
}

const KINDS: &[(&str, &[&str])] = &[("q-edit settings", &["json"])];

fn export(app: &mut App) {
    app.ask_save("settings", "Export settings", KINDS, "q-edit settings.json", |app, f| {
        match serde_json::to_vec_pretty(&app.settings)
            .map_err(std::io::Error::other)
            .and_then(|t| paths::write_file(&f, &t))
        {
            Ok(()) => app.toasts.good("Settings exported"),
            Err(e) => {
                log::error!("exporting settings: {e}");
                app.toasts.error("The file couldn't be written. Try another folder.");
            }
        }
    });
}

fn import(app: &mut App) {
    app.ask_open("settings", "Import settings", KINDS, |app, files| {
        let Some(f): Option<PathBuf> = files.into_iter().next() else { return };
        app.jobs.quietly(
            move |_| Ok(std::fs::read_to_string(f)?),
            |app, text| match text
                .ok()
                .filter(|t| serde_json::from_str::<Value>(t).is_ok_and(|v| v.is_object()))
            {
                Some(t) => {
                    app.settings = lenient(&t);
                    app.toasts.good("Settings imported");
                }
                None => app.toasts.error("That file holds no q-edit settings."),
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn every_setting_is_in_the_window_once_and_can_be_changed() {
        let all = items();
        assert_eq!(all.len(), HELP.len());
        let mut app = testing::app(testing::sample());
        let usual = value(&Settings::default());
        for h in HELP {
            let i = all.iter().filter(|i| i.group == h.0 && i.field == h.1).collect::<Vec<_>>();
            assert_eq!(i.len(), 1, "{}.{}", h.0, h.1);
            // putting back what is there is accepted by the field
            put(&mut app, h.0, h.1, usual[h.0][h.1].clone());
            if let Kind::Pick(values) = &i[0].kind {
                for v in values {
                    put(&mut app, h.0, h.1, v.0.clone());
                    assert_eq!(value(&app.settings)[h.0][h.1], v.0, "{}.{}", h.0, h.1);
                }
            }
        }
    }
}
