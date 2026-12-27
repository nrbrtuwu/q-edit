//! Playing, scrubbing and stills: brings decoding, the compositor and the sound together. See docs/ARCHITECTURE.md.
//!
//! [`Engine`] is what a viewer holds. It never blocks its caller: a thread of its own (director.rs) decides what is decoded
//! (feed.rs, frames.rs) and draws a few pictures ahead; another one (engine.rs) shows each when the sound gets there.
mod director;
mod engine;
pub mod export;
mod feed;
pub mod follow;
mod frames;
mod snapshot;
#[cfg(test)]
mod testing;

pub use engine::*;
pub use snapshot::snapshot;
