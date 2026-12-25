//! The arrangement of the panels: tabs to drag, split and close, and the workspaces, which are arrangements with a name.
use crate::App;
use crate::commands::{Cmd, Sub};
use crate::icons::Icon;
use crate::overlay::{Dialog, buttons};
use crate::panels::Panel::{self, *};
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn, MenuItem};
use egui::{
    Align, Color32, Id, Layout, PointerButton, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetText,
    pos2, vec2,
};
use egui_tiles::{
    Behavior, Container, EditAction, LinearDir, SimplificationOptions, TabState, Tabs, Tile, TileId, Tiles,
    Tree, UiResponse,
};
use std::borrow::Cow;

/// An arrangement as it is written down in the program.
enum Plan {
    Tabs(&'static [Panel]),
    /// Side by side, with their part of the width.
    Row(&'static [(f32, Plan)]),
    /// One above the other, with their part of the height.
    Column(&'static [(f32, Plan)]),
}

const TIMELINE: Plan = Plan::Row(&[(0.955, Plan::Tabs(&[Timeline])), (0.045, Plan::Tabs(&[Meters]))]);

const COLOUR: &str = "Colour";

/// The built-in workspaces.
const WORKSPACES: &[(&str, Plan)] = &[
    (
        "Edit",
        Plan::Column(&[
            (
                0.61,
                Plan::Row(&[
                    (0.22, Plan::Tabs(&[Media, Effects, Titles])),
                    (0.55, Plan::Tabs(&[Viewer, Source])),
                    (0.23, Plan::Tabs(&[Inspector, History])),
                ]),
            ),
            (0.39, TIMELINE),
        ]),
    ),
    (
        COLOUR,
        Plan::Column(&[
            (
                0.45,
                Plan::Row(&[
                    (0.27, Plan::Tabs(&[Scopes])),
                    (0.47, Plan::Tabs(&[Viewer, Source])),
                    (0.26, Plan::Tabs(&[Inspector, Effects, Media, History])),
                ]),
            ),
            (0.35, Plan::Tabs(&[Color])),
            (0.2, Plan::Tabs(&[Timeline])),
        ]),
    ),
    (
        "Audio",
        Plan::Column(&[
            (
                0.42,
                Plan::Row(&[
                    (0.24, Plan::Tabs(&[Media, Effects])),
                    (0.5, Plan::Tabs(&[Viewer, Source])),
                    (0.26, Plan::Tabs(&[Inspector])),
                ]),
            ),
            (0.58, Plan::Row(&[(0.68, Plan::Tabs(&[Timeline])), (0.32, Plan::Tabs(&[Mixer, Meters]))])),
        ]),
    ),
    (
        "Captions",
        Plan::Column(&[
            (
                0.6,
                Plan::Row(&[
                    (0.32, Plan::Tabs(&[Captions, Media])),
                    (0.44, Plan::Tabs(&[Viewer])),
                    (0.24, Plan::Tabs(&[Inspector, Titles])),
                ]),
            ),
            (0.4, TIMELINE),
        ]),
    ),
    (
        "Export",
        Plan::Column(&[
            (0.74, Plan::Tabs(&[Panel::Export])),
            (0.26, Plan::Row(&[(0.62, Plan::Tabs(&[Timeline])), (0.38, Plan::Tabs(&[Queue]))])),
        ]),
    ),
];

fn build(name: &str, plan: &Plan) -> Tree<Panel> {
    fn add(tiles: &mut Tiles<Panel>, plan: &Plan) -> TileId {
        let (parts, side_by_side) = match plan {
            Plan::Tabs(panels) => {
                let ids = panels.iter().map(|p| tiles.insert_pane(*p)).collect();
                return tiles.insert_tab_tile(ids);
            }
            Plan::Row(parts) => (parts, true),
            Plan::Column(parts) => (parts, false),
        };
        let ids: Vec<TileId> = parts.iter().map(|p| add(tiles, &p.1)).collect();
        let id = if side_by_side {
            tiles.insert_horizontal_tile(ids.clone())
        } else {
            tiles.insert_vertical_tile(ids.clone())
        };
        if let Some(Tile::Container(Container::Linear(l))) = tiles.get_mut(id) {
            for (id, part) in ids.iter().zip(*parts) {
                l.shares.set_share(*id, part.0);
            }
        }
        id
    }
    let mut tiles = Tiles::default();
    let root = add(&mut tiles, plan);
    Tree::new(Id::unique("dock").with(name), root, tiles)
}

/// The built-in arrangement of a workspace; for own ones that of "Edit".
fn default_tree(name: &str) -> Tree<Panel> {
    let plan = WORKSPACES.iter().find(|w| w.0 == name).unwrap_or(&WORKSPACES[0]);
    build(name, &plan.1)
}

enum Request {
    Workspace(String),
    Reset,
    SaveAs(String),
    Delete(String),
    Open(Panel),
    Close(Panel),
    Maximize(Option<Panel>),
}

/// The panels as they are arranged. Requests are carried out when the panels are drawn next.
pub struct Dock {
    /// Of the arrangement in the last frame; 0 = not shown yet.
    width: f32,
    tree: Tree<Panel>,
    workspace: String,
    maximized: Option<Panel>,
    open: Vec<Panel>,
    visible: Vec<Panel>,
    requests: Vec<Request>,
}

impl Dock {
    pub(crate) fn new(memory: &crate::settings::Memory) -> Dock {
        let known = |n: &String| WORKSPACES.iter().any(|w| w.0 == *n) || memory.layouts.contains_key(n);
        let name = Some(memory.workspace.clone()).filter(known).unwrap_or_else(|| "Edit".into());
        let mut dock = Dock {
            width: 0.0,
            tree: tree_of(&name, memory),
            workspace: name,
            maximized: None,
            open: vec![],
            visible: vec![],
            requests: vec![],
        };
        dock.note();
        dock
    }
    /// The name of the workspace shown.
    pub fn workspace(&self) -> &str {
        &self.workspace
    }
    /// Whether the panel is somewhere, perhaps behind another tab.
    pub fn is_open(&self, p: Panel) -> bool {
        self.open.contains(&p)
    }
    /// Whether it was on the screen in the last frame: no need to work for a panel nobody sees.
    pub fn is_visible(&self, p: Panel) -> bool {
        self.visible.contains(&p)
    }
    /// The panel that fills the window for now.
    pub fn maximized(&self) -> Option<Panel> {
        self.maximized
    }
    /// Shows a workspace.
    pub fn show_workspace(&mut self, name: &str) {
        // the name it had at first
        let name = if name == "Color" { COLOUR } else { name };
        self.requests.push(Request::Workspace(name.into()));
    }
    /// Brings a panel to the front, opening it if necessary.
    pub fn show_panel(&mut self, p: Panel) {
        self.requests.push(Request::Open(p));
    }
    pub fn close_panel(&mut self, p: Panel) {
        self.requests.push(Request::Close(p));
    }
    /// Lets a panel fill the window; None = back to the arrangement.
    pub fn maximize(&mut self, p: Option<Panel>) {
        self.requests.push(Request::Maximize(p));
    }
    fn note(&mut self) {
        self.open = self
            .tree
            .tiles
            .tiles()
            .filter_map(|t| if let Tile::Pane(p) = t { Some(*p) } else { None })
            .collect();
    }
}

fn tree_of(name: &str, memory: &crate::settings::Memory) -> Tree<Panel> {
    let kept = memory.layouts.get(name).and_then(|v| serde_json::from_value::<Tree<Panel>>(v.clone()).ok());
    kept.filter(|t| t.root().is_some()).unwrap_or_else(|| default_tree(name))
}

/// A column that has only the meters keeps its width when the window gets another one, and it never becomes too narrow
/// for them. `now`, `before`: the width of the whole arrangement in this frame and the last one.
fn keep_meters(tree: &mut Tree<Panel>, now: f32, before: f32) {
    const LEAST: f32 = 72.0;
    let tiles = &mut tree.tiles;
    let Some(mut column) = tiles.find_pane(&Meters) else { return };
    while let Some(parent) = tiles.parent_of(column) {
        let last = (tiles.rect(column).map(|r| r.width()), tiles.rect(parent).map(|r| r.width()));
        match tiles.get_mut(parent) {
            Some(Tile::Container(Container::Tabs(t))) if t.children.len() == 1 => column = parent,
            Some(Tile::Container(Container::Linear(l))) if l.dir == LinearDir::Horizontal => {
                let others: f32 = l.children.iter().filter(|c| **c != column).map(|c| l.shares[*c]).sum();
                let row = last.1.filter(|_| before > 0.0).map_or(now, |w| w * now / before);
                let share = l.shares[column] / (others + l.shares[column]);
                let want = last.0.unwrap_or((share * row).min(110.0)).max(LEAST);
                if others > 0.0 && row > 2.0 * want && (now != before || want > share * row + 3.0) {
                    l.shares.set_share(column, others * want / (row - want));
                }
                return;
            }
            _ => return,
        }
    }
}

/// Where a panel goes when it is opened: next to the first of these that is there.
fn friends(p: Panel) -> &'static [Panel] {
    match p {
        Media | Effects | Titles | Captions | Markers => {
            &[Media, Effects, Titles, Captions, Markers, Scopes, Inspector]
        }
        Viewer | Source => &[Viewer, Source],
        Inspector | History | Scopes => &[Inspector, History, Scopes, Media],
        Color => &[Timeline, Inspector],
        Timeline => &[Meters, Mixer],
        Mixer | Meters => &[Mixer, Meters, Inspector],
        Queue | Panel::Export => &[Media, Inspector, Viewer],
    }
}

fn insert(tree: &mut Tree<Panel>, p: Panel) {
    let tile = tree.tiles.insert_pane(p);
    let near =
        friends(p).iter().filter_map(|f| tree.tiles.find_pane(f)).find_map(|t| tree.tiles.parent_of(t));
    match near.or(tree.root()) {
        Some(to) => tree.move_tile_to_container(tile, to, usize::MAX, false),
        None => {
            let root = tree.tiles.insert_tab_tile(vec![tile]);
            *tree = Tree::new(tree.id(), root, std::mem::take(&mut tree.tiles));
        }
    }
}

fn carry_out(app: &mut App, r: Request) {
    let d = &mut app.dock;
    match r {
        Request::Workspace(name) => {
            if name != d.workspace {
                d.tree = tree_of(&name, &app.memory);
                d.workspace = name;
            }
            d.maximized = None;
        }
        Request::Reset => {
            app.memory.layouts.remove(&d.workspace);
            d.tree = default_tree(&d.workspace);
            d.maximized = None;
        }
        Request::SaveAs(name) => {
            // give the tree its own id, so that sizes egui keeps for the old one don't get mixed up
            let mut v = serde_json::to_value(&d.tree).unwrap_or_default();
            if let (Some(id), Ok(new)) =
                (v.get_mut("id"), serde_json::to_value(Id::unique("dock").with(&name)))
            {
                *id = new;
            }
            app.memory.layouts.insert(name.clone(), v);
            d.tree = tree_of(&name, &app.memory);
            d.workspace = name;
        }
        Request::Delete(name) => {
            app.memory.layouts.remove(&name);
            if d.workspace == name {
                (d.tree, d.workspace) = (tree_of("Edit", &app.memory), "Edit".into());
            }
        }
        Request::Open(p) => {
            if !d.is_open(p) {
                insert(&mut d.tree, p);
            }
            d.tree.make_active(|_, tile| matches!(tile, Tile::Pane(x) if *x == p));
            if d.maximized.is_some_and(|m| m != p) {
                d.maximized = None;
            }
            app.focus = p;
        }
        Request::Close(p) => {
            if let Some(id) = d.tree.tiles.find_pane(&p) {
                d.tree.remove_recursively(id);
            }
            d.maximized = d.maximized.filter(|m| *m != p);
        }
        Request::Maximize(p) => d.maximized = p,
    }
    app.memory.workspace = app.dock.workspace.clone();
    app.dock.note();
}

/// Draws the panels.
pub(crate) fn show(app: &mut App, ui: &mut Ui) {
    let mut changed = !app.dock.requests.is_empty();
    for r in std::mem::take(&mut app.dock.requests) {
        carry_out(app, r);
    }
    app.dock.visible.clear();
    if let Some(p) = app.dock.maximized {
        alone(app, ui, p);
    } else {
        let mut tree = std::mem::replace(&mut app.dock.tree, Tree::empty(Id::unique("none")));
        let width = ui.available_width();
        keep_meters(&mut tree, width, std::mem::replace(&mut app.dock.width, width));
        let mut view = View { app, changed: false };
        tree.ui(&mut view, ui);
        changed |= view.changed;
        app.dock.tree = tree;
        app.dock.note();
        if app.dock.open.is_empty() {
            let text = "Open panels from the View menu, or reset the workspace.";
            let all = ui.max_rect();
            w::at(ui, all, |ui| {
                crate::commands::empty(
                    ui,
                    app,
                    Icon::Layout,
                    "All panels are closed",
                    text,
                    "workspace-reset",
                );
            });
        }
    }
    if changed && let Ok(v) = serde_json::to_value(&app.dock.tree) {
        let name = app.dock.workspace.clone();
        let same = serde_json::to_value(default_tree(&name)).is_ok_and(|d| d == v);
        let own = !WORKSPACES.iter().any(|w| w.0 == name);
        if same && !own {
            app.memory.layouts.remove(&name)
        } else {
            app.memory.layouts.insert(name, v)
        };
    }
}

fn content(app: &mut App, ui: &mut Ui, p: Panel) {
    let t = theme(ui);
    let rect = ui.max_rect();
    app.dock.visible.push(p);
    ui.painter().rect_filled(rect, 0.0, t.panel);
    if ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.any_pressed()) {
        app.focus = p;
    }
    ui.shrink_clip_rect(rect);
    ui.push_id(p, |ui| p.show(app, ui));
}

/// One panel in the whole space.
fn alone(app: &mut App, ui: &mut Ui, p: Panel) {
    let t = theme(ui);
    let (head, body) = w::cut_top(ui.max_rect(), t.head);
    ui.painter().rect_filled(head, 0.0, t.header);
    let r = w::at(ui, head, |ui| tab(ui, Id::unique("alone"), p, true, app.focus == p, true));
    let mut back = r.double_clicked();
    let right = w::cut_right(head, head.width() - r.rect.width()).0;
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)));
    child.add_space(5.0);
    let b = IconBtn::new(Icon::Minimize, "Show all panels").small().keys(app.keys.label("maximize-panel"));
    back |= b.show(&mut child).clicked();
    child.spacing_mut().item_spacing.x = 2.0;
    p.header(app, &mut child);
    w::at(ui, body, |ui| content(app, ui, p));
    if back {
        app.dock.maximize(None);
    }
}

