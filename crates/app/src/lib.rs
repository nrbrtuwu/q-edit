//! The q-edit program: its window, panels and commands. `main.rs` only calls [`run`]; the rest is a library so that
//! tests can use the whole window without a screen, see [`testing`]. How to add to it is in `docs/UI.md`.
pub mod app;
pub mod cli;
pub mod commands;
pub mod dialogs;
pub mod dock;
pub mod drag;
pub mod files;
pub mod icons;
pub mod jobs;
mod keeping;
mod logfile;
pub mod masks;
pub mod overlay;
pub mod panels;
pub mod pictures;
pub mod playback;
pub mod safety;
pub mod selection;
pub mod settings;
mod start;
pub mod status;
mod taskbar;
#[cfg(feature = "testing")]
pub mod testing;
pub mod theme;
mod top;
pub mod transport;
pub mod widgets;
pub mod window;

pub use app::App;
pub use commands::Cmd;
pub use overlay::{Ask, Dialog, Tone};
pub use panels::{Action, Panel};
pub use window::run;

/// The version people see.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
