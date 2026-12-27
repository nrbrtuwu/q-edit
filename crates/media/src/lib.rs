//! Everything that talks to FFmpeg and whisper.cpp. See docs/ARCHITECTURE.md.
pub mod art;
pub mod beats;
pub mod cache;
pub mod encoders;
pub mod frame;
pub mod job;
pub mod loudness;
pub mod pcm;
pub mod probe;
pub mod proxy;
pub mod shots;
pub mod silence;
pub mod store;
pub mod stream;
pub mod tools;
pub mod whisper;

#[cfg(test)]
mod testing;

pub use art::*;
pub use beats::*;
pub use cache::*;
pub use encoders::*;
pub use frame::*;
pub use job::*;
pub use pcm::*;
pub use probe::*;
pub use proxy::*;
pub use store::*;
pub use stream::*;
pub use tools::*;
