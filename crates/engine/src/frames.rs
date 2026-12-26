//! Decoded pictures in memory, found by which picture of which file they are, however it was asked for.
use qedit_core::{Fps, Media, MediaKind, TICKS, Time};
use qedit_media::Frame;
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a file that couldn't be decoded is left alone.
const RETRY: Duration = Duration::from_secs(5);

/// A picture of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Key {
    pub file: u64,
    pub n: i64,
}

/// Which picture of a file is on screen at which time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Numbers {
    pub file: u64,
    pub rate: Option<Fps>,
    /// A picture counts from this much before its own time on, as in FrameStream.
    early: Time,
}

fn small(f: &Frame) -> usize {
    usize::from(f.data.len() <= SMALL)
}

/// Steps in which files with a varying frame rate are looked at; finer than any screen.
const FINE: Fps = Fps::new(480, 1);

impl Numbers {
    pub fn of(m: &Media) -> Numbers {
        let mut h = DefaultHasher::new();
        (&m.path, m.info.bytes, m.info.modified).hash(&mut h);
        let rate = match m.kind {
            MediaKind::Image => None,
            _ if m.info.vfr => Some(FINE),
            _ => Some(m.info.fps.unwrap_or_default()),
        };
        let early = rate.map_or(Time::ZERO, |r| Time((r.frame_dur().0 / 4).min(TICKS / 1000)));
        Numbers { file: h.finish(), rate, early }
    }
    pub fn key(&self, source: Time) -> Key {
        Key { file: self.file, n: self.rate.map_or(0, |r| r.frame(source + self.early)) }
    }
}

struct Entry {
    frame: Arc<Frame>,
    used: u64,
}

/// Pictures of at most so many bytes are small.
const SMALL: usize = 480 * 270 * 2;

/// Pictures up to a limit; the ones not used for longest go first. A picture may be there in several sizes. A quarter of
/// the memory is for small ones, which make dragging the playhead smooth: large ones never push them out.
pub(crate) struct Frames {
    map: HashMap<Key, Vec<Entry>>,
    /// Large and small ones by when they were used last.
    order: [BTreeMap<u64, Key>; 2],
    clock: u64,
    bytes: [usize; 2],
    pub limit: usize,
    broken: HashMap<u64, Instant>,
}

impl Frames {
    pub fn new(limit: usize) -> Frames {
        let (map, order, broken) = Default::default();
        Frames { map, order, clock: 0, bytes: [0; 2], limit, broken }
    }

    pub fn put(&mut self, key: Key, frame: Arc<Frame>) {
        self.clock += 1;
        let all = self.map.entry(key).or_default();
        if all.iter().any(|e| (e.frame.width, e.frame.height) == (frame.width, frame.height)) {
            return;
        }
        let i = small(&frame);
        self.bytes[i] += frame.data.len();
        self.order[i].insert(self.clock, key);
        all.push(Entry { frame, used: self.clock });
        self.trim();
    }

    pub fn trim(&mut self) {
        for (i, limit) in [self.limit - self.limit / 4, self.limit / 4].into_iter().enumerate() {
            while self.bytes[i] > limit
                && let Some((used, key)) = self.order[i].pop_first()
            {
                let Some(all) = self.map.get_mut(&key) else { continue };
                if let Some(n) = all.iter().position(|e| e.used == used) {
                    self.bytes[i] -= all.swap_remove(n).frame.data.len();
                }
                if all.is_empty() {
                    self.map.remove(&key);
                }
            }
        }
    }
    pub fn bytes(&self) -> usize {
        self.bytes.iter().sum()
    }

    /// The smallest picture that is at least this large, else the largest there is; and whether it is large enough.
    pub fn get(&mut self, key: Key, size: (u32, u32)) -> Option<(Arc<Frame>, bool)> {
        let all = self.map.get_mut(&key)?;
        let fits = |e: &Entry| e.frame.width >= size.0 && e.frame.height >= size.1;
        let enough = (0..all.len()).filter(|i| fits(&all[*i])).min_by_key(|i| all[*i].frame.width);
        let i = enough.or_else(|| (0..all.len()).max_by_key(|i| all[*i].frame.width))?;
        self.clock += 1;
        let order = &mut self.order[small(&all[i].frame)];
        order.remove(&all[i].used);
        order.insert(self.clock, key);
        all[i].used = self.clock;
        Some((all[i].frame.clone(), enough.is_some()))
    }

    pub fn has(&self, key: Key, size: (u32, u32)) -> bool {
        let fits = |e: &Entry| e.frame.width >= size.0 && e.frame.height >= size.1;
        self.map.get(&key).is_some_and(|all| all.iter().any(fits))
    }
    pub fn has_any(&self, key: Key) -> bool {
        self.map.contains_key(&key)
    }

    /// The closest picture of the same file, at most `reach` pictures away; earlier ones are preferred.
    pub fn near(&self, key: Key, reach: i64) -> Option<Key> {
        let there = |n| Some(Key { n, ..key }).filter(|k| self.map.contains_key(k));
        (1..=reach).find_map(|d| there(key.n - d).or_else(|| there(key.n + d)))
    }

    pub fn fail(&mut self, file: u64) {
        self.broken.insert(file, Instant::now());
    }
    /// The file couldn't be decoded a moment ago: nothing to wait for.
    pub fn broken(&self, file: u64) -> bool {
        self.broken.get(&file).is_some_and(|t| t.elapsed() < RETRY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_media::Layout;

    fn frame(w: u32, h: u32) -> Arc<Frame> {
        Arc::new(Frame::new(w, h, Layout::Yuv420, vec![0; Frame::bytes(w, h, Layout::Yuv420)]))
    }

    #[test]
    fn the_oldest_go_first_and_sizes_are_chosen() {
        let key = |n| Key { file: 1, n };
        let mut f = Frames::new(Frame::bytes(640, 640, Layout::Yuv420) * 4);
        (0..3).for_each(|n| f.put(key(n), frame(640, 640)));
        assert!(f.get(key(0), (640, 640)).unwrap().1);
        f.put(key(3), frame(640, 640));
        assert!(f.has(key(0), (640, 640)) && !f.has_any(key(1)) && f.has_any(key(2)));
        assert_eq!(f.near(key(5), 4), Some(key(3)));
        assert_eq!(f.near(key(9), 4), None);
        f.put(key(3), frame(32, 32));
        assert_eq!(f.get(key(3), (20, 20)).map(|(p, enough)| (p.width, enough)), Some((32, true)));
        assert_eq!(f.get(key(3), (999, 99)).map(|(p, enough)| (p.width, enough)), Some((640, false)));
        f.limit = 0;
        f.trim();
        assert!(f.bytes() == 0 && f.map.is_empty() && f.order.iter().all(|o| o.is_empty()));
    }
}
