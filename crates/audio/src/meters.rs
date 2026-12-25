//! Level and loudness meters.
use crate::{Biquad, RATE};
use qedit_core::TrackId;

/// Levels are linear amplitude (1.0 = full scale), left and right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meter {
    /// Falls back by 20 dB a second.
    pub peak: [f32; 2],
    /// Averaged over about 300 ms.
    pub rms: [f32; 2],
    /// The highest peak of the last 1.5 s.
    pub hold: [f32; 2],
    /// Went over full scale since reset_clip(). For the sum: before the limiter.
    pub clipped: bool,
    power: [f32; 2],
    age: [u32; 2],
}

impl Meter {
    pub(crate) fn feed(&mut self, block: &[[f32; 2]]) {
        if block.is_empty() {
            return;
        }
        let secs = block.len() as f32 / RATE as f32;
        let fall = 10f32.powf(-secs);
        let keep = (-secs / 0.3).exp();
        for ch in 0..2 {
            let (peak, sum) =
                block.iter().fold((0f32, 0f32), |(p, s), x| (p.max(x[ch].abs()), s + x[ch] * x[ch]));
            self.clipped |= peak > 1.0;
            self.peak[ch] = peak.max(self.peak[ch] * fall);
            self.power[ch] = self.power[ch] * keep + sum / block.len() as f32 * (1.0 - keep);
            self.rms[ch] = self.power[ch].sqrt();
            self.age[ch] = self.age[ch].saturating_add(block.len() as u32);
            if peak >= self.hold[ch] || self.age[ch] > RATE * 3 / 2 {
                self.hold[ch] = self.peak[ch];
                self.age[ch] = 0;
            }
        }
    }
}

/// Short-term loudness (EBU R128: K weighting, the last 3 s).
#[derive(Clone)]
struct Loudness {
    shelf: Biquad,
    high_pass: Biquad,
    sum: f64,
    count: u32,
    /// Mean power of the last 100 ms blocks.
    blocks: [f64; 30],
    filled: usize,
    next: usize,
}

impl Default for Loudness {
    fn default() -> Loudness {
        Loudness {
            shelf: Biquad::new([
                1.53512485958697,
                -2.69169618940638,
                1.19839281085285,
                -1.69065929318241,
                0.73248077421585,
            ]),
            high_pass: Biquad::new([1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621]),
            sum: 0.0,
            count: 0,
            blocks: [0.0; 30],
            filled: 0,
            next: 0,
        }
    }
}

impl Loudness {
    fn feed(&mut self, block: &[[f32; 2]]) {
        for x in block {
            let y = self.high_pass.run(self.shelf.run([x[0] as f64, x[1] as f64]));
            self.sum += y[0] * y[0] + y[1] * y[1];
            self.count += 1;
            if self.count == RATE / 10 {
                self.blocks[self.next] = self.sum / self.count as f64;
                self.next = (self.next + 1) % 30;
                self.filled = (self.filled + 1).min(30);
                (self.sum, self.count) = (0.0, 0);
            }
        }
    }
    fn value(&self) -> Option<f32> {
        let mean = self.blocks[..self.filled].iter().sum::<f64>() / self.filled as f64;
        (self.filled > 0 && mean > 1e-7).then(|| (-0.691 + 10.0 * mean.log10()) as f32)
    }
}

/// What the mixer measured: the sum and every audio track of the sequence.
#[derive(Clone, Default)]
pub struct Meters {
    pub master: Meter,
    pub tracks: Vec<(TrackId, Meter)>,
    loudness: Loudness,
}

impl Meters {
    /// Short-term loudness of the sum in LUFS; None while there is nothing to measure.
    pub fn lufs(&self) -> Option<f32> {
        self.loudness.value()
    }
    pub fn track(&self, id: TrackId) -> Meter {
        self.tracks.iter().find(|t| t.0 == id).map_or_else(Meter::default, |t| t.1)
    }
    /// Turns the clipping lights off.
    pub fn reset_clip(&mut self) {
        self.master.clipped = false;
        self.tracks.iter_mut().for_each(|t| t.1.clipped = false);
    }
    pub(crate) fn feed_master(&mut self, block: &[[f32; 2]]) {
        let clipped = self.master.clipped;
        self.master.feed(block);
        self.master.clipped |= clipped;
        self.loudness.feed(block);
    }
    pub(crate) fn feed_track(&mut self, id: TrackId, block: &[[f32; 2]]) {
        let i = self.tracks.iter().position(|t| t.0 == id).unwrap_or_else(|| {
            self.tracks.push((id, Meter::default()));
            self.tracks.len() - 1
        });
        self.tracks[i].1.feed(block);
    }
}
