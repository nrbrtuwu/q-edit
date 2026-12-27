//! The beat of a song: where the beats are, how strong each one is, and which of them "every second one" means. They are
//! found in crates/media and remembered with the file.
use crate::Time;
use serde::{Deserialize, Serialize};

/// Written as [time, strength in %].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "(Time, u8)", into = "(Time, u8)")]
pub struct Beat {
    pub t: Time,
    /// 0 to 1; 1 = as strong as the strongest of the song.
    pub strength: f32,
}

impl From<(Time, u8)> for Beat {
    fn from((t, percent): (Time, u8)) -> Beat {
        Beat { t, strength: percent as f32 / 100.0 }
    }
}
impl From<Beat> for (Time, u8) {
    fn from(b: Beat) -> (Time, u8) {
        (b.t, (b.strength * 100.0).round().clamp(0.0, 100.0) as u8)
    }
}

/// What is known about the beat of a file. All times are times of the file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beats {
    /// The audio stream they were heard in.
    pub stream: u32,
    pub bpm: f64,
    /// The first beat that begins a bar (0 to 3); every fourth one after it does too.
    pub first: usize,
    pub beats: Vec<Beat>,
    /// Hits of the bass drum, on a beat or not.
    pub kicks: Vec<Time>,
    /// Where the song gets loud after a calm part.
    pub drops: Vec<Time>,
}

/// Which beats are meant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rhythm {
    /// Few in calm parts, many after a drop.
    #[default]
    Mixed,
    Every,
    Second,
    Fourth,
    Strong,
    Bass,
    Drop,
    /// Not beats that were found, but the markers of the timeline.
    Marker,
}

impl Rhythm {
    pub const ALL: [(Rhythm, &str); 8] = [
        (Rhythm::Mixed, "Mixed"),
        (Rhythm::Every, "Every beat"),
        (Rhythm::Second, "Every 2nd beat"),
        (Rhythm::Fourth, "Every 4th beat"),
        (Rhythm::Strong, "Strong beats"),
        (Rhythm::Bass, "Bass hits"),
        (Rhythm::Drop, "Drops"),
        (Rhythm::Marker, "Markers"),
    ];
}

