//! Draws a moment of a sequence on the graphics card, see docs/ARCHITECTURE.md.
//!
//! [`scene()`] works out what is to be seen, [`Renderer`] draws it, [`Readback`] brings finished
//! pictures back to memory for the encoder and [`Scopes`] measures them.
mod edits;
mod effects;
mod flow;
pub mod geometry;
pub mod gpu;
pub mod grade;
pub mod lut;
mod moves;
mod passes;
pub mod readback;
pub mod renderer;
pub mod scene;
pub mod scopes;
pub mod text;

pub use geometry::*;
pub use gpu::*;
pub use grade::Grade;
pub use lut::Lut;
pub use readback::*;
pub use renderer::*;
pub use scene::*;
pub use scopes::*;
pub use text::{TextEngine, TextPicture};

/// The one text engine of the program, so that fonts are loaded only once.
pub fn text_engine() -> &'static TextEngine {
    static ENGINE: std::sync::OnceLock<TextEngine> = std::sync::OnceLock::new();
    ENGINE.get_or_init(TextEngine::new)
}
