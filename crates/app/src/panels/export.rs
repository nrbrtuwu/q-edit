//! The export page: what the video is for (presets), what it will look like, and every setting behind it.
mod frame;
mod options;

use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::overlay::{self, Ask, Dialog};
use crate::panels::{Action, queue};
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn, MenuItem};
use crate::status::bytes;
use egui::{Align, Rect, Sense, Ui, vec2};
use qedit_core::{Project, Sequence, Time, clock};
use qedit_engine::export::{self as ex, Format, Preset, Range, Settings, Task};
use qedit_media::Encoder;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Id of the preset the settings started from.
    pub preset: String,
    pub settings: Settings,
    /// Presets people saved themselves; `q-edit render --preset` finds them here.
    pub own: Vec<Preset>,
    /// Ids of presets the same video is exported with, too.
    pub also: Vec<String>,
    pub range: Range,
    /// All settings are shown, not only the usual ones.
    pub more: bool,
    /// Where files go; None = as the preferences say.
    pub folder: Option<PathBuf>,
    /// The file's name without its ending; empty = the project's.
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    name_of: String,
    /// Which encoders work here is known.
    #[serde(skip)]
    ready: bool,
    #[serde(skip)]
    asked: bool,
    #[serde(skip)]
    view: frame::View,
}

impl Default for State {
    fn default() -> State {
        let p = &ex::presets()[0];
        State {
            preset: p.id.clone(),
            settings: p.settings.clone(),
            own: vec![],
            also: vec![],
            range: Range::Marked,
            more: false,
            folder: None,
            name: String::new(),
            name_of: String::new(),
            ready: false,
            asked: false,
            view: Default::default(),
        }
    }
}

impl State {
    fn find(&self, id: &str) -> Option<&Preset> {
        ex::presets().iter().chain(&self.own).find(|p| p.id == id)
    }
    /// What a preset sets; what belongs to this one video stays.
    fn with(&self, p: &Preset) -> Settings {
        let (title, timecode) = (self.settings.title.clone(), self.settings.timecode.clone());
        Settings { title, timecode, ..p.settings.clone() }
    }
    /// Takes the settings of a preset.
    pub fn choose(&mut self, id: &str) {
        if let Some(s) = self.find(id).map(|p| self.with(p)) {
            self.settings = s;
            self.preset = id.into();
            self.also.retain(|a| a != id);
        }
    }
    /// The settings differ from the preset they started from.
    fn changed(&self) -> bool {
        self.find(&self.preset).is_none_or(|p| self.with(p) != self.settings)
    }
    fn preset_name(&self) -> String {
        self.find(&self.preset).map_or_else(|| "Own settings".into(), |p| p.name.clone())
    }
}

/// What an export of these settings will be.
struct Plan {
    from: Time,
    to: Time,
    frame: ex::Frame,
    fps: qedit_core::Fps,
    bytes: u64,
    encoder: Option<Encoder>,
}

fn plan(app: &App, s: &Settings) -> Plan {
    let seq = app.ed.project().seq();
    let (from, to) = app.ui.export.range.of(seq, app.sel.clips.as_slice());
    let dur = to - from;
    let frame = s.frame(seq, dur);
    let encoder = (app.ui.export.ready && !s.format.video().is_empty())
        .then(|| s.encoders(frame.width, frame.height, &app.settings.export.encoder).first().copied())
        .flatten();
    Plan { from, to, frame, fps: s.fps(seq), bytes: s.estimate(seq, dur, encoder), encoder }
}

/// "MP4, H.264, 1920 x 1080, 30 fps"
fn describe(s: &Settings, p: &Plan) -> String {
    let format = s.format.name().split(" (").next().unwrap_or_default();
    if s.format.sound_only() {
        return s.audio().map_or(format.into(), |a| format!("{format}, {}", a.name()));
    }
    let codec = if s.format.video().is_empty() { String::new() } else { format!(", {}", s.codec.name()) };
    format!("{format}{codec}, {} x {}, {} fps", p.frame.width, p.frame.height, p.fps.label())
}

