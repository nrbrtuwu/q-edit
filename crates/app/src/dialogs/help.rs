//! Help for people who are new: the tour at the first start, what is new after an update, tips, reporting a problem.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::overlay::{Dialog, buttons};
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Sense, Ui, vec2};
use std::borrow::Cow;

/// The five steps of the tour: icon, title, text.
const STEPS: &[(Icon, &str, &str)] = &[
    (
        Icon::Import,
        "Bring your files in",
        "Drop videos, pictures and sound on the window, or press Ctrl+I. They stay where they are on the disk; q-edit only reads them.",
    ),
    (
        Icon::Timeline,
        "Build on the timeline",
        "Drag media down to the timeline. Drag a clip's edge to trim it, and press Ctrl+B to split at the playhead.",
    ),
    (
        Icon::Play,
        "Watch it",
        "Space plays and stops. J, K and L play backwards, stop and play faster. The mouse wheel scrolls the timeline, with Ctrl it zooms.",
    ),
    (
        Icon::Inspector,
        "Change how it looks and sounds",
        "Select a clip and use the inspector: size, position, colour, volume and more. Effects and titles are dragged onto clips.",
    ),
    (
        Icon::Export,
        "Export",
        "Export, at the top right, writes the finished video. Ctrl+K finds anything else: type what you want to do.",
    ),
];

/// What changed, newest version first. Shown once after an update.
const NEW: &[&str] = &[
    "Sliders follow the mouse all the way again (3.1.1).",
    "Speed curves: the speed of a clip changes within it. Drag the points on the clip or in the inspector.",
    "Edits to music: q-edit finds the beat, and Add > Cut to the beat makes a whole edit from your clips and a song.",
    "Smooth slow motion with optical flow, and motion blur.",
    "Masks that follow what moves, and text behind a person.",
    "18 effects, 18 transitions, looks for edits, and your own presets.",
    "Sound styles such as slowed + reverb, and a panel with whooshes, impacts and risers.",
    "Clip > Split at every shot finds the cuts in a video.",
];

/// Shown one at a time in the status bar while the mouse rests on nothing.
const TIPS: &[&str] = &[
    "Ctrl+K finds every command, setting and clip.",
    "Hold Shift while dragging to turn snapping off for that drag.",
    "Press M while playing to mark a place.",
    "Double click a track's lower edge or drag it to change its height.",
    "F1 shows the shortcuts, and lets you change them.",
    "Space plays; J, K and L shuttle.",
    "Ctrl+Shift+K makes an edit from your clips, cut to the beat of a song.",
    "Alt+R adds a point to the speed curve of a clip, at the playhead.",
];

/// The tip of this half minute, if people want tips and a project is open.
pub(crate) fn status_tip(app: &App) -> Option<String> {
    let on = app.settings.general.tips && app.start.is_none();
    on.then(|| {
        let n = (app.ctx.input(|i| i.time) / 30.0) as usize;
        format!("Tip: {}", TIPS[n % TIPS.len()])
    })
}

/// At the start: the tour the very first time, else what is new after an update.
pub(crate) fn greet(app: &mut App) {
    let before = std::mem::replace(&mut app.memory.version, crate::VERSION.into());
    if !app.memory.toured {
        app.open(Tour::default());
    } else if app.settings.general.whats_new && !before.is_empty() && before != crate::VERSION {
        app.open(WhatsNew);
    }
}

#[derive(Default)]
pub struct Tour {
    at: usize,
}

impl Dialog for Tour {
    fn title(&self) -> Cow<'static, str> {
        "Welcome to q-edit".into()
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        // closed by any way counts as seen
        app.memory.toured = true;
        let (icon, title, text) = STEPS[self.at];
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
        w::icon_at(
            ui.painter(),
            icon,
            egui::Rect::from_center_size(head.center(), vec2(40.0, 40.0)),
            t.accent,
        );
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new(title).font(theme::bold(15.0)).color(t.text));
            ui.add_space(4.0);
            ui.allocate_ui(vec2(ui.available_width(), 60.0), |ui| {
                ui.set_min_height(60.0);
                ui.add(egui::Label::new(egui::RichText::new(text).color(t.dim)).wrap());
            });
            ui.label(
                egui::RichText::new(format!("{} of {}", self.at + 1, STEPS.len()))
                    .font(theme::small())
                    .color(t.faint),
            );
        });
        let last = self.at + 1 == STEPS.len();
        let others: &[&str] = if self.at == 0 { &["Skip"] } else { &["Back", "Skip"] };
        match buttons(ui, if last { "Start editing" } else { "Next" }, true, others) {
            Some(0) if !last => self.at += 1,
            Some(0) => return false,
            Some(1) if self.at > 0 => self.at -= 1,
            Some(_) => return false,
            None => {}
        }
        true
    }
}

pub struct WhatsNew;

impl Dialog for WhatsNew {
    fn title(&self) -> Cow<'static, str> {
        format!("New in q-edit {}", crate::VERSION).into()
    }
    fn show(&mut self, _: &mut App, ui: &mut Ui) -> bool {
        for line in NEW {
            ui.add(egui::Label::new(format!("•  {line}")).wrap());
        }
        buttons(ui, "Close", true, &[]).is_none()
    }
}

pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "tour",
        name: "Show the tour",
        help: "Five short steps through q-edit.",
        menu: "Help",
        at: 110,
        icon: Some(Icon::Info),
        run: |app| app.open(Tour::default()),
        ..Cmd::NEW
    },
    Cmd {
        id: "whats-new",
        name: "What's new",
        menu: "Help",
        at: 111,
        icon: Some(Icon::Info),
        run: |app| app.open(WhatsNew),
        ..Cmd::NEW
    },
    Cmd {
        id: "report-problem",
        name: "Report a problem",
        help: "Opens the folder with the log files and the page for reports on GitHub.",
        menu: "Help",
        at: 202,
        icon: Some(Icon::Warning),
        run: |_| {
            crate::window::open_folder(&crate::window::log_folder());
            crate::window::open_link(&format!("{}/issues", crate::window::HOME_PAGE));
        },
        ..Cmd::NEW
    },
];
