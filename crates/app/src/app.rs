//! The state of the program, and what happens in a frame.
use crate::commands::{self, Cmd, Keymap};
use crate::dock::{self, Dock};
use crate::icons::Icon;
use crate::jobs::{Jobs, Remote};
use crate::overlay::{self, Dialog, Dialogs, Toasts};
use crate::panels::{self, Action, Panel, UiState};
use crate::playback::Playback;
use crate::selection::Selection;
use crate::settings::{self, Look, Memory, Settings};
use crate::status::{self, Status};
use crate::transport::Transport;
use crate::widgets::{self as w, Edit};
use crate::{drag, files, safety, start, theme, top};
use eframe::egui_wgpu::RenderState;
use egui::{Context, Ui};
use qedit_core::{Editor, Project, Time};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Everything there is while q-edit runs. Panels and commands get it as `&mut App`.
pub struct App {
    /// The open project. All changes go through it, see [`App::change`].
    pub ed: Editor,
    /// Where the project is saved; None = nowhere yet.
    pub file: Option<PathBuf>,
    /// The start screen, while no project is open.
    pub(crate) start: Option<start::State>,
    pub sel: Selection,
    /// Set it with [`App::seek`].
    pub playhead: Time,
    pub transport: Transport,
    /// Shows and sounds what is at the playhead.
    pub(crate) playback: Playback,
    /// Nothing is ever heard: in tests.
    pub(crate) quiet: bool,
    /// The panel used last.
    pub focus: Panel,
    /// Change fields freely: they take effect at once and are saved a second later.
    pub settings: Settings,
    /// Recent projects, folders and the like.
    pub memory: Memory,
    /// What each panel remembers: `app.ui.timeline` is `panels::timeline::State`.
    pub ui: UiState,
    pub dock: Dock,
    pub jobs: Jobs,
    pub toasts: Toasts,
    pub dialogs: Dialogs,
    pub keys: Keymap,
    /// Media files that were given at the start or dropped somewhere without a use of its own; the media panel takes
    /// and imports them.
    pub incoming: Vec<PathBuf>,
    pub status: Status,
    /// Device and queue of the window; None in tests without a graphics card.
    pub gpu: Option<RenderState>,
    pub ctx: Context,
    /// Thumbnails and waveforms, made in the background for all panels.
    pub art: qedit_media::Art,
    pub(crate) hwnd: Option<crate::window::Hwnd>,
    pub(crate) quitting: bool,
    /// Counts the projects that were shown: background work checks that its project is still there.
    pub(crate) opened: u64,
    /// Automatic copies and the like.
    pub(crate) safety: safety::Safety,
    /// Esc was pressed in a drag: the rest of it does nothing.
    drag_off: bool,
    /// Where playing began with "play and go back".
    pub(crate) played_from: Time,
    /// Autosave and recovery.
    pub(crate) keeping: crate::keeping::Keeping,
    look: Option<Look>,
    keys_for: BTreeMap<String, Vec<String>>,
    seen: u64,
    pub(crate) persist: bool,
    saved: (Settings, Memory),
    next_save: f64,
}

impl App {
    /// The program with these settings. `persist`: they are written to the disk when they change.
    pub fn new(ctx: &Context, settings: Settings, memory: Memory, persist: bool) -> App {
        w::kept(ctx, |k| *k = memory.widgets.clone());
        let start = start::State::new(&memory, settings.editing.first_sets_fps);
        App {
            ed: Editor::new(start.form.project()),
            file: None,
            start: Some(start),
            sel: Selection::default(),
            playhead: Time::ZERO,
            transport: Transport::default(),
            playback: Playback::default(),
            quiet: !persist,
            focus: Panel::Timeline,
            ui: UiState::load(&memory.panels),
            dock: Dock::new(&memory),
            jobs: Jobs::new(ctx),
            toasts: Toasts::default(),
            dialogs: Dialogs::default(),
            keys: Keymap::new(&settings.shortcuts),
            incoming: vec![],
            status: Status::default(),
            gpu: None,
            ctx: ctx.clone(),
            art: {
                let ctx = ctx.clone();
                qedit_media::Art::new(move || ctx.request_repaint())
            },
            hwnd: None,
            quitting: false,
            opened: 0,
            safety: Default::default(),
            drag_off: false,
            played_from: Time::ZERO,
            keeping: Default::default(),
            look: None,
            keys_for: settings.shortcuts.clone(),
            seen: 0,
            persist,
            saved: (settings.clone(), memory.clone()),
            next_save: 0.0,
            settings,
            memory,
        }
    }
    /// The name of the project as people see it.
    pub fn name(&self) -> String {
        let stem = self.file.as_ref().and_then(|f| f.file_stem());
        stem.map_or_else(|| "Untitled".into(), |s| s.to_string_lossy().into_owned())
    }
    /// Runs things on the interface thread from another one.
    pub fn remote(&self) -> Remote {
        self.jobs.remote()
    }
    /// Shows a dialog over everything else.
    pub fn open(&mut self, d: impl Dialog + 'static) {
        self.dialogs.push(Box::new(d));
    }
    /// Runs a command if it makes sense right now; true if it did.
    pub fn run(&mut self, id: &str) -> bool {
        if panels::source::instead(self, id) {
            self.ctx.request_repaint();
            return true;
        }
        let Some(c) = commands::get(id) else {
            log::error!("no command {id}");
            return false;
        };
        let on = (c.on)(self);
        if on {
            log::debug!("command {id}");
            (c.run)(self);
            self.ctx.request_repaint();
        }
        on
    }
    /// Puts what a control did into the project, as one step in the history however long the drag takes:
    ///
    /// `let e = w::slider(ui, &mut v, meta); app.change(&e, "Change opacity", |p| ...);`
    ///
    /// `f` is called for every movement and sets the value. For changes in one go there is `app.ed.edit(label, f)`.
    pub fn change(&mut self, e: &Edit, label: &str, f: impl FnOnce(&mut Project)) {
        if e.started {
            self.drag_off = false;
            self.ed.begin(label);
        }
        if e.changed && !self.drag_off {
            if self.ed.editing() {
                self.ed.live(f);
            } else {
                self.ed.edit(label, f);
            }
        }
        if e.ended && !self.drag_off {
            self.ed.end();
        }
    }
    /// Whether the drag in progress was called off with Esc. Panels with drags of their own ask it before they change
    /// something; the project is already back to how it was.
    pub fn drag_cancelled(&self) -> bool {
        self.drag_off
    }

