//! Pictures from files as textures: posters of projects and templates. They are read in the background; until then
//! there is simply none.
use crate::theme;
use egui::{
    Color32, ColorImage, Context, CornerRadius, Id, Painter, Rect, TextureHandle, TextureOptions, pos2, vec2,
};
use parking_lot::Mutex;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

enum Picture {
    Reading,
    Unreadable,
    There(TextureHandle),
}

type Cache = Arc<Mutex<HashMap<PathBuf, Picture>>>;

fn cache(ctx: &Context) -> Cache {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::unique("pictures")).clone())
}

/// The picture in a PNG or JPEG file. None = still being read, or there is none.
pub fn file(ctx: &Context, path: &Path) -> Option<TextureHandle> {
    let cache = cache(ctx);
    if let Some(p) = cache.lock().get(path) {
        return if let Picture::There(t) = p { Some(t.clone()) } else { None };
    }
    cache.lock().insert(path.to_owned(), Picture::Reading);
    let (ctx, path) = (ctx.clone(), path.to_owned());
    std::thread::spawn(move || {
        let picture = match image::open(&path) {
            Ok(p) => {
                let p = p.to_rgba8();
                let size = [p.width() as usize, p.height() as usize];
                let image = ColorImage::from_rgba_unmultiplied(size, p.as_raw());
                Picture::There(ctx.load_texture(path.to_string_lossy(), image, TextureOptions::LINEAR))
            }
            Err(e) => {
                log::debug!("{}: {e}", path.display());
                Picture::Unreadable
            }
        };
        cache.lock().insert(path, picture);
        ctx.request_repaint();
    });
    None
}

/// Whether some file is still being read.
pub fn reading(ctx: &Context) -> bool {
    cache(ctx).lock().values().any(|p| matches!(p, Picture::Reading))
}

/// Reads a file again the next time, because it changed.
pub fn forget(ctx: &Context, path: &Path) {
    cache(ctx).lock().remove(path);
}

/// Draws a picture in the middle of an area as large as it fits, keeping its shape. The place it takes.
pub fn fit(p: &Painter, texture: &TextureHandle, area: Rect, radius: impl Into<CornerRadius>) -> Rect {
    let s = texture.resolution_vec2();
    let scale = (area.width() / s.x).min(area.height() / s.y);
    let rect = Rect::from_center_size(area.center(), s * scale);
    let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), all));
    rect
}

/// Draws a picture so that it fills an area; what sticks out is cut off.
pub fn cover(p: &Painter, texture: &TextureHandle, area: Rect, radius: impl Into<CornerRadius>) {
    let s = texture.resolution_vec2();
    let scale = (area.width() / s.x).max(area.height() / s.y);
    let part = vec2(area.width() / (s.x * scale), area.height() / (s.y * scale));
    let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
    p.add(egui::epaint::RectShape::filled(area, radius, Color32::WHITE).with_texture(texture.id(), uv));
}

/// The program's logo, exactly on the pixels.
pub fn logo(p: &Painter, rect: Rect) {
    let px = (rect.width() * p.pixels_per_point()).round() as u32;
    let id = Id::unique("logo").with(px);
    let ctx = p.ctx();
    let texture = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let t = ctx.load_texture("logo", logo_image(px), TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    fit(p, &texture, rect, theme::RADIUS);
}

/// The logo with this many pixels a side. Small ones have their own drawing, which falls on whole pixels.
pub fn logo_image(px: u32) -> ColorImage {
    let svg: &[u8] = match px {
        16 | 32 => include_bytes!("../../../assets/small/logo-16.svg"),
        20 | 40 => include_bytes!("../../../assets/small/logo-20.svg"),
        24 | 48 => include_bytes!("../../../assets/small/logo-24.svg"),
        _ => include_bytes!("../../../assets/logo.svg"),
    };
    let tree = Tree::from_data(svg, &Options::default()).expect("a test reads the logo");
    let mut map = Pixmap::new(px, px).expect("a size above 0");
    let scale = px as f32 / tree.size().width();
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut map.as_mut());
    ColorImage::from_rgba_premultiplied([px as usize; 2], map.data())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("poster.jpg");
        image::RgbImage::from_pixel(48, 27, image::Rgb([200, 80, 20])).save(&good).unwrap();
        let ctx = Context::default();
        assert!(file(&ctx, &good).is_none(), "nobody waits for it");
        assert!(reading(&ctx));
        while reading(&ctx) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(file(&ctx, &good).unwrap().resolution(), [48, 27]);
        assert!(file(&ctx, &dir.path().join("missing.png")).is_none());
        assert_eq!(logo_image(24).resolution(), [24, 24]);
        assert_eq!(logo_image(90).resolution(), [90, 90]);
    }
}
