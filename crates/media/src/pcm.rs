//! Decoded sound: 48 kHz stereo.
use qedit_core::{Clip, Media, Source};
use std::path::PathBuf;

pub const RATE: u32 = 48_000;

/// A whole audio stream of a file, processed the way a clip asks for. Sample 0 is the file's start
/// (reversed: its end), and it is already at the clip's speed: source time s of a clip is at
/// s / speed (reversed: (length of the file - s) / speed). Where the speed changes within the clip, it is at normal speed
/// and the mixer does the rest.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PcmKey {
    pub path: PathBuf,
    pub stream: u32,
    /// f64::to_bits
    pub speed: u64,
    pub keep_pitch: bool,
    pub reversed: bool,
    pub clean_voice: bool,
    /// Semitones higher, f64::to_bits. The length stays.
    pub pitch: u64,
}

impl PcmKey {
    pub fn of(media: &Media, clip: &Clip) -> Option<PcmKey> {
        let Source::Media { stream, .. } = clip.source else { return None };
        ((stream as usize) < media.info.audio.len()).then(|| PcmKey {
            path: media.path.clone(),
            stream,
            speed: if clip.ramp.is_empty() { clip.speed } else { 1.0 }.to_bits(),
            keep_pitch: clip.keep_pitch || clip.speed == 1.0 || !clip.ramp.is_empty(),
            reversed: clip.reversed,
            clean_voice: clip.clean_voice,
            pitch: (clip.pitch.clamp(-24.0, 24.0) + 0.0).to_bits(),
        })
    }
    pub fn speed(&self) -> f64 {
        f64::from_bits(self.speed)
    }
    /// How much faster it vibrates; 2 = an octave up.
    pub fn pitch(&self) -> f64 {
        (f64::from_bits(self.pitch) / 12.0).exp2()
    }
}

/// Random access to decoded sound, also while it is still being decoded.
#[allow(clippy::len_without_is_empty)]
pub trait Sound: Send + Sync {
    /// Fills out with the samples from `at` on; what lies outside the file is silent. False if some
    /// of them aren't decoded yet (they are silent then). Never waits: the audio thread calls it.
    fn read(&self, at: i64, out: &mut [[f32; 2]]) -> bool;
    /// Waits until everything up to `to` (or the end of the file) is decoded.
    fn wait(&self, to: i64);
    /// Waits only until from..to is decoded, which can be long before wait(to) would be through: what
    /// is asked for is decoded first.
    fn wait_for(&self, _from: i64, to: i64) {
        self.wait(to)
    }
    /// Length in samples; None until it is known.
    fn len(&self) -> Option<i64>;
    /// Why it can't be read, if it can't.
    fn error(&self) -> Option<String> {
        None
    }
}
