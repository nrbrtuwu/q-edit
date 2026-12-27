//! Timeline: tracks and clips. `view` knows where things are, `clip` and `draw` how they look, `mouse` what the hand
//! does with them; `heads`, `ruler`, `bar` and `tabs` are the parts around the tracks, `drops` takes what comes from
//! other panels, `commands`, `menus` and `dialogs` are what their names say.
mod art;
mod bar;
mod clip;
mod commands;
mod dialogs;
mod draw;
pub(crate) mod drops;
mod heads;
mod menus;
mod mouse;
pub mod pace;
mod ruler;
mod tabs;
#[cfg(test)]
mod tests;
mod view;

pub use commands::{CMDS, act, can, open_clip, open_sequence};
pub(crate) use commands::change_transition;
pub use drops::add_media;

use crate::App;
use crate::commands as cmds;
use crate::icons::Icon;
use crate::settings::{ClipColor, Follow, Thumbs, Wave, Wheel};
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn};
use egui::{Align, CursorIcon, Rect, Sense, Ui, vec2};
use mouse::{Grab, Hit};
use qedit_core::edit::Clipboard;
use qedit_core::{ClipId, Meta, Project, SeqId, Time, TrackRef};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
pub(super) use view::time_text;
use view::{Area, Map, View};

/// What the mouse does on the tracks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Selects, moves and trims.
    #[default]
    Select,
    /// Selects everything from the mouse on.
    Forward,
    Blade,
    /// Shows another part of the file in the same place.
    Slip,
    /// Moves a clip while its neighbours fill the room.
    Slide,
    Hand,
    Zoom,
}

/// Something whose name is being typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rename {
    Track(TrackRef),
    Sequence(SeqId),
}

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Width of the track headers; 0 = the usual one.
    head: f32,
    /// The video tracks' part of the height, once somebody dragged the bar between the halves.
    split: Option<f32>,
    #[serde(skip)]
    pub tool: Tool,
    /// Pictures of clips on the graphics card.
    #[serde(skip)]
    textures: art::Textures,
    /// Pictures and waveforms from somewhere else than App::art.
    #[serde(skip)]
    supply: Option<Box<dyn art::Supply>>,
    /// The view of every sequence, and its playhead while another one is open.
    #[serde(skip)]
    views: HashMap<SeqId, (View, Time)>,
    /// Sequences opened since the start, in the order of their tabs.
    #[serde(skip)]
    tabs: Vec<SeqId>,
    #[serde(skip)]
    open: Option<SeqId>,
    /// Where everything was in the last frame.
    #[serde(skip)]
    map: Option<Map>,
    #[serde(skip)]
    grab: Option<Grab>,
    #[serde(skip)]
    pressed: Option<Hit>,
    #[serde(skip)]
    hover: Option<Hit>,
    /// The cut the blade would make: time, track, all tracks.
    #[serde(skip)]
    blade: Option<(Time, TrackRef, bool)>,
    #[serde(skip)]
    snapped: Option<Time>,
    /// Height of the video half while something is dragged, so that nothing jumps.
    #[serde(skip)]
    hold: Option<view::Hold>,
    #[serde(skip)]
    preview: Option<drops::Preview>,
    #[serde(skip)]
    menu: menus::Menu,
    /// Where the menu was opened.
    #[serde(skip)]
    menu_at: Time,
    #[serde(skip)]
    rename: Option<Rename>,
    /// The clip that was clicked last: Shift+click selects from it on.
    #[serde(skip)]
    anchor: Option<ClipId>,
    /// Files that are dropped or dragged over from the Explorer.
    #[serde(skip)]
    files: drops::Files,
    #[serde(skip)]
    waiting: Option<drops::Waiting>,
    #[serde(skip)]
    nudged: Option<commands::Nudged>,
    #[serde(skip)]
    pub(crate) taps: Option<crate::dialogs::beats::Taps>,
    #[serde(skip)]
    clipboard: Clipboard,
    #[serde(skip)]
    facts: clip::Facts,
    /// The playhead of the last frame.
    #[serde(skip)]
    seen: Option<Time>,
    #[serde(skip)]
    was_empty: bool,
}

impl State {
    /// Another project was opened: its sequences may have the same numbers.
    pub(crate) fn forget(&mut self) {
        self.views.clear();
        self.tabs.clear();
        (self.open, self.map, self.grab, self.preview, self.rename) = (None, None, None, None, None);
        self.facts = Default::default();
    }
    fn width(&self) -> f32 {
        self.map.as_ref().map_or(1000.0, |m| m.lanes.width())
    }
    fn view(&mut self, p: &Project) -> View {
        let width = self.width();
        self.views.entry(p.active).or_insert_with(|| (View::fit(p.seq().end(), width), Time::ZERO)).0
    }
    fn set_view(&mut self, p: &Project, v: View) {
        self.view(p);
        if let Some(x) = self.views.get_mut(&p.active) {
            x.0 = v;
        }
    }
}

