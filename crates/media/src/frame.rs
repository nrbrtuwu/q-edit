//! Decoded pictures as they travel from FFmpeg to the graphics card.
use parking_lot::Mutex;
use qedit_core::{Fps, Media, MediaInfo, MediaKind, TICKS, Time, Warp};
use std::mem::take;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    /// 8 bit 4:2:0: the planes Y, U, V one after the other, rows without padding; chroma sizes are
    /// rounded up, chroma sits at the left as in H.264. Always BT.709, limited range, whatever the
    /// file was.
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
    /// The picture as RGBA, 4 bytes a pixel, for saving it or showing it without a renderer.
    pub fn rgba(&self) -> Vec<u8> {
        if self.layout == Layout::Rgba {
            return self.data.clone();
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let cw = w.div_ceil(2);
        let (luma, chroma) = self.data.split_at(w * h);
        let (cb, cr) = chroma.split_at(cw * h.div_ceil(2));
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let c = y / 2 * cw + x / 2;
                let l = (luma[y * w + x] as f32 - 16.0) * 1.164_384;
                let (u, v) = (cb[c] as f32 - 128.0, cr[c] as f32 - 128.0);
                let rgb = [l + 1.792_741 * v, l - 0.213_249 * u - 0.532_909 * v, l + 2.112_402 * u];
                out.extend(rgb.map(|v| (v + 0.5) as u8)); // stays within 0..=255
                out.push(255);
            }
        }
        out
    }
}

/// Pictures are big: their memory is used again instead of asking Windows for new pages each time.
static SPARE: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

/// len bytes with anything in them.
pub(crate) fn buffer(len: usize) -> Vec<u8> {
    let mut spare = SPARE.lock();
    match spare.iter().rposition(|b| b.len() == len) {
        Some(i) => spare.swap_remove(i),
        None => {
            drop(spare);
            vec![0; len]
        }
    }
}

pub(crate) fn recycle(data: Vec<u8>) {
    if data.len() < 1 << 16 {
        return;
    }
    let mut spare = SPARE.lock();
    spare.push(data);
    let mut old = vec![]; // freed after the lock
    while spare.len() > 24 || spare.iter().map(Vec::len).sum::<usize>() > 192 << 20 {
        old.push(spare.remove(0));
    }
    drop(spare);
}

impl Drop for Frame {
    fn drop(&mut self) {
        recycle(take(&mut self.data));
    }
}

/// Which pictures to decode: frame n of the result is the picture the file shows at
/// `start + n / fps * speed` (minus instead of plus when reversed, along the curve if there is one), scaled to
/// width x height.
#[derive(Clone, Debug)]
pub struct FrameSpec {
    pub path: PathBuf,
    pub kind: MediaKind,
    pub info: MediaInfo,
    /// Time in the file.
    pub start: Time,
    pub speed: f64,
    /// The speed changes: this says how, and `speed` doesn't count.
    pub warp: Option<Arc<Warp>>,
    pub reversed: bool,
    pub fps: Fps,
    pub width: u32,
    pub height: u32,
    /// The graphics card may decode; it only does where that is quicker (4K and the like).
    pub hw: bool,
    /// Leaves the computer to playing and editing: lower priority, fewer threads.
    pub background: bool,
    /// Only key pictures are decoded: ten times quicker, and near enough for an overview.
    pub keys: bool,
}

impl FrameSpec {
    /// Pictures of a file from the media pool, at normal speed. With `proxy` from its small copy, if
    /// it has one: the times are the same.
    pub fn of(media: &Media, proxy: bool, start: Time, fps: Fps, (width, height): (u32, u32)) -> FrameSpec {
        let (path, info) = match &media.proxy {
            Some(p) if proxy => (p.clone(), proxy_info(&media.info)),
            _ => (media.path.clone(), media.info.clone()),
        };
        let kind = media.kind;
        FrameSpec {
            path,
            kind,
            info,
            start,
            speed: 1.0,
            warp: None,
            reversed: false,
            fps,
            width,
            height,
            hw: false,
            background: false,
            keys: false,
        }
    }

    /// Time in the file that picture n shows.
    pub fn time(&self, n: i64) -> Time {
        let way = if self.reversed { -self.fps.time(n) } else { self.fps.time(n) };
        match &self.warp {
            None => self.start + way.scale(self.speed),
            Some(w) => Time(w.source(w.timeline(self.start.0 as f64) + way.0 as f64).round() as i64),
        }
    }
    /// Which picture shows this time in the file, with what is left over as a fraction.
    pub fn number(&self, source: Time) -> f64 {
        let way = match &self.warp {
            None => (source - self.start).secs() / self.speed,
            Some(w) => (w.timeline(source.0 as f64) - w.timeline(self.start.0 as f64)) / TICKS as f64,
        };
        way * self.fps.as_f64() * if self.reversed { -1.0 } else { 1.0 }
    }
}

/// What a file says about its small copy (see proxy.rs).
pub(crate) fn proxy_info(info: &MediaInfo) -> MediaInfo {
    let bt709 = || "bt709".to_string();
    MediaInfo {
        start: Time::ZERO,
        interlaced: false,
        codec: "h264".into(),
        pix_fmt: "yuv420p".into(),
        matrix: bt709(),
        transfer: bt709(),
        primaries: bt709(),
        range: "tv".into(),
        ..info.clone()
    }
}
