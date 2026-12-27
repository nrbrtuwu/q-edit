//! The project model of q-edit: what a project is made of and how it is edited. No I/O devices, no
//! GPU, no UI in here, so everything can be tested on its own.
pub mod autosave;
pub mod beats;
pub mod captions;
pub mod edit;
pub mod effects;
pub mod file;
pub mod history;
pub mod legacy;
pub mod mask;
pub mod model;
pub mod paths;
pub mod presets;
pub mod props;
pub mod ramp;
pub mod subtitles;
pub mod templates;
pub mod time;
pub mod treat;

pub use beats::*;
pub use effects::*;
pub use history::*;
pub use mask::*;
pub use model::*;
pub use presets::*;
pub use props::*;
pub use ramp::*;
pub use time::*;
pub use treat::*;
