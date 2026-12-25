//! Progress and cancelling of everything that takes long.
use crate::tools::Kill;
use anyhow::{Result, bail};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Arc, Weak};

/// How far a task is, from 0 to 1. The task sets it, the interface reads it whenever it draws.
#[derive(Clone, Debug, Default)]
pub struct Progress(Arc<AtomicU32>);

impl Progress {
    pub fn new() -> Progress {
        Progress::default()
    }
    pub fn set(&self, part: f64) {
        self.0.store((part.clamp(0.0, 1.0) as f32).to_bits(), Relaxed);
    }
    pub fn get(&self) -> f64 {
        f32::from_bits(self.0.load(Relaxed)) as f64
    }
}

/// Stops a task from any thread. The programs it has started are ended at once, so that a task
/// waiting for one of them stops too.
#[derive(Clone, Default)]
pub struct Cancel(Arc<State>);

#[derive(Default)]
struct State {
    on: AtomicBool,
    programs: Mutex<Vec<Weak<Kill>>>,
    parts: Mutex<Vec<Weak<State>>>,
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    pub fn cancel(&self) {
        self.0.on.store(true, SeqCst);
        for p in self.0.programs.lock().drain(..).filter_map(|p| p.upgrade()) {
            p.now();
        }
        let parts: Vec<_> = self.0.parts.lock().drain(..).filter_map(|p| p.upgrade()).collect();
        parts.into_iter().for_each(|p| Cancel(p).cancel());
    }
    pub fn cancelled(&self) -> bool {
        self.0.on.load(SeqCst)
    }
    /// For `?` in the middle of a task.
    pub fn check(&self) -> Result<()> {
        if self.cancelled() {
            bail!("Cancelled");
        }
        Ok(())
    }
    /// Cancelling this also cancels `part`.
    pub fn also(&self, part: &Cancel) {
        let mut all = self.0.parts.lock();
        all.retain(|p| p.strong_count() > 0);
        all.push(Arc::downgrade(&part.0));
        drop(all);
        if self.cancelled() {
            part.cancel();
        }
    }
    pub(crate) fn watch(&self, program: &Arc<Kill>) {
        let mut all = self.0.programs.lock();
        all.retain(|p| p.strong_count() > 0);
        all.push(Arc::downgrade(program));
        drop(all);
        if self.cancelled() {
            program.now();
        }
    }
}