    /// One frame of the whole window; `ui` fills it.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.look.as_ref() != Some(&self.settings.look) {
            let first = self.look.is_none();
            theme::apply(&ctx, &self.settings.look);
            self.look = Some(self.settings.look.clone());
            if let Some(h) = self.hwnd {
                h.color_title_bar(&theme::of(&ctx));
            }
            ctx.request_repaint();
            if first && ctx.cumulative_pass_nr() == 0 {
                return; // fonts are there from the next frame on
            }
        }
        if self.keys_for != self.settings.shortcuts {
            self.keys = Keymap::new(&self.settings.shortcuts);
            self.keys_for = self.settings.shortcuts.clone();
        }
        self.ed.limit = self.settings.general.undo_steps.clamp(1, 10_000) as usize;
        for call in self.jobs.take_calls() {
            call(self);
        }
        self.sync_engine();
        self.tick(&ctx);
        safety::tick(self, &ctx);
        crate::panels::media::import::take_incoming(self);
        let down = ctx.input(|i| i.pointer.any_down());
        if self.ed.editing() && down && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.ed.cancel();
            self.drag_off = true;
        }
        panels::viewer::keys(self, &ctx);
        panels::source::keys(self, &ctx);
        commands::keys(self, &ctx, true);
        self.tidy();

        let t = theme::of(&ctx);
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, t.window);
        if self.start.is_some() {
            self.ui.viewer.cinema.on = false;
        }
        let cinema = self.ui.viewer.cinema.on;
        let (bar, rest) = w::cut_top(all, theme::TOP_BAR);
        let (foot, middle) = w::cut_bottom(rest, theme::STATUS_BAR);
        if !cinema {
            w::at(ui, bar, |ui| top::show(self, ui));
        }
        if cinema {
            w::at(ui, all, |ui| panels::viewer::full::show(self, ui));
        } else if self.start.is_some() {
            w::at(ui, middle, |ui| start::show(self, ui));
        } else {
            w::at(ui, middle, |ui| dock::show(self, ui));
        }
        if !cinema {
            w::at(ui, foot, |ui| status::show(self, ui));
        }
        panels::viewer::full::second(self, &ctx);
        panels::source::tick(self, &ctx);
        files::take_dropped(self, ui);
        drag::show_tag(self, ui);
        overlay::show_toasts(self, &ctx);
        overlay::show_dialogs(self, &ctx);
        commands::keys(self, &ctx, false);
        self.tidy();
        self.sync_engine();
        if !ctx.input(|i| i.pointer.any_down()) {
            self.drag_off = false;
        }
        self.remember(&ctx);
        if self.persist {
            crate::keeping::tick(self, &ctx);
        }
        crate::keeping::follow(self);
        panels::queue::follow(self);
    }
    /// After a change: selections of what is gone, a playhead before the start.
    fn tidy(&mut self) {
        if self.seen != self.ed.revision() {
            self.seen = self.ed.revision();
            self.sel.tidy(self.ed.project());
        }
    }
    fn gather(&mut self) {
        self.memory.widgets = w::kept(&self.ctx, |k| k.clone());
        self.memory.panels = self.ui.save();
    }
    /// Writes settings and memory about a second after they changed.
    fn remember(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if !self.persist {
            return;
        }
        if now < self.next_save {
            ctx.request_repaint_after_secs((self.next_save - now) as f32 + 0.05);
            return;
        }
        self.gather();
        let mut changed = false;
        if self.settings != self.saved.0 {
            self.saved.0 = self.settings.clone();
            let s = self.settings.clone();
            self.jobs.quietly(
                move |_| {
                    settings::save(&settings::settings_file(), &s);
                    Ok(())
                },
                |_, _| {},
            );
            changed = true;
        }
        if self.memory != self.saved.1 {
            self.saved.1 = self.memory.clone();
            let m = self.memory.clone();
            self.jobs.quietly(
                move |_| {
                    settings::save(&settings::memory_file(), &m);
                    Ok(())
                },
                |_, _| {},
            );
            changed = true;
        }
        if changed || ctx.input(|i| i.pointer.any_released() || !i.events.is_empty()) {
            self.next_save = now + 1.0;
        }
    }
    /// At the very end, without waiting.
    pub(crate) fn save_all(&mut self) {
        if self.persist {
            self.gather();
            settings::save(&settings::settings_file(), &self.settings);
            settings::save(&settings::memory_file(), &self.memory);
            crate::keeping::close(self);
        }
    }
}