fn folder(app: &App) -> PathBuf {
    let beside = || app.file.as_ref().and_then(|f| f.parent()).map(Path::to_path_buf);
    let videos = || PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos");
    let e = &app.ui.export;
    e.folder.clone().or_else(|| app.settings.files.export_folder.clone()).or_else(beside).unwrap_or_else(videos)
}

/// A name Windows allows.
fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c }).collect();
    let name = name.trim().trim_end_matches('.').to_owned();
    if name.is_empty() { "Untitled".into() } else { name }
}

fn file(dir: &Path, name: &str, format: Format) -> PathBuf {
    let ext = format.ext();
    dir.join(if ext.is_empty() { name.to_owned() } else { format!("{name}.{ext}") })
}

/// Everything that is exported now: (name, what it will be, task).
fn tasks(app: &App) -> Vec<(String, String, Task)> {
    let e = &app.ui.export;
    let (dir, name) = (folder(app), clean(&e.name));
    let mut all = vec![(name.clone(), e.settings.clone())];
    for p in e.also.iter().filter_map(|id| e.find(id)) {
        all.push((format!("{name} - {}", clean(&p.name)), e.with(p)));
    }
    let mut out: Vec<(String, String, Task)> = vec![];
    for (name, settings) in all {
        let p = plan(app, &settings);
        // never two of them into the same file
        let used = |path: &Path| app.ui.queue.takes(path) || out.iter().any(|(_, _, t)| t.path == path);
        let mut path = file(&dir, &name, settings.format);
        let mut n = 2;
        while used(&path) {
            path = file(&dir, &format!("{name} ({n})"), settings.format);
            n += 1;
        }
        let about = describe(&settings, &p);
        let task = Task {
            project: app.ed.project().clone(),
            sequence: app.ed.project().active,
            from: p.from,
            to: p.to,
            settings,
            path,
            prefer: app.settings.export.encoder.clone(),
            background: app.settings.export.low_priority,
            sounds: None,
        };
        out.push((task.path.file_name().unwrap_or_default().to_string_lossy().into_owned(), about, task));
    }
    out
}

/// A name for a file that is there already: "film (2).mp4".
fn free(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let made = |n: u32| path.with_file_name(format!("{stem} ({n}){ext}"));
    (2..).map(made).find(|p| !p.exists()).unwrap_or_else(|| path.into())
}

fn go(app: &mut App, start: bool) {
    fit_name(app);
    let all = tasks(app);
    let there: Vec<&str> = all.iter().filter(|t| t.2.path.is_file()).map(|t| t.0.as_str()).collect();
    if there.is_empty() {
        return send(app, all, start);
    }
    let title = if let [one] = there[..] { format!("Replace {one}?") } else { format!("Replace {} files?", there.len()) };
    let text = format!("{} is already in that folder.", there.join(", "));
    let (replace, both) = (all.clone(), all);
    app.open(
        Ask::new(title, text).button("Replace", move |app| send(app, replace, start)).button("Keep both", move |app| {
            let mut all = both;
            for (name, _, t) in &mut all {
                if t.path.exists() {
                    t.path = free(&t.path);
                    *name = t.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                }
            }
            send(app, all, start);
        }),
    );
}

fn send(app: &mut App, all: Vec<(String, String, Task)>, start: bool) {
    for (name, about, task) in all {
        queue::add(app, name, about, task, start);
    }
}

/// Suggests the project's name until somebody types another one.
fn fit_name(app: &mut App) {
    let of = app.name();
    let e = &mut app.ui.export;
    if e.name_of != of || e.name.is_empty() && !e.asked {
        e.name = of.clone();
        e.name_of = of;
    }
}