impl App {
    /// Shows this time on the timeline if it is outside of the view.
    fn reveal(&mut self, t: Time) {
        let p = self.ed.project().clone();
        let st = &mut self.ui.timeline;
        let (mut v, width) = (st.view(&p), st.width() as f64);
        let x = (t.secs() - v.left) * v.zoom;
        if x < 0.0 || x > width - 2.0 {
            v.left = (t.secs() - width * 0.2 / v.zoom).max(0.0);
            st.set_view(&p, v);
        }
    }
}

/// When another sequence was opened: its view and playhead come back.
fn switch(app: &mut App, p: &Project) {
    let st = &mut app.ui.timeline;
    st.tabs.retain(|s| p.sequence(*s).is_some());
    if !st.tabs.contains(&p.active) {
        st.tabs.push(p.active);
    }
    let Some(before) = st.open.replace(p.active).filter(|b| *b != p.active) else { return };
    if let Some(v) = st.views.get_mut(&before) {
        v.1 = app.playhead;
    }
    let to = st.views.get(&p.active).map_or(Time::ZERO, |v| v.1);
    (st.grab, st.preview, st.seen, st.hold) = (None, None, None, None);
    app.pause();
    app.sel.clear();
    app.sel.track = None;
    app.seek(to);
}

/// The map of this frame; what the view may not show is corrected.
fn remap(app: &mut App, area: Area, ppp: f32) -> Map {
    let p = app.ed.project().clone();
    let st = &mut app.ui.timeline;
    let view = st.view(&p);
    let m = Map::new(&p, &app.settings.timeline, view, area, st.split, st.hold, ppp);
    st.set_view(&p, m.view);
    m
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let p = app.ed.project().clone();
    switch(app, &p);
    let mut rest = ui.max_rect();
    if app.ui.timeline.tabs.len() > 1 {
        let (strip, below) = w::cut_top(rest, t.head - 2.0);
        rest = below;
        w::at(ui, strip, |ui| tabs::show(app, ui));
    }
    // a low panel, as in the colour workspace, is all tracks: no tools, and if need be no overview
    let low = |least: f32| ui.max_rect().height() < least;
    let (tools, rest) = w::cut_top(rest, if low(210.0) { 0.0 } else { t.toolbar });
    let bar = if low(180.0) { 0.0 } else { view::BAR };
    if tools.height() > 0.0 {
        w::at(ui, tools, |ui| toolbar(app, ui));
    }

    let ppp = ui.pixels_per_point();
    let head = match app.ui.timeline.head {
        0.0 => 172.0,
        w => w.clamp(92.0, 340.0),
    };
    let area = Area::new(rest, head, bar, ppp);
    if app.ui.timeline.map.as_ref().is_none_or(|m| m.lanes.width() != area.lanes.width()) {
        // the first view fits the panel, whatever size that has
        let first = app.ui.timeline.map.is_none();
        let m = remap(app, area, ppp);
        app.ui.timeline.map = Some(m);
        if first {
            app.ui.timeline.views.clear();
        }
    }
    fit_first(app);
    let lanes = ui.interact(area.lanes, ui.scope_id().with("lanes"), Sense::click_and_drag());
    let times = ui.interact(area.ruler, ui.scope_id().with("ruler"), Sense::click_and_drag());
    lanes.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollView, true, "Tracks"));
    times.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Ruler"));
    (app.ui.timeline.snapped, app.ui.timeline.blade) = (None, None);
    let m = remap(app, area, ppp);
    mouse::scroll(app, ui, &m);
    let m = remap(app, area, ppp);
    follow(app, &m);
    let m = remap(app, area, ppp);
    drops::show(app, ui, &m);
    let sign = mouse::lanes(app, ui, &m, &lanes);
    ruler::mouse(app, ui, &m, &times);
    let note = mouse::drag(app, ui, &m).or(sign);

    // what is dragged over from another panel is shown as if it were there already
    let mut m = remap(app, area, ppp);
    let mut p = app.ed.project().clone();
    let st = &app.ui.timeline;
    if let Some(x) = &st.preview {
        p = x.project.clone();
        m = Map::new(&p, &app.settings.timeline, m.view, area, st.split, Some(m.hold()), ppp);
    }
    draw::tracks(app, ui, &m, &p);
    if p.seq().clips().next().is_none() {
        let text = "Drag videos, pictures and sound here, or import them first.";
        // in the bigger half, clear of the line between them
        let half = if m.audio.height() > m.video.height() { m.audio } else { m.video };
        let place = Rect::from_x_y_ranges(m.lanes.x_range(), half.y_range()).shrink2(vec2(0.0, 6.0));
        w::at(ui, place, |ui| {
            cmds::empty(ui, app, Icon::Timeline, "The timeline is empty", text, "import");
        });
    }
    heads::show(app, ui, &m, &p);
    ruler::draw(app, ui, &m, &p);
    draw::over(app, ui, &m, &p);
    divider(app, ui, &m);
    if area.bar.height() > 0.0 {
        bar::show(app, ui, &m, &p);
    }
    corner(app, ui, &m);
    if let Some(n) = note {
        draw::note(ui, &n);
    }
    lanes.context_menu(|ui| menus::show(app, ui));
    times.context_menu(|ui| menus::show(app, ui));
    app.ui.timeline.map = Some(m);
}