impl Beats {
    /// The place of a beat in its bar, 0 to 3.
    pub fn place(&self, i: usize) -> usize {
        (i + 4 - self.first % 4) % 4
    }
    /// The first of a bar, or clearly stronger than those around it.
    pub fn strong(&self, i: usize) -> bool {
        let at = |i: usize| self.beats.get(i).map_or(0.0, |b| b.strength);
        let v = at(i);
        if v < 0.2 || self.place(i) == 0 {
            return v >= 0.2;
        }
        let around = &self.beats[i.saturating_sub(4)..(i + 5).min(self.beats.len())];
        let mean = around.iter().map(|b| b.strength).sum::<f32>() / around.len() as f32;
        v > 1.3 * mean && v >= i.checked_sub(1).map_or(0.0, at) && v >= at(i + 1)
    }
    /// The beats that are meant, in order; none for markers, which aren't known here.
    pub fn pick(&self, r: Rhythm) -> Vec<Beat> {
        let hit = |t: &Time| Beat { t: *t, strength: 1.0 };
        let some = |keep: &dyn Fn(usize) -> bool| {
            self.beats.iter().enumerate().filter(|(i, _)| keep(*i)).map(|(_, b)| *b).collect()
        };
        match r {
            Rhythm::Every => self.beats.clone(),
            Rhythm::Second => some(&|i| self.place(i).is_multiple_of(2)),
            Rhythm::Fourth => some(&|i| self.place(i) == 0),
            Rhythm::Strong => some(&|i| self.strong(i)),
            Rhythm::Bass => self.kicks.iter().map(hit).collect(),
            Rhythm::Drop => self.drops.iter().map(hit).collect(),
            Rhythm::Marker => vec![],
            Rhythm::Mixed => {
                let near = Time::from_secs(30.0 / self.bpm.max(30.0));
                let drops: Vec<usize> =
                    self.drops.iter().map(|&d| self.beats.partition_point(|b| b.t + near < d)).collect();
                // more than about three cuts a second is only noise
                let fast = if self.bpm > 200.0 { 2 } else { 1 };
                some(&|i| {
                    let since = drops.iter().rev().find(|&&d| d <= i).map(|d| i - d);
                    let step = match since {
                        Some(n) if n < 32 => fast,
                        Some(_) => 2,
                        None if !drops.is_empty() || i < self.first % 4 + 8 => 4,
                        None if ((i - self.first % 4) / 8).is_multiple_of(2) => fast,
                        None => 2,
                    };
                    self.place(i).is_multiple_of(step)
                })
            }
        }
    }
    /// The tempo was taken for half of what it is: a beat more between every two.
    pub fn twice(&mut self) {
        let mut all = Vec::with_capacity(self.beats.len() * 2);
        for w in self.beats.windows(2) {
            let between = Beat {
                t: w[0].t + (w[1].t - w[0].t).scale(0.5),
                strength: w[0].strength.min(w[1].strength) * 0.5,
            };
            all.extend([w[0], between]);
        }
        all.extend(self.beats.last());
        (self.beats, self.bpm, self.first) = (all, self.bpm * 2.0, self.first * 2 % 4);
    }
    /// The tempo was taken for twice of what it is: every second beat goes.
    pub fn half(&mut self) {
        let odd = self.first % 2;
        let kept = self.beats.iter().skip(odd).step_by(2).copied().collect();
        (self.beats, self.bpm, self.first) = (kept, self.bpm / 2.0, self.first % 4 / 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: usize) -> Beats {
        let beat = |i: usize| Beat {
            t: Time::from_secs(i as f64 * 0.5),
            strength: if i % 4 == 1 { 1.0 } else { 0.5 },
        };
        Beats { bpm: 120.0, first: 1, beats: (0..n).map(beat).collect(), ..Default::default() }
    }
    fn secs(b: &[Beat]) -> Vec<f64> {
        b.iter().map(|b| b.t.secs()).collect()
    }

    #[test]
    fn beats_are_counted_from_the_first_of_a_bar() {
        let mut b = song(10);
        assert_eq!(secs(&b.pick(Rhythm::Fourth)), [0.5, 2.5, 4.5]);
        assert_eq!(secs(&b.pick(Rhythm::Second)), [0.5, 1.5, 2.5, 3.5, 4.5]);
        assert_eq!(secs(&b.pick(Rhythm::Strong)), [0.5, 2.5, 4.5]);
        // an accent on another beat counts too
        b.beats[3].strength = 1.0;
        assert_eq!(secs(&b.pick(Rhythm::Strong)), [0.5, 1.5, 2.5, 4.5]);
    }

    #[test]
    fn mixed_gets_faster_after_the_drop() {
        let mut b = song(80);
        b.drops = vec![Time::from_secs(8.49)];
        let t = secs(&b.pick(Rhythm::Mixed));
        assert_eq!(t[..5], [0.5, 2.5, 4.5, 6.5, 8.5]);
        assert_eq!(t[5..7], [9.0, 9.5]);
        assert_eq!(t[t.len() - 2..], [38.5, 39.5]);
    }

    #[test]
    fn another_tempo_and_back() {
        let b = song(9);
        let mut c = b.clone();
        c.twice();
        assert_eq!((c.beats.len(), c.bpm, c.first), (17, 240.0, 2));
        assert_eq!(c.beats[2].t, b.beats[1].t);
        c.half();
        assert_eq!(c, Beats { first: 1, ..b.clone() });
        c.half();
        assert_eq!((secs(&c.beats), c.first), (vec![0.5, 1.5, 2.5, 3.5], 0));
        let json = serde_json::to_string(&b.beats[1]).unwrap();
        assert_eq!(json, format!("[{},100]", b.beats[1].t.0));
        assert_eq!(serde_json::from_str::<Beats>(&serde_json::to_string(&b).unwrap()).unwrap(), b);
    }
}