/// A tab in the header of a panel.
fn tab(ui: &mut Ui, id: Id, p: Panel, active: bool, focused: bool, wide: bool) -> Response {
    let t = theme(ui);
    let text = w::text_width(ui.painter(), p.title(), theme::bold(12.5));
    let width = if wide { text + 28.0 } else { 32.0 };
    let (_, rect) = ui.allocate_space(vec2(width.round(), t.head));
    let r = ui.interact(rect, id, Sense::click_and_drag());
    let r = if wide { r } else { r.on_hover_text(p.title()) };
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, p.title()));
    let h = w::fade(ui, id.with("hover"), r.contains_pointer());
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 0.0, t.panel);
    }
    let color = if active { t.text } else { theme::mix(t.dim, t.text, h * 0.8) };
    let place = rect.with_min_x(rect.left() + 13.0);
    if wide {
        let font = if active { theme::bold(12.5) } else { theme::body() };
        w::text_in(painter, place, p.title(), font, color, Align::Min);
    } else {
        w::icon_at(painter, p.icon(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), color);
    }
    if active {
        let line = if focused { t.accent } else { theme::mix(t.panel, t.faint, 0.6) };
        painter.rect_filled(w::cut_top(rect, 1.5).0, 0.0, line);
    }
    r
}

struct View<'a> {
    app: &'a mut App,
    changed: bool,
}

