//! Undo and redo. Every step keeps the whole project; copies are cheap next to a frame of video,
//! and nothing can be forgotten.
use crate::Project;
use std::sync::Arc;

struct Step {
    label: String,
    /// The project before (undo list) or after (redo list) the step.
    project: Arc<Project>,
}

/// The project being edited and its history. All changes go through edit(), or, while something is
/// dragged, through begin() / live() / end(), which make one step out of the whole drag.
pub struct Editor {
    project: Arc<Project>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    open: Option<Step>,
    /// None: it was never saved like this, and has to be.
    saved: Option<Arc<Project>>,
    revision: u64,
    /// Steps kept.
    pub limit: usize,
}

impl Editor {
    pub fn new(project: Project) -> Editor {
        let project = Arc::new(project);
        Editor {
            saved: Some(project.clone()),
            project,
            undo: vec![],
            redo: vec![],
            open: None,
            revision: 1,
            limit: 300,
        }
    }
    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }
    /// Changes whenever the project does.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// One undoable step; nothing is kept if f changes nothing.
    pub fn edit<R>(&mut self, label: &str, f: impl FnOnce(&mut Project) -> R) -> R {
        self.end();
        self.begin(label);
        let r = self.live(f);
        self.end();
        r
    }
    /// Starts a step of many small changes. A begin() with the same label just goes on.
    pub fn begin(&mut self, label: &str) {
        if self.open.as_ref().is_some_and(|s| s.label == label) {
            return;
        }
        self.end();
        self.open = Some(Step { label: label.into(), project: self.project.clone() });
    }
    /// A change within begin() .. end(). Without a begin() it can't be undone (used for what isn't
    /// an edit, like the thumbnail of a media file).
    pub fn live<R>(&mut self, f: impl FnOnce(&mut Project) -> R) -> R {
        self.revision += 1;
        f(Arc::make_mut(&mut self.project))
    }
    /// Within begin() .. end(): back to how it was at begin(), to apply a drag afresh.
    pub fn restart(&mut self) {
        if let Some(s) = &self.open {
            self.project = s.project.clone();
            self.revision += 1;
        }
    }
    /// The project as it was at begin(), while a step is open.
    pub fn before(&self) -> Option<&Project> {
        self.open.as_ref().map(|s| &*s.project)
    }
    pub fn end(&mut self) {
        if let Some(s) = self.open.take()
            && s.project != self.project
        {
            self.undo.push(s);
            self.redo.clear();
            if self.undo.len() > self.limit {
                self.undo.remove(0);
            }
        }
    }
    /// Drops the step that is open, with its changes.
    pub fn cancel(&mut self) {
        self.restart();
        self.open = None;
    }
    pub fn editing(&self) -> bool {
        self.open.is_some()
    }
    /// The label of what was undone.
    pub fn undo(&mut self) -> Option<String> {
        self.end();
        let s = self.undo.pop()?;
        self.swap(s, true)
    }
    pub fn redo(&mut self) -> Option<String> {
        self.end();
        let s = self.redo.pop()?;
        self.swap(s, false)
    }
    fn swap(&mut self, s: Step, undone: bool) -> Option<String> {
        let now = std::mem::replace(&mut self.project, s.project);
        let step = Step { label: s.label.clone(), project: now };
        if undone {
            self.redo.push(step)
        } else {
            self.undo.push(step)
        }
        self.revision += 1;
        Some(s.label)
    }
    /// Labels of the steps, oldest first, and how many of them are done (the rest were undone).
    pub fn steps(&self) -> (Vec<&str>, usize) {
        let labels = self.undo.iter().chain(self.redo.iter().rev()).map(|s| s.label.as_str());
        (labels.collect(), self.undo.len())
    }
    /// Undoes or redoes until n steps are done.
    pub fn go_to(&mut self, n: usize) {
        self.end();
        while self.undo.len() > n && self.undo().is_some() {}
        while self.undo.len() < n && self.redo().is_some() {}
    }
    pub fn mark_saved(&mut self) {
        self.end();
        self.saved = Some(self.project.clone());
    }
    /// The project comes from somewhere else than its file, as after a crash: it has to be saved.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }
    pub fn dirty(&self) -> bool {
        !self.saved.as_ref().is_some_and(|s| Arc::ptr_eq(s, &self.project) || *s == self.project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fps;

    fn name(e: &Editor) -> &str {
        &e.project().seq().name
    }

    #[test]
    fn steps_are_undone_and_redone() {
        let mut e = Editor::new(Project::new(1920, 1080, Fps::default(), 1, 1));
        e.edit("Nothing", |_| ());
        assert!(e.undo().is_none());
        e.edit("One", |p| p.seq_mut().name = "one".into());
        e.begin("Drag");
        for i in 0..5 {
            e.restart();
            e.live(|p| p.seq_mut().name.push_str(&i.to_string()));
        }
        e.end();
        assert_eq!((name(&e), e.steps()), ("one4", (vec!["One", "Drag"], 2)));
        assert!(e.dirty());
        assert_eq!(e.undo().as_deref(), Some("Drag"));
        assert_eq!((name(&e), e.steps().1), ("one", 1));
        e.go_to(0);
        assert!(!e.dirty());
        e.go_to(2);
        assert_eq!(name(&e), "one4");
        e.mark_saved();
        e.begin("Drag");
        e.live(|p| p.seq_mut().name.clear());
        e.cancel();
        assert!(name(&e) == "one4" && !e.dirty());
        e.undo();
        e.edit("Two", |p| p.seq_mut().name = "two".into());
        assert!(e.redo().is_none());
    }
}