/// The first clips on an empty timeline are shown as a whole.
fn fit_first(app: &mut App) {
    let p = app.ed.project().clone();
    let empty = p.seq().clips().next().is_none();
    let st = &mut app.ui.timeline;
    let was = std::mem::replace(&mut st.was_empty, empty);
    if was && !empty && st.grab.is_none() {
        let v = View::fit(p.seq().end(), st.width() * 0.75);
        st.set_view(&p, v);
    }
}

/// Keeps the playhead in view: in pages or smoothly while it plays, and when a command has moved it.
fn follow(app: &mut App, m: &Map) {
    let now = app.playhead;
    let st = &mut app.ui.timeline;
    let before = st.seen.replace(now);
    if before == Some(now) || st.grab.is_some() || before.is_none() {
        return;
    }
    if !app.transport.playing() {
        app.reveal(now);
        return;
    }
    // whoever scrolled away to look at something else isn't pulled back
    if !before.is_some_and(|b| m.shows(b)) {
        return;
    }
    let mut v = m.view;
    let width = m.lanes.width() as f64 / v.zoom;
    match app.settings.timeline.follow {
        Follow::Off => return,
        Follow::Page if m.shows(now) => return,
        Follow::Page => v.left = (now.secs() - width * 0.04).max(0.0),
        Follow::Smooth => {
            let middle = now.secs() - width / 2.0;
            if m.shows(now) && middle < v.left {
                return;
            }
            v.left = middle.max(0.0);
        }
    }
    let p = app.ed.project().clone();
    app.ui.timeline.set_view(&p, v);
}

const TOOLS: &[&str] =
    &["tool-select", "tool-forward", "tool-blade", "tool-slip", "tool-slide", "tool-hand", "tool-zoom"];

fn toolbar(app: &mut App, ui: &mut Ui) {
    let room = ui.available_width();
    w::toolbar(ui, |ui| {
        let buttons = |app: &mut App, ui: &mut Ui, ids: &[&str]| {
            for id in ids {
                cmds::cmd_button(ui, app, id);
            }
        };
        buttons(app, ui, TOOLS);
        w::gap(ui);
        buttons(app, ui, &["snap", "linked-selection"]);
        if room > 560.0 {
            w::gap(ui);
            buttons(app, ui, &["split", "trim-start", "trim-end", "ripple-delete"]);
        }
        if room > 740.0 {
            w::gap(ui);
            buttons(app, ui, &["transition-add", "speed", "freeze-frame", "marker-add", "cut-to-beat"]);
        }
        w::right(ui, |ui| {
            buttons(app, ui, &["zoom-fit"]);
            if room > 460.0 {
                buttons(app, ui, &["zoom-in"]);
                zoom_slider(app, ui);
                buttons(app, ui, &["zoom-out"]);
            }
        });
    });
}