impl View<'_> {
    fn panel_menu(&mut self, ui: &mut Ui, p: Panel) {
        ui.spacing_mut().item_spacing.y = 0.0;
        if MenuItem::new("Maximize").keys(self.app.keys.label("maximize-panel")).show(ui).clicked() {
            self.app.dock.maximize(Some(p));
        }
        if MenuItem::new("Close panel").show(ui).clicked() {
            self.app.dock.close_panel(p);
        }
        w::menu_line(ui);
        w::submenu(ui, None, "Open panel", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for other in Panel::ALL.iter().copied() {
                if self.app.dock.is_open(other) {
                    continue;
                }
                if MenuItem::new(other.title()).icon(other.icon()).show(ui).clicked() {
                    self.app.dock.show_panel(other);
                }
            }
        });
        crate::commands::menu(ui, self.app, &["-", "workspace-reset"]);
    }
}

impl Behavior<Panel> for View<'_> {
    fn pane_ui(&mut self, ui: &mut Ui, _: TileId, p: &mut Panel) -> UiResponse {
        content(self.app, ui, *p);
        UiResponse::None
    }
    fn tab_title_for_pane(&mut self, p: &Panel) -> WidgetText {
        p.title().into()
    }
    fn tab_ui(
        &mut self,
        tiles: &mut Tiles<Panel>,
        ui: &mut Ui,
        id: Id,
        tile: TileId,
        state: &TabState,
    ) -> Response {
        let Some(p) = tiles.get_pane(&tile).copied() else {
            return ui.allocate_response(vec2(24.0, 24.0), Sense::click_and_drag());
        };
        let room = tiles.parent_of(tile).and_then(|p| tiles.rect(p)).map_or(400.0, |r| r.width());
        // where the names don't all fit beside the panel's buttons, only the tab in front has one
        let names: f32 = tiles.parent_of(tile).and_then(|p| tiles.get_container(p)).map_or(0.0, |c| {
            let names = c.children().filter_map(|c| tiles.get_pane(c));
            names.map(|p| w::text_width(ui.painter(), p.title(), theme::bold(12.5)) + 28.0).sum()
        });
        let buttons = tiles.parent_of(tile).and_then(|p| ui.data(|d| d.get_temp::<f32>(buttons_id(p))));
        let fits = names + buttons.unwrap_or(32.0) <= room;
        let r = tab(ui, id, p, state.active, self.app.focus == p, room > 96.0 && (fits || state.active));
        if state.is_being_dragged {
            ui.painter().rect_filled(r.rect, 0.0, theme(ui).header.gamma_multiply(0.6));
        }
        let mut close = r.middle_clicked();
        if r.rect.width() > 40.0 && r.contains_pointer() && !state.is_being_dragged {
            let at = Rect::from_center_size(pos2(r.rect.right() - 9.0, r.rect.center().y), vec2(14.0, 14.0));
            let x = ui.interact(at, id.with("close"), Sense::click());
            let t = theme(ui);
            let color = if x.hovered() { t.text } else { t.faint };
            w::icon_at(ui.painter(), Icon::Close, at.shrink(1.5), color);
            close |= x.clicked();
        }
        if close {
            self.app.dock.close_panel(p);
        }
        if r.double_clicked_by(PointerButton::Primary) {
            self.app.dock.maximize(Some(p));
        }
        if r.clicked() || r.drag_started() {
            self.app.focus = p;
        }
        if r.contains_pointer() {
            w::hint(ui.ctx(), "Drag the tab to move the panel. Double-click to fill the window with it.");
        }
        r.context_menu(|ui| self.panel_menu(ui, p));
        r
    }
    fn top_bar_right_ui(
        &mut self,
        tiles: &Tiles<Panel>,
        ui: &mut Ui,
        tile: TileId,
        tabs: &Tabs,
        _: &mut f32,
    ) {
        let active = tabs.active.and_then(|t| tiles.get_pane(&t)).copied();
        let (Some(p), Some(room)) = (active, tiles.rect(tile)) else { return };
        if room.width() < 140.0 {
            return;
        }
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(5.0);
        let more = IconBtn::new(Icon::DotsVertical, "Panel menu").small().show(ui);
        w::menu_below(&more, |ui| self.panel_menu(ui, p));
        p.header(self.app, ui);
        let width = ui.min_rect().width() + 4.0;
        ui.data_mut(|d| d.insert_temp(buttons_id(tile), width));
    }
    fn tab_bar_height(&self, style: &egui::Style) -> f32 {
        // the theme isn't at hand here; a header is always as much higher than a row
        style.spacing.interact_size.y + if style.spacing.interact_size.y < 23.0 { 5.0 } else { 6.0 }
    }
    fn gap_width(&self, _: &egui::Style) -> f32 {
        theme::GAP
    }
    fn min_size(&self) -> f32 {
        56.0
    }
    fn simplification_options(&self) -> SimplificationOptions {
        SimplificationOptions {
            all_panes_must_have_tabs: true,
            prune_single_child_tabs: false,
            join_nested_linear_containers: true,
            ..Default::default()
        }
    }
    fn tab_bar_color(&self, v: &egui::Visuals) -> Color32 {
        // = theme.header, see theme::apply()
        v.window_fill.lerp_to_gamma(v.panel_fill, 0.4)
    }
    fn tab_bar_hline_stroke(&self, _: &egui::Visuals) -> Stroke {
        Stroke::NONE
    }
    fn resize_stroke(&self, ui: &Ui, id: Id, state: egui::HighlightState) -> Stroke {
        let hot = w::fade(ui, id.with("hot"), !matches!(state, egui::HighlightState::Idle));
        Stroke::new(theme::GAP, theme(ui).accent.gamma_multiply(hot))
    }
    fn drag_preview_stroke(&self, v: &egui::Visuals) -> Stroke {
        Stroke::new(1.5, v.hyperlink_color)
    }
    fn drag_preview_color(&self, v: &egui::Visuals) -> Color32 {
        v.hyperlink_color.gamma_multiply(0.16)
    }
    fn paint_drag_preview(&self, v: &egui::Visuals, p: &egui::Painter, _: Option<Rect>, rect: Rect) {
        let line = self.drag_preview_stroke(v);
        p.rect(rect.shrink(1.0), theme::RADIUS, self.drag_preview_color(v), line, StrokeKind::Inside);
    }
    fn drag_ui(&mut self, tiles: &Tiles<Panel>, ui: &mut Ui, tile: TileId) {
        let t = theme(ui);
        let Some(p) = tiles.get_pane(&tile) else { return };
        let width = w::text_width(ui.painter(), p.title(), theme::bold(12.5)) + 28.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        ui.painter().rect(rect, theme::RADIUS, t.popup, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        w::text_in(ui.painter(), rect, p.title(), theme::bold(12.5), t.text, Align::Center);
    }
    fn on_edit(&mut self, _: EditAction) {
        self.changed = true;
    }
}

