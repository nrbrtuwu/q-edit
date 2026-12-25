//! Pictures and waveforms of media for the timeline, as textures. Only this file knows where they come from: from the
//! art of the whole program, or in tests from a stand-in.
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use qedit_core::{Media, Time};
use qedit_media::{Peak, Peaks, Picture};
use std::collections::HashMap;
use std::sync::Arc;

/// How loud a sound is.
pub trait Sound {
    /// One value for every column on the screen: the first is for the file from `from` to `from + step` (seconds).
    /// A negative step goes backwards.
    fn columns(&self, from: f64, step: f64, out: &mut [Peak]);
}

impl Sound for Peaks {
    fn columns(&self, from: f64, step: f64, out: &mut [Peak]) {
        Peaks::columns(self, 0, from, step, out);
        if self.channels() < 2 {
            return;
        }
        // the louder one of both sides
        let mut right = vec![Peak::default(); out.len()];
        Peaks::columns(self, 1, from, step, &mut right);
        for (a, b) in out.iter_mut().zip(right) {
            *a = Peak { min: a.min.min(b.min), max: a.max.max(b.max), rms: a.rms.max(b.rms) };
        }
    }
}

/// Whoever makes them, in the background: what isn't ready is None, and the window is drawn again when it is.
pub trait Supply {
    /// The frame at t, or one close to it for the time being; `step` is the time it stands for on the screen.
    fn thumb(&self, m: &Media, t: Time, step: Time, height: u32) -> Option<Arc<Picture>>;
    fn sound(&self, m: &Media, stream: u32) -> Option<Arc<dyn Sound>>;
}

impl Supply for qedit_media::Art {
    fn thumb(&self, m: &Media, t: Time, step: Time, height: u32) -> Option<Arc<Picture>> {
        qedit_media::Art::thumb(self, m, t, step, height)
    }
    fn sound(&self, m: &Media, stream: u32) -> Option<Arc<dyn Sound>> {
        self.peaks(m, stream).map(|p| p as Arc<dyn Sound>)
    }
}

/// Pictures on the graphics card; what hasn't been seen for a while is let go.
#[derive(Default)]
pub struct Textures {
    all: HashMap<u64, (TextureHandle, u64)>,
    frame: u64,
    uploads: usize,
}

const KEEP: usize = 900;
/// New textures in one frame; more would be felt as a hitch.
const UPLOADS: usize = 24;

impl Textures {
    pub fn next_frame(&mut self) {
        self.frame += 1;
        self.uploads = 0;
        if self.all.len() > KEEP {
            let old = self.frame.saturating_sub(240);
            self.all.retain(|_, t| t.1 >= old);
        }
    }
    pub fn get(&mut self, ctx: &Context, p: &Picture) -> Option<TextureId> {
        if let Some((t, used)) = self.all.get_mut(&p.id) {
            *used = self.frame;
            return Some(t.id());
        }
        if self.uploads >= UPLOADS {
            ctx.request_repaint();
            return None;
        }
        self.uploads += 1;
        let image = ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba);
        let handle = ctx.load_texture("thumb", image, TextureOptions::LINEAR);
        let id = handle.id();
        self.all.insert(p.id, (handle, self.frame));
        Some(id)
    }
}