const fn common(
    id: &'static str,
    name: &'static str,
    at: u16,
    icon: Icon,
    keys: &'static [&'static str],
) -> Cmd {
    Cmd { id, name, menu: "Edit", at, icon: Some(icon), keys, ..Cmd::NEW }
}

macro_rules! acts {
    ($what:ident) => {
        (|app| panels::target(app, Action::$what).is_some(), |app| panels::act(app, Action::$what))
    };
}

type On = fn(&App) -> bool;
type Run = fn(&mut App);

const fn act(c: Cmd, f: (On, Run)) -> Cmd {
    Cmd { on: f.0, run: f.1, ..c }
}

pub const CMDS: &[Cmd] = &[
    Cmd {
        repeat: true,
        on: |app| app.start.is_none() && (app.ed.steps().1 > 0 || app.ed.editing()),
        run: |app| drop(app.ed.undo()),
        ..common("undo", "Undo", 100, Icon::Undo, &["Ctrl+Z"])
    },
    Cmd {
        repeat: true,
        on: |app| {
            let (steps, done) = app.ed.steps();
            app.start.is_none() && done < steps.len()
        },
        run: |app| drop(app.ed.redo()),
        ..common("redo", "Redo", 101, Icon::Redo, &["Ctrl+Y", "Ctrl+Shift+Z"])
    },
    act(common("cut", "Cut", 200, Icon::Cut, &["Ctrl+X"]), acts!(Cut)),
    act(common("copy", "Copy", 201, Icon::Copy, &["Ctrl+C"]), acts!(Copy)),
    act(common("paste", "Paste", 202, Icon::Paste, &["Ctrl+V"]), acts!(Paste)),
    act(common("duplicate", "Duplicate", 210, Icon::Duplicate, &["Ctrl+D"]), acts!(Duplicate)),
    act(common("delete", "Delete", 220, Icon::Delete, &["Del", "Backspace"]), acts!(Delete)),
    act(common("rename", "Rename", 230, Icon::Edit, &["F2"]), acts!(Rename)),
    act(common("select-all", "Select all", 300, Icon::Select, &["Ctrl+A"]), acts!(SelectAll)),
    act(common("deselect", "Select nothing", 301, Icon::Close, &["Esc"]), acts!(Deselect)),
];

#[cfg(test)]
mod tests {
    use crate::testing;
    use crate::widgets::Edit;

    #[test]
    fn a_drag_is_one_step() {
        let mut app = testing::app(testing::sample());
        let id = app.ed.project().seq().clips().next().unwrap().1.id;
        let r = testing::response();
        let edit = |started, changed, ended| Edit { response: r.clone(), started, changed, ended };
        let steps = [(true, false, false), (false, true, false), (false, true, false), (false, false, true)];
        for (i, (a, b, c)) in steps.into_iter().enumerate() {
            app.change(&edit(a, b, c), "Change speed", |p| {
                p.seq_mut().clip_mut(id).unwrap().speed = 2.0 + i as f64
            });
        }
        assert_eq!(app.ed.steps(), (vec!["Change speed"], 1));
        assert_eq!(app.ed.project().seq().clip(id).unwrap().speed, 4.0);
        assert!(app.run("undo") && !app.run("undo"));
        assert_eq!(app.ed.project().seq().clip(id).unwrap().speed, 1.0);
        // all at once, like a check box
        app.change(&edit(true, true, true), "Change speed", |p| {
            p.seq_mut().clip_mut(id).unwrap().speed = 3.0
        });
        assert_eq!(app.ed.steps().1, 1);
    }
}