/// What people should know before they start.
fn warnings(p: &Project, seq: &Sequence, s: &Settings, plan: &Plan) -> Vec<String> {
    let mut out = vec![];
    let used = |id| seq.clips().any(|(_, c)| c.on && c.media() == Some(id));
    let missing = p.media.iter().filter(|m| m.offline && used(m.id)).count();
    if missing > 0 {
        let files = if missing == 1 { "A file is".into() } else { format!("{missing} files are") };
        out.push(format!("{files} missing. Their clips are red pictures in the video."));
    }
    let dur = plan.to - plan.from;
    if matches!(s.format, Format::Gif | Format::Webp) && dur > Time::from_secs(30.0) {
        out.push("Long loops get very big. Mark a shorter part, or make an MP4.".into());
    }
    if let ex::Goal::Megabytes(_) = s.goal
        && plan.frame.width.min(plan.frame.height) < 360
        && !s.format.video().is_empty()
    {
        out.push("That is very little for this length: the picture gets small and blurry.".into());
    }
    if s.captions.as_file() && qedit_core::subtitles::cues_of(seq).is_empty() {
        out.push("There are no captions for an .srt file.".into());
    }
    if !s.timecode.is_empty() && !ex::is_timecode(&s.timecode) {
        out.push("The timecode should look like 01:00:00:00.".into());
    }
    out
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    if app.start.is_some() {
        return;
    }
    if app.ed.project().seq().end() <= Time::ZERO {
        let text = "Put something on the timeline first. Then choose here what the video is for.";
        return commands::empty(ui, app, Icon::Export, "Nothing to export yet", text, "import");
    }
    if !app.ui.export.asked {
        app.ui.export.asked = true;
        app.jobs.quietly(|_| Ok(qedit_media::encoders().len()), |app, _| app.ui.export.ready = true);
    }
    fit_name(app);
    let t = theme(ui);
    let s = app.ui.export.settings.clone();
    let now = plan(app, &s);
    let all = ui.max_rect();
    let warn = warnings(app.ed.project(), app.ed.project().seq(), &s, &now);
    let (foot, rest) = w::cut_bottom(all, 46.0);
    let (lines, rest) = w::cut_bottom(rest, warn.len() as f32 * 22.0);
    // the picture goes first when it gets narrow, then the list of presets
    let width = all.width();
    let left = if width > 560.0 { 212.0 } else { 0.0 };
    let right = if width > 900.0 { 330.0f32.min(width * 0.3) } else { width - left };
    let (list, rest) = w::cut_left(rest, left);
    let (side, middle) = w::cut_right(rest, right);
    if left > 0.0 {
        w::at(ui, list, |ui| presets(app, ui));
        ui.painter().vline(list.right(), list.y_range(), (1.0, t.line_soft));
    }
    if middle.width() > 200.0 {
        w::at(ui, middle, |ui| frame::show(app, ui, &now));
        ui.painter().vline(side.left(), side.y_range(), (1.0, t.line_soft));
    }
    w::at(ui, side, |ui| options::show(app, ui, &now, left == 0.0));
    for (i, text) in warn.iter().enumerate() {
        let line = Rect::from_min_size(lines.min + vec2(12.0, i as f32 * 22.0), vec2(lines.width() - 24.0, 22.0));
        let (icon, rest) = w::cut_left(line, 20.0);
        w::icon_at(ui.painter(), Icon::Warning, Rect::from_center_size(icon.left_center() + vec2(7.0, 0.0), vec2(14.0, 14.0)), t.warn);
        w::text_in(ui.painter(), rest, text.as_str(), theme::small(), t.warn, Align::Min);
    }
    ui.painter().hline(foot.x_range(), foot.top(), (1.0, t.line));
    w::at(ui, foot.shrink2(vec2(12.0, 0.0)), |ui| bottom(app, ui, &s, &now));
}