/// Where the width of the buttons in a header is remembered.
fn buttons_id(tile: TileId) -> Id {
    Id::unique("header buttons").with(tile)
}

/// Names of all workspaces: the built-in ones, then own ones.
pub fn workspaces(app: &App) -> Vec<String> {
    let own = app.memory.layouts.keys().filter(|n| !WORKSPACES.iter().any(|w| w.0 == n.as_str()));
    WORKSPACES.iter().map(|w| w.0.to_string()).chain(own.cloned()).collect()
}

/// Asks for the name of a new workspace.
struct SaveWorkspace(String);

impl Dialog for SaveWorkspace {
    fn title(&self) -> Cow<'static, str> {
        "Save workspace".into()
    }
    fn width(&self) -> f32 {
        360.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        w::note(ui, "Keeps the arrangement of the panels under a name of its own.");
        let r = w::text_field(ui, &mut self.0, "Name");
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        let name = self.0.trim().to_owned();
        let free = !name.is_empty() && !WORKSPACES.iter().any(|w| w.0.eq_ignore_ascii_case(&name));
        match buttons(ui, "Save", free, &["Cancel"]) {
            Some(0) => app.dock.requests.push(Request::SaveAs(name)),
            None => return true,
            _ => {}
        }
        false
    }
}

pub(crate) const WORKSPACE_MENU: Sub = Sub {
    menu: "View/Workspace",
    at: 100,
    show: |app, ui| {
        for name in workspaces(app) {
            if MenuItem::new(&name).checked(app.dock.workspace == name).show(ui).clicked() {
                app.dock.show_workspace(&name);
            }
        }
    },
};

