//! The dialogs. A new one is a struct that implements [`crate::Dialog`], opened with `app.open(..)`.
mod about;
pub mod beats;
pub mod help;
mod media;
pub mod notices;
pub mod preferences;
mod project;
pub mod record;
mod search;
mod shortcuts;
pub mod shots;
pub mod sound;
pub mod treat;

pub use about::About;
pub use media::{Missing, Properties, SaveTemplate, Templates, clean_up, collect_files};
pub use project::{FrameForm, GoTo, NewProject, ProjectSettings};
pub use search::Search;
pub use shortcuts::Shortcuts;

use crate::commands::Cmd;
use crate::icons::Icon;

pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "search",
        name: "Find a command…",
        help: "Type what you want to do; everything q-edit can do is in the list.",
        menu: "Help",
        at: 100,
        icon: Some(Icon::Search),
        keys: &["Ctrl+K"],
        typing: true,
        run: |app| app.open(Search::default()),
        ..Cmd::NEW
    },
    Cmd {
        id: "shortcuts",
        name: "Shortcuts",
        help: "All keys at a glance, and where they are changed.",
        menu: "Help",
        at: 101,
        icon: Some(Icon::Keyboard),
        keys: &["F1"],
        typing: true,
        run: |app| app.open(Shortcuts::default()),
        ..Cmd::NEW
    },
    Cmd {
        id: "log-folder",
        name: "Show the log files",
        help: "What q-edit wrote down about errors, to send along with a question.",
        menu: "Help",
        at: 200,
        icon: Some(Icon::FolderOpen),
        run: |_| crate::window::open_folder(&crate::window::log_folder()),
        ..Cmd::NEW
    },
    Cmd {
        id: "website",
        name: "q-edit on GitHub",
        help: "Opens the page of the project in your browser.",
        menu: "Help",
        at: 201,
        icon: Some(Icon::ExternalLink),
        run: |_| crate::window::open_link(crate::window::HOME_PAGE),
        ..Cmd::NEW
    },
    Cmd {
        id: "about",
        name: "About q-edit",
        menu: "Help",
        at: 300,
        icon: Some(Icon::Info),
        run: |app| app.open(About::default()),
        ..Cmd::NEW
    },
];
