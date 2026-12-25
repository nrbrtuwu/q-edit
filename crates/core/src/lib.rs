//! The project model of q-edit: what a project is made of and how it is edited. No I/O devices, no
//! GPU, no UI in here, so everything can be tested on its own.
pub mod edit;
pub mod effects;
pub mod history;
pub mod model;
pub mod paths;
pub mod props;
pub mod time;

pub use effects::*;
pub use history::*;
pub use model::*;
pub use props::*;
pub use time::*;