/// The presets by purpose. The boxes choose more of them for the same video.
fn presets(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let own = app.ui.export.own.clone();
    let mut group = String::new();
    let mut act = None;
    w::body(ui, "presets", |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for p in ex::presets().iter().chain(&own) {
            if p.group != group {
                group = p.group.clone();
                ui.add_space(if ui.cursor().top() > ui.min_rect().top() + 4.0 { 9.0 } else { 0.0 });
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                w::text_in(ui.painter(), r.shrink2(vec2(6.0, 0.0)), group.as_str(), theme::small(), t.faint, Align::Min);
            }
            let e = &app.ui.export;
            let (on, also) = (e.preset == p.id, e.also.contains(&p.id));
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), t.row + 2.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &p.name));
            let fill = if on { t.selected() } else { w::react(ui, &r, t.panel, t.hover, t.pressed) };
            ui.painter().rect_filled(rect, theme::RADIUS, fill);
            w::focus_ring(ui, &r, rect, theme::RADIUS);
            let (tick, rest) = w::cut_right(rect.shrink2(vec2(6.0, 0.0)), 22.0);
            let color = if on || also { t.text } else { t.dim };
            w::text_in(ui.painter(), rest, p.name.as_str(), theme::body(), color, Align::Min);
            let r = w::tip(r, &p.name, "", &p.about);
            if r.clicked() {
                act = Some((p.id.clone(), 'c'));
            }
            let near = ui.rect_contains_pointer(rect) || also;
            if !on && near {
                let mut v = also;
                let c = w::at(ui, tick, |ui| w::check(ui, &mut v, ""));
                let name = format!("Also {}", p.name);
                c.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, v, &name));
                if w::tip(c, "Export this one, too", "", "Makes several files of the video in one go.").clicked() {
                    act = Some((p.id.clone(), 'a'));
                }
            }
            if own.iter().any(|o| o.id == p.id) {
                r.context_menu(|ui| {
                    if MenuItem::new("Overwrite with these settings").icon(Icon::Save).show(ui).clicked() {
                        act = Some((p.id.clone(), 'o'));
                    }
                    if MenuItem::new("Delete preset").icon(Icon::Trash).danger().show(ui).clicked() {
                        act = Some((p.id.clone(), 'd'));
                    }
                });
            }
        }
    });
    let e = &mut app.ui.export;
    match act {
        Some((id, 'c')) => e.choose(&id),
        Some((id, 'a')) if e.also.contains(&id) => e.also.retain(|a| *a != id),
        Some((id, 'a')) => e.also.push(id),
        Some((id, 'o')) => {
            let s = own_settings(&e.settings);
            e.own.iter_mut().filter(|p| p.id == id).for_each(|p| p.settings = s.clone());
            e.preset = id;
        }
        Some((id, _)) => {
            e.own.retain(|p| p.id != id);
            e.also.retain(|a| *a != id);
        }
        None => {}
    }
}

/// What of the settings belongs into a preset.
fn own_settings(s: &Settings) -> Settings {
    Settings { title: String::new(), timecode: String::new(), ..s.clone() }
}

/// Where the file goes, what it will be, and the buttons.
fn bottom(app: &mut App, ui: &mut Ui, s: &Settings, now: &Plan) {
    let t = theme(ui);
    let files = 1 + app.ui.export.also.len();
    ui.horizontal_centered(|ui| {
        let dir = folder(app);
        if IconBtn::new(Icon::Folder, "Choose the folder").help(&dir.display().to_string()).show(ui).clicked() {
            app.ask_folder("export", "Export to", |app, dir| app.ui.export.folder = Some(dir));
        }
        let name = w::text_field_sized(ui, &mut app.ui.export.name, "File name", 190.0);
        w::tip(name, "File name", "", &dir.display().to_string());
        let ext = if s.format.ext().is_empty() { "a folder".into() } else { format!(".{}", s.format.ext()) };
        ui.colored_label(t.dim, ext);
        w::right(ui, |ui| {
            let text = if files > 1 { format!("Export {files} files") } else { "Export".into() };
            let (keys, more) = (app.keys.label("export-now").to_owned(), app.keys.label("export-queue").to_owned());
            if Btn::new(&text).icon(Icon::Export).primary().keys(&keys).help("Starts now; you can go on editing.").show(ui).clicked() {
                app.run("export-now");
            }
            let help = "Puts it at the end of the queue, to be started later.";
            if Btn::new("Add to queue").keys(&more).help(help).show(ui).clicked() {
                app.run("export-queue");
            }
            ui.add_space(8.0);
            let about = if s.goal_is_exact() { "up to" } else { "about" };
            let mut facts = vec![format!("{} long", clock(now.to - now.from)), format!("{about} {}", bytes(now.bytes))];
            if let Some(e) = now.encoder {
                facts.push(e.runs_on().into());
            }
            let room = ui.available_rect_before_wrap();
            w::text_in(ui.painter(), room, facts.join("   "), theme::small(), t.dim, Align::Max);
        });
    });
}

