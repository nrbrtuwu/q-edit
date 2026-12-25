//! Everything that talks to FFmpeg and whisper.cpp. See docs/ARCHITECTURE.md.
pub mod frame;
pub mod loudness;
pub mod pcm;
pub mod silence;
pub mod tools;
pub mod whisper;

pub use frame::*;
pub use pcm::*;
pub use tools::*;