const fn workspace(
    id: &'static str,
    name: &'static str,
    keys: &'static [&'static str],
    run: fn(&mut App),
) -> Cmd {
    Cmd { id, name, keys, icon: Some(Icon::Layout), on: |app| app.start.is_none(), run, ..Cmd::NEW }
}

pub const CMDS: &[Cmd] = &[
    workspace("workspace-edit", "Workspace Edit", &["Alt+1"], |app| app.dock.show_workspace("Edit")),
    workspace("workspace-color", "Workspace Colour", &["Alt+2"], |app| app.dock.show_workspace(COLOUR)),
    workspace("workspace-audio", "Workspace Audio", &["Alt+3"], |app| app.dock.show_workspace("Audio")),
    workspace("workspace-captions", "Workspace Captions", &["Alt+4"], |app| {
        app.dock.show_workspace("Captions")
    }),
    workspace("workspace-export", "Workspace Export", &["Alt+5"], |app| app.dock.show_workspace("Export")),
    Cmd {
        help: "Puts the panels of this workspace back to where they were at first.",
        menu: "View/Workspace",
        at: 200,
        ..workspace("workspace-reset", "Reset workspace", &[], |app| app.dock.requests.push(Request::Reset))
    },
    Cmd {
        help: "Keeps this arrangement under a name of its own.",
        menu: "View/Workspace",
        at: 210,
        ..workspace("workspace-save", "Save workspace as…", &[], |app| {
            app.open(SaveWorkspace(String::new()))
        })
    },
    Cmd {
        help: "Removes the workspace shown, if it is one of your own.",
        menu: "View/Workspace",
        at: 220,
        on: |app| app.start.is_none() && !WORKSPACES.iter().any(|w| w.0 == app.dock.workspace),
        ..workspace("workspace-delete", "Delete workspace", &[], |app| {
            let name = app.dock.workspace.clone();
            app.dock.requests.push(Request::Delete(name));
        })
    },
    Cmd {
        id: "maximize-panel",
        name: "Maximize panel",
        help: "Fills the window with the panel used last, or goes back to all of them.",
        menu: "View",
        at: 220,
        icon: Some(Icon::Maximize),
        keys: &["Backtick"],
        on: |app| app.start.is_none(),
        checked: Some(|app| app.dock.maximized.is_some()),
        run: |app| {
            let p = if app.dock.maximized.is_some() { None } else { Some(app.focus) };
            app.dock.maximize(p);
        },
        ..Cmd::NEW
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Memory;

    #[test]
    fn the_meters_keep_their_width() {
        let share = |tree: &Tree<Panel>| {
            let column = tree.tiles.parent_of(tree.tiles.find_pane(&Meters).unwrap()).unwrap();
            let row = tree.tiles.get_container(tree.tiles.parent_of(column).unwrap()).unwrap();
            let Container::Linear(row) = row else { panic!("a row") };
            row.shares[column] / row.children.iter().map(|c| row.shares[*c]).sum::<f32>()
        };
        for width in [700.0, 1024.0, 1600.0, 3840.0] {
            let mut tree = default_tree("Edit");
            keep_meters(&mut tree, width, 0.0);
            let points = share(&tree) * width;
            assert!((71.9..=110.1).contains(&points), "{points} of {width}");
        }
    }

    #[test]
    fn arrangements_survive_saving() {
        for (name, plan) in WORKSPACES {
            let tree = build(name, plan);
            let mut memory = Memory::default();
            memory.layouts.insert(name.to_string(), serde_json::to_value(&tree).unwrap());
            assert_eq!(tree_of(name, &memory), tree, "{name}");
            // the export page has a picture of its own, with the crop
            for p in [if *name == "Export" { Panel::Export } else { Viewer }, Timeline] {
                assert!(tree.tiles.find_pane(&p).is_some(), "{name} needs {p:?}");
            }
        }
        let mut memory = Memory::default();
        memory.layouts.insert("Edit".into(), serde_json::json!({"from": "another version"}));
        assert_eq!(tree_of("Edit", &memory), default_tree("Edit"));
    }

    #[test]
    fn closed_panels_come_back_next_to_their_friends() {
        let mut tree = default_tree("Edit");
        let id = tree.tiles.find_pane(&Effects).unwrap();
        tree.remove_recursively(id);
        assert!(tree.tiles.find_pane(&Effects).is_none());
        for p in [Effects, Scopes, Mixer, Queue] {
            insert(&mut tree, p);
            assert!(tree.tiles.find_pane(&p).is_some());
        }
        let parent = |p| tree.tiles.parent_of(tree.tiles.find_pane(&p).unwrap());
        assert_eq!(parent(Effects), parent(Media));
        assert_eq!(parent(Scopes), parent(Inspector));
    }
}
