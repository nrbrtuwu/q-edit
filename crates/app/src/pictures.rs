//! Pictures from files as textures: posters of projects and templates. They are read in the background; until then
//! there is simply none.
use crate::theme;
use egui::{
    Color32, ColorImage, Context, CornerRadius, Id, Painter, Rect, TextureHandle, TextureOptions, pos2, vec2,
};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Cache = Arc<Mutex<HashMap<PathBuf, Option<TextureHandle>>>>;

/// The picture in a PNG or JPEG file. None = still being read, or there is none.
pub fn file(ctx: &Context, path: &Path) -> Option<TextureHandle> {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::unique("pictures")).clone());
    if let Some(t) = cache.lock().get(path) {
        return t.clone();
    }
    cache.lock().insert(path.to_owned(), None);
    let (ctx, path, shared) = (ctx.clone(), path.to_owned(), cache.clone());
    std::thread::spawn(move || {
        if let Ok(p) = image::open(&path) {
            let p = p.to_rgba8();
            let size = [p.width() as usize, p.height() as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, p.as_raw());
            let texture = ctx.load_texture(path.to_string_lossy(), image, TextureOptions::LINEAR);
            shared.lock().insert(path, Some(texture));
            ctx.request_repaint();
        }
    });
    None
}

/// Reads a file again the next time, because it changed.
pub fn forget(ctx: &Context, path: &Path) {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::unique("pictures")).clone());
    cache.lock().remove(path);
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

/// The logo with this many pixels a side.
pub fn logo_image(px: u32) -> ColorImage {
    let size = egui::SizeHint::Size { width: px, height: px, maintain_aspect_ratio: true };
    let svg = include_bytes!("logo.svg");
    egui_extras::image::load_svg_bytes_with_size(svg, size, &Default::default())
        .unwrap_or_else(|_| ColorImage::filled([px as usize; 2], Color32::TRANSPARENT))
}
