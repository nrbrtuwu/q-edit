//! Mixing, playing and recording sound, all at 48 kHz stereo. See docs/ARCHITECTURE.md.
mod meters;
mod mixer;
mod output;
mod record;
pub mod sounds;
mod stretch;
mod treat;

pub use meters::{Meter, Meters};
pub use mixer::{CEILING, Mixer, SCRUB_LEN, Sounds};
pub use output::{Feed, Output, devices};
pub use qedit_media::RATE;
pub use record::{Input, Recorder, Recording, Sink, inputs};

/// Second order filter (transposed direct form II) for stereo sound.
#[derive(Clone, Copy)]
pub(crate) struct Biquad {
    /// b0 b1 b2 a1 a2, divided by a0
    pub c: [f64; 5],
    z: [[f64; 2]; 2],
}

impl Biquad {
    pub(crate) fn new(c: [f64; 5]) -> Biquad {
        Biquad { c, z: [[0.0; 2]; 2] }
    }
    pub(crate) fn clear(&mut self) {
        self.z = [[0.0; 2]; 2];
    }
    #[inline]
    pub(crate) fn run(&mut self, x: [f64; 2]) -> [f64; 2] {
        let [b0, b1, b2, a1, a2] = self.c;
        std::array::from_fn(|i| {
            let y = b0 * x[i] + self.z[i][0];
            self.z[i][0] = b1 * x[i] - a1 * y + self.z[i][1];
            self.z[i][1] = b2 * x[i] - a2 * y;
            y
        })
    }
}
