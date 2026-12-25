//! Work in the background: threads with a name, progress and a way to stop them, and the way back to the interface.
use crate::App;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

type Call = Box<dyn FnOnce(&mut App) + Send>;

/// Runs something on the interface thread, from any other one.
#[derive(Clone)]
pub struct Remote {
    calls: Sender<Call>,
    ctx: egui::Context,
}

impl Remote {
    /// `f` runs at the start of the next frame.
    pub fn run(&self, f: impl FnOnce(&mut App) + Send + 'static) {
        self.calls.send(Box::new(f)).ok();
        self.ctx.request_repaint();
    }
    /// Shows the next frame soon, e.g. because a thumbnail is ready.
    pub fn repaint(&self) {
        self.ctx.request_repaint();
    }
}

/// A task as its thread and the status bar see it.
#[derive(Clone)]
pub struct Job(Arc<Shared>);

struct Shared {
    name: String,
    note: Mutex<String>,
    /// f32 bits, 0..1; negative = unknown.
    progress: AtomicU32,
    cancel: AtomicBool,
    done: AtomicBool,
    can_cancel: bool,
    started: Instant,
    ctx: egui::Context,
}

impl Job {
    /// Tells how much is done, 0..1.
    pub fn progress(&self, part: f32) {
        self.0.progress.store(part.clamp(0.0, 1.0).to_bits(), Relaxed);
        self.0.ctx.request_repaint_after_secs(0.05);
    }
    /// A few words about what it is doing now, shown under its name.
    pub fn note(&self, text: impl Into<String>) {
        *self.0.note.lock() = text.into();
        self.0.ctx.request_repaint_after_secs(0.05);
    }
    /// True once somebody pressed Cancel: stop soon and return an error.
    pub fn cancelled(&self) -> bool {
        self.0.cancel.load(Relaxed)
    }
    pub fn cancel(&self) {
        self.0.cancel.store(true, Relaxed);
    }
    pub fn name(&self) -> &str {
        &self.0.name
    }
    /// What note() said last.
    pub fn text(&self) -> String {
        self.0.note.lock().clone()
    }
    /// None = it can't be told.
    pub fn part(&self) -> Option<f32> {
        Some(f32::from_bits(self.0.progress.load(Relaxed))).filter(|p| *p >= 0.0)
    }
    /// Whether this is the same task.
    pub(crate) fn same(&self, other: &Job) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn can_cancel(&self) -> bool {
        self.0.can_cancel
    }
    pub fn seconds(&self) -> f32 {
        self.0.started.elapsed().as_secs_f32()
    }
}

/// The tasks that are running.
pub struct Jobs {
    running: Vec<Job>,
    calls: Receiver<Call>,
    remote: Remote,
}

impl Jobs {
    pub fn new(ctx: &egui::Context) -> Jobs {
        let (tx, rx) = unbounded();
        Jobs { running: vec![], calls: rx, remote: Remote { calls: tx, ctx: ctx.clone() } }
    }
    /// A handle for threads of your own.
    pub fn remote(&self) -> Remote {
        self.remote.clone()
    }
    /// Runs `work` in a thread and then `done` with its result on the interface thread. It is listed in the status
    /// bar with a Cancel button; `work` has to look at `job.cancelled()` now and then.
    pub fn start<T: Send + 'static>(
        &mut self,
        name: impl Into<String>,
        work: impl FnOnce(&Job) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut App, anyhow::Result<T>) + Send + 'static,
    ) -> Job {
        let job = self.spawn(name.into(), true, work, done);
        self.running.push(job.clone());
        job
    }
    /// Like start(), but nobody needs to know: quick things like reading a file.
    pub fn quietly<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Job) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut App, anyhow::Result<T>) + Send + 'static,
    ) -> Job {
        self.spawn(String::new(), false, work, done)
    }
    fn spawn<T: Send + 'static>(
        &mut self,
        name: String,
        can_cancel: bool,
        work: impl FnOnce(&Job) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut App, anyhow::Result<T>) + Send + 'static,
    ) -> Job {
        let job = Job(Arc::new(Shared {
            name,
            note: Mutex::default(),
            progress: AtomicU32::new((-1f32).to_bits()),
            cancel: AtomicBool::new(false),
            done: AtomicBool::new(false),
            can_cancel,
            started: Instant::now(),
            ctx: self.remote.ctx.clone(),
        }));
        let (mine, remote) = (job.clone(), self.remote.clone());
        std::thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| work(&mine))).unwrap_or_else(|_| {
                Err(anyhow::anyhow!("Something went wrong inside q-edit. The log has details."))
            });
            mine.0.done.store(true, Relaxed);
            remote.run(move |app| done(app, result));
        });
        job
    }
    /// Listed tasks that are still running, oldest first.
    pub fn list(&self) -> &[Job] {
        &self.running
    }
    pub(crate) fn take_calls(&mut self) -> Vec<Call> {
        self.running.retain(|j| !j.0.done.load(Relaxed));
        self.calls.try_iter().collect()
    }
    pub fn cancel_all(&self) {
        self.running.iter().for_each(Job::cancel);
    }
}
