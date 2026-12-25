//! What is selected, in one place for all panels.
use crate::widgets::Picked;
use qedit_core::{Clip, ClipId, MarkerId, MediaId, Project, Time, TrackRef};

/// What is selected. Panels change it directly; what disappears from the project drops out by itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// Clips on the timeline of the open sequence; the last one leads: the inspector shows its values.
    pub clips: Picked<ClipId>,
    /// The track clicked last: where things are added and pasted.
    pub track: Option<TrackRef>,
    pub gap: Option<Gap>,
    pub transition: Option<Edge>,
    pub marker: Option<MarkerId>,
    /// Files in the media panel.
    pub media: Picked<MediaId>,
}

/// An empty stretch between two clips of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub track: TrackRef,
    pub from: Time,
    pub to: Time,
}

/// The start or the end of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub clip: ClipId,
    /// The start (`trans_in`), otherwise the end (`trans_out`).
    pub start: bool,
}

impl Selection {
    /// Nothing on the timeline is selected any more.
    pub fn clear(&mut self) {
        self.clips.clear();
        (self.gap, self.transition, self.marker) = (None, None, None);
    }
    /// Only these clips.
    pub fn set_clips(&mut self, clips: impl IntoIterator<Item = ClipId>) {
        self.clear();
        self.clips.set(clips);
    }
    /// The clip whose values are shown.
    pub fn lead<'a>(&self, p: &'a Project) -> Option<&'a Clip> {
        p.seq().clip(self.clips.lead()?)
    }
    /// Drops what isn't there any more, after an undo for example.
    pub(crate) fn tidy(&mut self, p: &Project) {
        let s = p.seq();
        self.clips.retain(|c| s.clip(c).is_some());
        self.media.retain(|m| p.media(m).is_some());
        self.marker = self.marker.filter(|m| s.markers.iter().any(|x| x.id == *m));
        self.track = self.track.filter(|t| s.track(*t).is_some());
        self.transition = self.transition.filter(|e| {
            s.clip(e.clip).is_some_and(|c| if e.start { c.trans_in.is_some() } else { c.trans_out.is_some() })
        });
        self.gap = self.gap.filter(|g| {
            let clear = |t: &qedit_core::Track| t.clips.iter().all(|c| c.end() <= g.from || c.start >= g.to);
            s.track(g.track).is_some_and(clear)
        });
    }
}
