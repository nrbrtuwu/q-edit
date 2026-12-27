//! Finds where shots change. Every picture is compared, small, with those around it: a cut is where what comes before
//! and what comes after don't look alike, however they are moved a little. Flashes, shaking cameras and single broken
//! pictures aren't cuts, because the same picture is back after them.
use crate::frame::FrameSpec;
use crate::stream::FrameStream;
use anyhow::{Result, bail};
use std::collections::VecDeque;

const W: usize = 64;
const H: usize = 32;
const BLOCK: usize = 8;
/// How far a block is looked for, in small pixels.
const REACH: i32 = 4;
/// Neighbours that differ less than this belong together.
const SAME: f32 = 0.12;
/// Pictures looked at on both sides of a possible cut; as long as a flash may take.
const AROUND: usize = 12;

/// A picture as it is compared: brightness with the same mean and contrast for all, and its colours.
struct Small {
    gray: [u8; W * H],
    colors: [u16; 64],
    mean: f32,
    contrast: f32,
}

impl Small {
    fn new(rgba: &[u8]) -> Small {
        let mut colors = [0u16; 64];
        let mut luma = [0f32; W * H];
        for (l, p) in luma.iter_mut().zip(rgba.as_chunks::<4>().0) {
            *l = 0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2]);
            colors[usize::from(p[0] >> 6) << 4 | usize::from(p[1] >> 6) << 2 | usize::from(p[2] >> 6)] += 1;
        }
        let n = luma.len() as f32;
        let mean = luma.iter().sum::<f32>() / n;
        let contrast = (luma.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / n).sqrt();
        let k = 32.0 / contrast.max(5.0);
        Small { gray: luma.map(|l| ((l - mean) * k + 128.0) as u8), colors, mean, contrast }
    }
    /// White, black or one colour: nothing to compare.
    fn blank(&self) -> bool {
        self.contrast < 7.0 || self.mean > 205.0
    }
}

/// 0 = the same, 1 = nothing in common.
fn distance(a: &Small, b: &Small) -> f32 {
    // most neighbours are so alike that nothing has to be looked for
    let still = alike(a, b, 0);
    if still < SAME { still } else { alike(a, b, REACH) }
}

/// distance() with blocks looked for up to `reach` pixels away.
fn alike(a: &Small, b: &Small, reach: i32) -> f32 {
    let mut rest = 0;
    for y in (0..H).step_by(BLOCK) {
        for x in (0..W).step_by(BLOCK) {
            let mut best = u32::MAX;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (sx, sy) = (x as i32 + dx, y as i32 + dy);
                    if sx < 0 || sy < 0 || sx as usize + BLOCK > W || sy as usize + BLOCK > H {
                        continue;
                    }
                    let mut sum = 0u32;
                    for row in 0..BLOCK {
                        let (i, j) = ((y + row) * W + x, (sy as usize + row) * W + sx as usize);
                        let pairs = a.gray[i..i + BLOCK].iter().zip(&b.gray[j..j + BLOCK]);
                        sum += pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum::<u32>();
                    }
                    best = best.min(sum);
                }
            }
            rest += best;
        }
    }
    let shape = (rest as f32 / (W * H) as f32 / 20.0).min(1.0);
    let other: u32 = a.colors.iter().zip(&b.colors).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    0.65 * shape + 0.35 * other as f32 / (2 * W * H) as f32
}

/// How surely each picture of a clip is the first one of a new shot.
#[derive(Clone, Debug, Default)]
pub struct Shots {
    scores: Vec<u8>,
}

impl Shots {
    /// Reads `count` pictures from where `spec` starts. `go_on` is told how far it is, 0..1, and may end it.
    pub fn find(spec: &FrameSpec, count: usize, mut go_on: impl FnMut(f32) -> bool) -> Result<Shots> {
        let spec =
            FrameSpec { width: W as u32, height: H as u32, background: true, keys: false, ..spec.clone() };
        let mut stream = FrameStream::open(&spec)?;
        let mut scores = vec![0u8; count];
        // the pictures around `at`, and how much each differs from the one before it
        let mut near: VecDeque<(Small, f32)> = VecDeque::new();
        let (mut first, mut read, mut ended) = (0, 0, false);
        for (at, score) in scores.iter_mut().enumerate() {
            while !ended && read < count && read <= at + AROUND {
                let Some(f) = stream.next() else {
                    ended = true;
                    break;
                };
                let s = Small::new(&f.rgba());
                let step = near.back().map_or(0.0, |(last, _)| distance(last, &s));
                near.push_back((s, step));
                read += 1;
            }
            if at % 32 == 0 && !go_on(at as f32 / count as f32) {
                bail!("Cancelled");
            }
            while first + AROUND < at {
                near.pop_front();
                first += 1;
            }
            if at > 0 && at < read {
                *score = (surely(&near, at - first) * 255.0) as u8;
            }
        }
        Ok(Shots { scores })
    }

