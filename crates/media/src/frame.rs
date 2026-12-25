//! Decoded pictures as they travel from FFmpeg to the graphics card.
use qedit_core::{Fps, MediaInfo, MediaKind, Time};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    /// 8 bit 4:2:0: the planes Y, U, V one after the other, rows without padding; chroma sizes are
    /// rounded up. Always BT.709, limited range, whatever the file was.
    Yuv420,
    /// 4 bytes a pixel, sRGB, alpha not multiplied in. For pictures and videos with transparency.
    Rgba,
}

#[derive(Clone, Debug)]
pub struct Frame {
    /// Different for every decoded frame: what the renderer keys its textures by.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub layout: Layout,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32, layout: Layout, data: Vec<u8>) -> Frame {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        debug_assert_eq!(data.len(), Frame::bytes(width, height, layout));
        Frame { id: NEXT.fetch_add(1, Ordering::Relaxed), width, height, layout, data }
    }
    pub fn bytes(width: u32, height: u32, layout: Layout) -> usize {
        let (w, h) = (width as usize, height as usize);
        match layout {
            Layout::Yuv420 => w * h + 2 * w.div_ceil(2) * h.div_ceil(2),
            Layout::Rgba => w * h * 4,
        }
    }
}

/// Which pictures to decode: frame n of the result is the file at `start + n / fps * speed`
/// (minus instead of plus when reversed), scaled to width x height.
#[derive(Clone, Debug)]
pub struct FrameSpec {
    pub path: PathBuf,
    pub kind: MediaKind,
    pub info: MediaInfo,
    /// Time in the file.
    pub start: Time,
    pub speed: f64,
    pub reversed: bool,
    pub fps: Fps,
    pub width: u32,
    pub height: u32,
}