trait Exact {
    fn goal_is_exact(&self) -> bool;
}
impl Exact for Settings {
    fn goal_is_exact(&self) -> bool {
        matches!(self.goal, ex::Goal::Megabytes(_)) && !self.format.video().is_empty()
    }
}

/// Asks for the name of a new preset.
struct SavePreset {
    name: String,
}

impl Dialog for SavePreset {
    fn title(&self) -> Cow<'static, str> {
        "Save as preset".into()
    }
    fn width(&self) -> f32 {
        360.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        w::row(ui, "Name", |ui| w::text_field(ui, &mut self.name, "What it is for").request_focus());
        let name = self.name.trim().to_owned();
        let taken = ex::presets().iter().any(|p| p.name.eq_ignore_ascii_case(&name) || p.id == name);
        if taken {
            w::note(ui, "One of the built-in presets has this name.");
        }
        match overlay::buttons(ui, "Save", !name.is_empty() && !taken, &["Cancel"]) {
            Some(0) => {
                let e = &mut app.ui.export;
                let settings = own_settings(&e.settings);
                e.own.retain(|p| p.name != name);
                let about = "Your own preset.".into();
                e.own.push(Preset { id: name.clone(), name: name.clone(), group: "Your own".into(), about, settings });
                e.preset = name;
                false
            }
            None => true,
            _ => false,
        }
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "export-preset");
}

fn any(app: &App) -> bool {
    app.start.is_none() && app.ed.project().seq().end() > Time::ZERO
}

fn save_frame(app: &mut App) {
    let name = format!("{} {}.png", clean(&app.name()), clock(app.playhead).replace(':', "."));
    let kinds: &[(&str, &[&str])] = &[("PNG picture", &["png"]), ("JPEG picture", &["jpg"])];
    let (p, t) = (app.ed.project().clone(), app.playhead);
    app.ask_save("export", "Save this picture", kinds, &name, move |app, path| {
        let to = path.clone();
        let work = move |_: &crate::jobs::Job| {
            let f = Settings::default().frame(p.seq(), Time::SECOND);
            ex::save_picture(ex::still(&p, p.active, t, &f, false)?, &to)
        };
        app.jobs.start("Saving a picture", work, move |app, r| match r {
            Ok(()) => app.toasts.with(overlay::Tone::Good, "Saved the picture", "Show in folder", move |_| {
                crate::window::show_in_folder(&path)
            }),
            Err(e) => app.toasts.error(format!("The picture couldn't be saved. {e}")),
        });
    });
}