    /// The pictures that start a new shot. `more`: 0 = only the clearest, 100 = everything that might be one;
    /// `shortest`: pictures a shot has at least.
    pub fn cuts(&self, more: f64, shortest: usize) -> Vec<usize> {
        let least = ((0.72 - 0.0056 * more.clamp(0.0, 100.0)) * 255.0) as u8;
        let mut found: Vec<usize> = (1..self.scores.len()).filter(|&i| self.scores[i] >= least).collect();
        // the clearest first; what is too close to one of them goes
        found.sort_by_key(|&i| (std::cmp::Reverse(self.scores[i]), i));
        let mut out: Vec<usize> = vec![];
        for i in found {
            if i >= shortest && out.iter().all(|o| o.abs_diff(i) >= shortest.max(1)) {
                out.push(i);
            }
        }
        out.sort_unstable();
        out
    }
    /// How many pictures were read.
    pub fn len(&self) -> usize {
        self.scores.len()
    }
    pub fn is_empty(&self) -> bool {
        self.scores.is_empty()
    }
}

/// How surely a shot starts at `i`: the smallest difference between what is before and what is after.
fn surely(near: &VecDeque<(Small, f32)>, i: usize) -> f32 {
    if near[i].1 < SAME {
        return 0.0;
    }
    // past white, black and flashes, which are brighter than what is on either side of them
    let bright = |k: usize| {
        let around = near[i.saturating_sub(AROUND)].0.mean.max(near[(i + AROUND).min(near.len() - 1)].0.mean);
        near[k].0.blank() || near[k].0.mean > around + 28.0
    };
    let mut before: Vec<usize> = (1..=2).filter_map(|d| i.checked_sub(d)).collect();
    let mut after: Vec<usize> = (i..i + 3).filter(|k| *k < near.len()).collect();
    if before.iter().any(|k| bright(*k)) {
        before.extend([4, 6, 9, AROUND].iter().filter_map(|d| i.checked_sub(*d)));
    }
    if after.iter().any(|k| bright(*k)) {
        after.extend([4, 6, 9, AROUND].iter().map(|d| i + d).filter(|k| *k < near.len()));
    }
    let pairs = before.iter().flat_map(|a| after.iter().map(move |b| (*a, *b)));
    let least = pairs.map(|(a, b)| distance(&near[a].0, &near[b].0)).fold(1.0, f32::min);
    // where everything moves fast, neighbours differ all the time
    let mut usual: Vec<f32> = [i.wrapping_sub(3), i.wrapping_sub(2), i.wrapping_sub(1), i + 2, i + 3, i + 4]
        .iter()
        .filter_map(|k| near.get(*k).map(|n| n.1))
        .collect();
    usual.sort_by(f32::total_cmp);
    (least - 0.6 * usual.get(usual.len() / 2).copied().unwrap_or(0.0)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{ff, q};
    use qedit_core::{Fps, Media, MediaId, Time};

    fn media(path: &std::path::Path) -> Media {
        let (kind, info) = crate::probe(path).unwrap();
        Media {
            id: MediaId(1),
            path: path.into(),
            rel: None,
            name: String::new(),
            kind,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            offline: false,
            beats: None,
        }
    }

    #[test]
    fn cuts_are_found_and_flashes_and_shaking_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        // five shots of 30 pictures: bars; a shaking still with a flash in it; patterns; the same dark; a fast pan
        ff(&format!(
            "-f lavfi -i smptehdbars=s=320x180:r=30:d=1 -t 0.03 -f lavfi -i mandelbrot=s=480x270:r=30:end_pts=1:start_scale=0.4 \
             -f lavfi -i testsrc2=s=320x180:r=30:d=1 -t 1 -f lavfi -i life=s=320x180:r=30:mold=10:ratio=0.2:seed=4 \
             -t 0.03 -f lavfi -i mandelbrot=s=1200x270:r=30:start_scale=0.2:end_pts=1 -filter_complex \
             [1]loop=29:1,setpts=N/30/TB,crop=320:180:80+9*sin(n*2.1):45+7*cos(n*1.7),\
             drawbox=c=white:t=fill:enable=between(n\\,12\\,14),setsar=1[b];\
             [3]trim=end_frame=30,scale=80:45,scale=320:180,eq=brightness=-0.3:contrast=0.3,setsar=1[d];\
             [4]loop=29:1,setpts=N/30/TB,crop=320:180:n*18:45,setsar=1[e];\
             [0]setsar=1[a];[2]setsar=1[c];[a][b][c][d][e]concat=n=5,format=yuv420p {}",
            q(&file)
        ));
        let spec = FrameSpec::of(&media(&file), false, Time::ZERO, Fps::new(30, 1), (64, 32));
        let shots = Shots::find(&spec, 150, |_| true).unwrap();
        assert_eq!((shots.len(), shots.cuts(50.0, 5)), (150, vec![30, 60, 90, 120]), "{:?}", shots.scores);
        assert!(shots.cuts(50.0, 40).len() < 4);
        assert!(Shots::find(&spec, 150, |x| x < 0.3).is_err());
    }
}
