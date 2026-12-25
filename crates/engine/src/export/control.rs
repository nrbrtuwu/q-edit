//! Watching and steering an export from another thread.
use parking_lot::{Condvar, Mutex};
use qedit_media::Cancel;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A small picture of what is being written.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// 4 bytes a pixel, alpha not multiplied in.
    pub rgba: Vec<u8>,
}

/// Progress of an export, and the way to pause and stop it. Copies belong to the same export.
#[derive(Clone, Default)]
pub struct Control(Arc<Shared>);

#[derive(Default)]
struct Shared {
    cancel: Cancel,
    done: AtomicI64,
    total: AtomicI64,
    paused: Mutex<bool>,
    go: Condvar,
    state: Mutex<State>,
    /// Somebody looks at the pictures.
    watched: AtomicBool,
}

#[derive(Default)]
struct State {
    note: String,
    picture: Option<Arc<Picture>>,
    /// When how much was done, for the last few seconds.
    lately: VecDeque<(Instant, i64)>,
}

impl Control {
    pub fn new() -> Control {
        Control::default()
    }
    /// 0..1
    pub fn progress(&self) -> f64 {
        let total = self.0.total.load(Relaxed);
        if total <= 0 { 0.0 } else { (self.0.done.load(Relaxed) as f64 / total as f64).clamp(0.0, 1.0) }
    }
    /// Pictures written so far, and all of them (blocks of sound if there are no pictures).
    pub fn frames(&self) -> (i64, i64) {
        (self.0.done.load(Relaxed), self.0.total.load(Relaxed))
    }
    /// Pictures a second lately; 0 while that isn't known.
    pub fn speed(&self) -> f64 {
        let s = self.0.state.lock();
        let (Some(a), Some(b)) = (s.lately.front(), s.lately.back()) else { return 0.0 };
        let secs = (b.0 - a.0).as_secs_f64();
        if secs < 0.3 { 0.0 } else { (b.1 - a.1) as f64 / secs }
    }
    /// Time left at the speed of the last seconds; None while it can't be told.
    pub fn left(&self) -> Option<Duration> {
        let (done, total) = self.frames();
        let speed = self.speed();
        (speed > 0.0 && !self.paused()).then(|| Duration::from_secs_f64((total - done).max(0) as f64 / speed))
    }
    /// What it is doing, if that isn't just writing pictures.
    pub fn note(&self) -> String {
        self.0.state.lock().note.clone()
    }
    /// The picture written last, renewed about twice a second.
    pub fn picture(&self) -> Option<Arc<Picture>> {
        self.0.watched.store(true, Relaxed);
        self.0.state.lock().picture.clone()
    }
    pub fn pause(&self, on: bool) {
        *self.0.paused.lock() = on;
        self.0.state.lock().lately.clear();
        self.0.go.notify_all();
    }
    pub fn paused(&self) -> bool {
        *self.0.paused.lock()
    }
    /// Stops it soon; what was written so far is deleted.
    pub fn cancel(&self) {
        self.0.cancel.cancel();
        self.0.go.notify_all();
    }
    pub fn cancelled(&self) -> bool {
        self.0.cancel.cancelled()
    }

    pub(super) fn canceller(&self) -> &Cancel {
        &self.0.cancel
    }
    pub(super) fn begin(&self, total: i64) {
        self.0.total.store(total, Relaxed);
        self.0.done.store(0, Relaxed);
        self.0.state.lock().lately.clear();
    }
    pub(super) fn advance(&self, done: i64) {
        self.0.done.store(done, Relaxed);
        let (mut s, now) = (self.0.state.lock(), Instant::now());
        if s.lately.back().is_none_or(|l| now - l.0 > Duration::from_millis(100)) {
            s.lately.push_back((now, done));
            while s.lately.front().is_some_and(|f| now - f.0 > Duration::from_secs(5)) {
                s.lately.pop_front();
            }
        }
    }
    pub(super) fn say(&self, note: &str) {
        self.0.state.lock().note = note.into();
    }
    pub(super) fn watched(&self) -> bool {
        self.0.watched.load(Relaxed)
    }
    pub(super) fn show(&self, p: Picture) {
        self.0.state.lock().picture = Some(Arc::new(p));
    }
    /// Waits as long as it is paused; an error once it is cancelled.
    pub(super) fn go_on(&self) -> anyhow::Result<()> {
        let mut paused = self.0.paused.lock();
        while *paused && !self.cancelled() {
            self.0.go.wait_for(&mut paused, Duration::from_millis(500));
        }
        drop(paused);
        self.0.cancel.check()
    }
}
