//! Pictures and waveforms of media for the timeline, as textures. Only this file knows where they come from.
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use qedit_core::{Media, Time};
use std::collections::HashMap;
use std::sync::Arc;

/// A small picture of a frame, 4 bytes a pixel.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// How loud a file is.
pub trait Sound {
    /// The highest peak and the average (RMS) between two moments of the file, 0..1.
    fn level(&self, from: Time, to: Time) -> (f32, f32);
}

/// Whoever makes them, in the background: what isn't ready is None, and the window is drawn again when it is.
pub trait Supply {
    /// The frame at t, about `height` pixels high, or one close to it for the time being.
    fn thumb(&self, m: &Media, t: Time, height: u32) -> Option<Arc<Picture>>;
    fn sound(&self, m: &Media, stream: u32) -> Option<Arc<dyn Sound>>;
}

struct Tex {
    /// Keeps the address that is its key from being used again.
    _picture: Arc<Picture>,
    handle: TextureHandle,
    used: u64,
}

/// Pictures on the graphics card; what hasn't been seen for a while is let go.
#[derive(Default)]
pub struct Art {
    pub supply: Option<Box<dyn Supply>>,
    textures: HashMap<usize, Tex>,
    frame: u64,
    uploads: usize,
}

const KEEP: usize = 900;
/// New textures in one frame; more would be felt as a hitch.
const UPLOADS: usize = 24;

impl Art {
    pub fn next_frame(&mut self) {
        self.frame += 1;
        self.uploads = 0;
        if self.textures.len() > KEEP {
            let old = self.frame.saturating_sub(240);
            self.textures.retain(|_, t| t.used >= old);
        }
    }
    pub fn thumb(&mut self, ctx: &Context, m: &Media, t: Time, height: u32) -> Option<TextureId> {
        let picture = self.supply.as_ref()?.thumb(m, t, height)?;
        let key = Arc::as_ptr(&picture) as usize;
        if let Some(t) = self.textures.get_mut(&key) {
            t.used = self.frame;
            return Some(t.handle.id());
        }
        if self.uploads >= UPLOADS {
            ctx.request_repaint();
            return None;
        }
        self.uploads += 1;
        let image = ColorImage::from_rgba_unmultiplied([picture.width, picture.height], &picture.rgba);
        let handle = ctx.load_texture("thumb", image, TextureOptions::LINEAR);
        let id = handle.id();
        self.textures.insert(key, Tex { _picture: picture, handle, used: self.frame });
        Some(id)
    }
    pub fn sound(&self, m: &Media, stream: u32) -> Option<Arc<dyn Sound>> {
        self.supply.as_ref()?.sound(m, stream)
    }
}