fn zoom_slider(app: &mut App, ui: &mut Ui) {
    const ZOOM: Meta = Meta { name: "Zoom", ..w::number(0.0, 0.0, 100.0) };
    let Some(m) = &app.ui.timeline.map else { return };
    let (lo, hi) = view::zoom_limits(m.end, m.fps, m.lanes.width());
    let span = (hi / lo).ln();
    let mut v = (m.view.zoom / lo).ln() / span * 100.0;
    let e = w::slider_bar(ui, &mut v, &ZOOM, 96.0);
    if e.changed {
        let k = lo * (v / 100.0 * span).exp() / m.view.zoom;
        commands::zoom(app, k);
    }
    w::tip(e.response, "Zoom", "", "How much of the timeline is seen. Ctrl and the wheel do the same.");
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    let help = "What clips show, and how the timeline moves.";
    let r = IconBtn::new(Icon::Sliders, "Timeline options").small().help(help).show(ui);
    w::popup(&r, |ui| {
        ui.set_width(330.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        let s = &mut app.settings.timeline;
        w::row(ui, "Pictures", |ui| w::segmented(ui, &mut s.thumbnails, Thumbs::ALL));
        w::row(ui, "Sound", |ui| w::segmented(ui, &mut s.waveforms, Wave::ALL));
        w::row(ui, "Colours", |ui| w::segmented(ui, &mut s.clip_colors, ClipColor::ALL));
        w::row(ui, "While playing", |ui| w::segmented(ui, &mut s.follow, Follow::ALL));
        w::row(ui, "Mouse wheel", |ui| w::segmented(ui, &mut s.wheel, Wheel::ALL));
        w::check(ui, &mut s.clip_names, "Names on clips");
        w::check(ui, &mut s.beats, "Beats on clips, once they are found");
        w::check(ui, &mut s.click_seeks, "A click on an empty place moves the playhead");
        w::separator(ui);
        w::note(ui, "Snap to");
        w::check(ui, &mut s.snap_clips, "Clips");
        w::check(ui, &mut s.snap_playhead, "Playhead");
        w::check(ui, &mut s.snap_markers, "Markers");
        w::check(ui, &mut s.snap_marks, "In and out marks");
        w::check(ui, &mut s.snap_beats, "Beats of music");
    });
}

/// The bar between video and audio: dragging it gives one of them more room.
fn divider(app: &mut App, ui: &mut Ui, m: &Map) {
    let t = theme(ui);
    let bar = Rect::from_x_y_ranges(m.area.heads.left()..=m.lanes.right(), m.video.bottom()..=m.audio.top());
    let r = ui.interact(bar.expand2(vec2(0.0, 1.0)), ui.scope_id().with("divider"), Sense::click_and_drag());
    let hot = w::fade(ui, r.id.with("hover"), r.hovered() || r.dragged());
    ui.painter().rect_filled(bar, 0.0, t.window);
    let line = Rect::from_center_size(bar.center(), vec2(bar.width(), 1.0 + hot));
    ui.painter().rect_filled(line, 0.0, theme::mix(t.line, t.accent, hot));
    let room = m.lanes.height() - view::DIVIDER;
    if r.dragged()
        && let Some(at) = r.interact_pointer_pos()
    {
        let y = at.y - m.lanes.top() - view::DIVIDER / 2.0;
        app.ui.timeline.split = Some((y / room.max(1.0)).clamp(0.05, 0.95));
    }
    if r.double_clicked() {
        app.ui.timeline.split = None;
    }
    if r.hovered() {
        w::hint(ui.ctx(), "Drag to give video or sound more room. Double-click: share it by itself.");
    }
    r.on_hover_and_drag_cursor(CursorIcon::ResizeVertical);
}

/// The playhead's time over the headers, and a button for new tracks below them.
fn corner(app: &mut App, ui: &mut Ui, m: &Map) {
    let t = theme(ui);
    let (c, foot) = (m.area.corner, m.area.foot);
    let p = ui.painter().clone();
    p.rect_filled(c, 0.0, t.panel);
    let r = ui.interact(c, ui.scope_id().with("time"), Sense::click());
    let text = view::time_text(app.settings.look.timecode, m.fps, app.playhead);
    let color = theme::mix(t.text, t.accent, w::fade(ui, r.id.with("hover"), r.hovered()));
    let size = if c.width() < 130.0 { 13.0 } else { 16.0 };
    w::text_in(&p, c.shrink2(vec2(11.0, 0.0)), text, theme::bold(size), color, Align::Min);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Playhead time"));
    let keys = app.keys.label("go-time").to_owned();
    if w::tip(r, "Playhead", &keys, "Click to type a time to go to.").clicked() {
        app.run("go-time");
    }
    if foot.height() < 1.0 {
        return;
    }
    p.rect_filled(foot, 0.0, t.panel);
    let r = ui.interact(foot, ui.scope_id().with("add track"), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Add track"));
    let color = theme::mix(t.faint, t.text, w::fade(ui, r.id.with("hover"), r.hovered()));
    let (mark, name) = w::cut_left(foot.shrink2(vec2(10.0, 0.0)), 16.0);
    w::icon_at(&p, Icon::Plus, Rect::from_center_size(mark.center(), vec2(12.0, 12.0)), color);
    w::text_in(&p, name.translate(vec2(2.0, 0.0)), "Track", theme::small(), color, Align::Min);
    w::menu_below(&w::tip(r, "Add track", "", ""), |ui| {
        cmds::menu(ui, app, &["track-add-video", "track-add-audio", "-", "tracks-delete-empty"]);
    });
}

/// Something new was put on the timeline: it is selected and seen.
fn take_new(app: &mut App, ids: &[ClipId]) {
    if ids.is_empty() {
        return;
    }
    if app.settings.editing.select_new {
        app.sel.set_clips(ids.iter().copied());
    }
}

/// The project as an Arc, for drawing.
type Shown = Arc<Project>;