fn copy_chapters(app: &mut App) {
    let seq = app.ed.project().seq();
    let (from, to) = app.ui.export.range.of(seq, app.sel.clips.as_slice());
    let lines: Vec<String> =
        ex::chapters(seq, from, to).into_iter().map(|(t, name)| format!("{} {name}", clock(t))).collect();
    app.ctx.copy_text(lines.join("\n"));
    app.toasts.good(format!("Copied {} chapters. Paste them into the description on YouTube.", lines.len()));
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "export",
        name: "Export…",
        help: "Makes a video file of the timeline.",
        menu: "File",
        at: 300,
        icon: Some(Icon::Export),
        keys: &["Ctrl+E"],
        on: any,
        run: |app| app.dock.show_workspace("Export"),
        ..Cmd::NEW
    },
    Cmd {
        id: "export-now",
        name: "Export with the last settings",
        help: "Starts at once, with what is chosen on the export page.",
        menu: "File",
        at: 301,
        keys: &["Ctrl+Shift+E"],
        on: any,
        run: |app| go(app, true),
        ..Cmd::NEW
    },
    Cmd {
        id: "export-queue",
        name: "Add to the export queue",
        help: "Keeps the timeline as it is now, to be exported later together with others.",
        menu: "File",
        at: 302,
        icon: Some(Icon::Queue),
        on: any,
        run: |app| go(app, false),
        ..Cmd::NEW
    },
    Cmd {
        id: "export-preset",
        name: "Save export settings as preset…",
        help: "Gives the settings of the export page a name.",
        menu: "File",
        at: 310,
        icon: Some(Icon::Save),
        on: any,
        run: |app| app.open(SavePreset { name: String::new() }),
        ..Cmd::NEW
    },
    Cmd {
        id: "export-frame",
        name: "Save this picture…",
        help: "Saves what is at the playhead as PNG or JPEG, in full size.",
        menu: "File",
        at: 320,
        icon: Some(Icon::Camera),
        on: any,
        run: save_frame,
        ..Cmd::NEW
    },
    Cmd {
        id: "export-chapters",
        name: "Copy chapters as text",
        help: "The markers with their times, as YouTube wants them in the description of a video.",
        menu: "File",
        at: 321,
        on: |app| any(app) && !app.ed.project().seq().markers.is_empty(),
        run: copy_chapters,
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn several_files_get_names_of_their_own() {
        let mut app = testing::app(testing::sample());
        app.start = None;
        let dir = tempfile::tempdir().unwrap();
        app.ui.export.folder = Some(dir.path().into());
        app.ui.export.name = "My film: part 1?".into();
        app.ui.export.name_of = app.name();
        app.ui.export.choose("youtube-1080p");
        app.ui.export.also = vec!["vertical".into(), "gif".into()];
        app.ui.export.settings.title = "Trip".into();
        let all = tasks(&app);
        let names: Vec<_> = all.iter().map(|t| t.0.as_str()).collect();
        let want = ["My film- part 1-.mp4", "My film- part 1- - Shorts, TikTok, Reels.mp4", "My film- part 1- - GIF.gif"];
        assert_eq!(names, want);
        assert!(all.iter().all(|t| t.2.settings.title == "Trip"));
        assert_eq!(all[1].1, "MP4, H.264, 1080 x 1920, 30 fps");
        assert_eq!(free(&dir.path().join("a.b.mp4")), dir.path().join("a.b (2).mp4"));
    }

    #[test]
    fn presets_remember_changes() {
        let mut s = State::default();
        assert!(!s.changed());
        s.choose("gif");
        s.settings.title = "x".into(); // belongs to the video
        assert!(!s.changed() && s.settings.format == Format::Gif);
        s.settings.goal = ex::Goal::Quality(10);
        assert!(s.changed());
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(serde_json::from_value::<State>(json).unwrap().settings, s.settings);
    }

    #[test]
    fn warnings_come_before_the_export() {
        let mut p = testing::sample();
        let s = Settings::for_format(Format::Gif);
        let text = |p: &Project| {
            let q = p.seq();
            let (from, to) = (Time::ZERO, Time::from_secs(40.0));
            let plan = Plan { from, to, frame: s.frame(q, to), fps: q.fps, bytes: 0, encoder: None };
            warnings(p, q, &s, &plan)
        };
        assert_eq!(text(&p).len(), 1);
        p.media[0].offline = true;
        assert!(text(&p)[0].starts_with("A file is missing"));
    }
}
