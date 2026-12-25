//! One finished picture, waiting for it.
use anyhow::{Context, Result};
use image::RgbaImage;
use qedit_core::{Fps, Project, SeqId, Time};
use qedit_media::{Frame, FrameSpec, still};
use qedit_render::{Gpu, Need, Renderer, output, read_rgba, scene};
use std::collections::HashMap;
use std::sync::Arc;

/// What a sequence shows at `t`, drawn `width` x `height` pixels large from the original files: for "Save picture", freeze
/// frames, pictures of projects and templates. Takes a few tenths of a second; call it from a background thread. Files that
/// can't be read are left out.
pub fn snapshot(gpu: &Gpu, p: &Project, seq: SeqId, t: Time, width: u32, height: u32) -> Result<RgbaImage> {
    let scene = scene(p, seq, t);
    let k = (width as f64 / scene.width.max(1) as f64).max(height as f64 / scene.height.max(1) as f64);
    let decode = |n: &Need| {
        let m = p.media(n.media).filter(|m| !m.offline)?;
        let (w, h) = (m.info.width.max(1) as f64, m.info.height.max(1) as f64);
        // not larger than the file, and in full steps: the graphics card does the rest
        let mut f = 1.0f64;
        while f > 0.1 && f / 2.0 >= (n.size.0.abs() * k / w).max(n.size.1.abs() * k / h) {
            f /= 2.0;
        }
        let size = ((w * f).round().max(2.0) as u32, (h * f).round().max(2.0) as u32);
        let made = still(&FrameSpec::of(m, false, n.source, m.info.fps.unwrap_or(Fps::new(30, 1)), size));
        made.inspect_err(|e| log::warn!("{}: {e:#}", m.name)).ok().map(Arc::new)
    };
    let mut frames: HashMap<(u64, i64), Arc<Frame>> = HashMap::new();
    for some in scene.needs().chunks(4) {
        std::thread::scope(|s| {
            let work: Vec<_> = some.iter().map(|n| (n, s.spawn(move || decode(n)))).collect();
            for (n, w) in work {
                if let Ok(Some(f)) = w.join() {
                    frames.insert((n.clip.0, n.source.0), f);
                }
            }
        });
    }
    let (w, h) = (width.max(1), height.max(1));
    let picture = output(gpu, w, h);
    let find = |n: &Need| frames.get(&(n.clip.0, n.source.0)).cloned();
    Renderer::new(gpu).render_into(&scene, &find, w, h, &picture.create_view(&Default::default()));
    RgbaImage::from_raw(w, h, read_rgba(gpu, &picture)?).context("The picture has the wrong size")
}
