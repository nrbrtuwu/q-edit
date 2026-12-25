//! Everything that talks to FFmpeg and whisper.cpp. See docs/ARCHITECTURE.md.
pub mod frame;
pub mod pcm;
pub mod tools;

pub use frame::*;
pub use pcm::*;
pub use tools::*;
