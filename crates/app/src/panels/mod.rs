//! The panels. Each one is a file with the same few things in it: `State` (what it remembers, `app.ui.media` and so
//! on), `show` (its content), `header` (buttons in its header), `CMDS` (its commands) and `can` / `act` (what Delete,
//! Copy and the like do in it). The table below is all the rest of the program knows about them.
use crate::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use egui::Ui;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Commands that mean something else in every panel. They go to the panel used last, or to the timeline if that one
/// has nothing of its own to select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    SelectAll,
    Deselect,
    Rename,
}

macro_rules! panels {
    ($($Name:ident $module:ident $title:literal $icon:ident $keys:expr, $own:literal;)*) => {
        $(pub mod $module;)*

        /// A panel.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Panel { $($Name),* }

        impl Panel {
            pub const ALL: &[Panel] = &[$(Panel::$Name),*];
            pub fn title(self) -> &'static str {
                match self { $(Panel::$Name => $title),* }
            }
            pub fn icon(self) -> Icon {
                match self { $(Panel::$Name => Icon::$icon),* }
            }
            pub(crate) fn show(self, app: &mut App, ui: &mut Ui) {
                match self { $(Panel::$Name => $module::show(app, ui)),* }
            }
            pub(crate) fn header(self, app: &mut App, ui: &mut Ui) {
                match self { $(Panel::$Name => $module::header(app, ui)),* }
            }
            /// Has things of its own to select, delete and copy.
            fn own(self) -> bool {
                match self { $(Panel::$Name => $own),* }
            }
            fn can(self, app: &App, what: Action) -> bool {
                match self { $(Panel::$Name => $module::can(app, what)),* }
            }
            fn act(self, app: &mut App, what: Action) {
                match self { $(Panel::$Name => $module::act(app, what)),* }
            }
        }

        /// What each panel remembers.
        #[derive(Default)]
        pub struct UiState { $(pub $module: $module::State,)* }

        impl UiState {
            /// Every panel by itself, so that one that can't be read doesn't cost the others.
            pub(crate) fn load(kept: &BTreeMap<String, Value>) -> UiState {
                UiState {
                    $($module: kept.get(stringify!($module))
                        .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default(),)*
                }
            }
            pub(crate) fn save(&self) -> BTreeMap<String, Value> {
                let all = [$((stringify!($module), serde_json::to_value(&self.$module))),*];
                all.into_iter().filter_map(|(k, v)| Some((k.to_string(), v.ok()?))).collect()
            }
        }

        const OPEN: &[Cmd] = &[$(Cmd {
            id: concat!("panel-", stringify!($module)),
            name: $title,
            help: "Shows this panel, or closes it if it is in front.",
            menu: "View/Panels",
            at: 110 + Panel::$Name as u16,
            icon: Some(Icon::$icon),
            keys: $keys,
            on: |app| app.start.is_none(),
            checked: Some(|app| app.dock.is_open(Panel::$Name)),
            run: |app| toggle(app, Panel::$Name),
            ..Cmd::NEW
        }),*];

        pub(crate) const CMDS: &[&[Cmd]] = &[OPEN, $($module::CMDS),*, crate::dialogs::treat::CMDS, crate::dialogs::shots::CMDS];
    };
}

// name, module, title, icon, keys to open it, whether it has things of its own to select
panels! {
    Media media "Media" Folder &["Shift+1"], true;
    Source source "Source" Film &["Shift+2"], false;
    Viewer viewer "Viewer" Monitor &["Shift+3"], false;
    Timeline timeline "Timeline" Timeline &["Shift+4"], true;
    Inspector inspector "Inspector" Inspector &["Shift+5"], false;
    Effects effects "Effects" Effects &["Shift+6"], true;
    Titles titles "Titles" Text &["Shift+7"], true;
    Mixer mixer "Mixer" Mixer &["Shift+8"], false;
    Meters meters "Meters" Speaker &[], false;
    Color color "Colour" ColorWheels &["Shift+0"], false;
    Scopes scopes "Scopes" Scopes &["Shift+9"], false;
    Captions captions "Captions" Caption &[], true;
    Markers markers "Markers" Marker &[], true;
    History history "History" History &[], false;
    Queue queue "Export queue" Queue &[], true;
    Export export "Export" Export &[], false;
    Sounds sounds "Sounds" Music &[], false;
}

fn toggle(app: &mut App, p: Panel) {
    let front = app.dock.is_visible(p) && app.focus == p;
    if front { app.dock.close_panel(p) } else { app.dock.show_panel(p) }
}

/// The panel a common command goes to right now; None = it makes no sense.
pub(crate) fn target(app: &App, what: Action) -> Option<Panel> {
    let p = if app.focus.own() { app.focus } else { Panel::Timeline };
    Some(p).filter(|p| app.start.is_none() && p.can(app, what))
}

pub(crate) fn act(app: &mut App, what: Action) {
    if let Some(p) = target(app, what) {
        p.act(app, what);
    }
}
