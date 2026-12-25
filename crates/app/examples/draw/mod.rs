//! What the examples draw with: svg files, boxes and text on one picture.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use resvg::tiny_skia::{
    Color, ColorU8, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Transform,
};
use resvg::usvg;
use rustybuzz::ttf_parser::{Face, OutlineBuilder};

/// A file of the repository.
pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

pub fn read(path: &str) -> String {
    std::fs::read_to_string(repo(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// An svg scaled to `height` pixels.
pub fn raster(svg: &str, height: u32) -> Pixmap {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("a drawing that can be read");
    let scale = height as f32 / tree.size().height();
    let mut map = Pixmap::new((tree.size().width() * scale).round() as u32, height).unwrap();
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut map.as_mut());
    map
}

/// A square picture of one colour from its opacity.
pub fn tinted(mask: &[u8], px: u32, fill: &str) -> Pixmap {
    let fill = color(fill).to_color_u8();
    let mut map = Pixmap::new(px, px).unwrap();
    for (pixel, &alpha) in map.pixels_mut().iter_mut().zip(mask) {
        *pixel = ColorU8::from_rgba(fill.red(), fill.green(), fill.blue(), alpha).premultiply();
    }
    map
}

/// `#RRGGBB`
pub fn color(hex: &str) -> Color {
    let part = |i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
    Color::from_rgba8(part(1), part(3), part(5), 255)
}

pub struct Canvas {
    pub map: Pixmap,
    fonts: [Vec<u8>; 2],
}

struct Pen(PathBuilder);

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Canvas {
    /// Empty (transparent). Text is set in Segoe UI like in the program, so this needs Windows.
    pub fn new(width: u32, height: u32) -> Canvas {
        let font = |name| std::fs::read(Path::new("C:/Windows/Fonts").join(name)).expect("Segoe UI");
        Canvas { map: Pixmap::new(width, height).unwrap(), fonts: [font("segoeui.ttf"), font("seguisb.ttf")] }
    }

    /// A filled box with round corners.
    pub fn block(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: &str) {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(color(fill));
        let mut path = PathBuilder::new();
        if radius > 0.0 {
            let (r, k) = (radius, radius * 0.4477);
            path.move_to(x + r, y);
            path.line_to(x + w - r, y);
            path.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
            path.line_to(x + w, y + h - r);
            path.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
            path.line_to(x + r, y + h);
            path.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
            path.line_to(x, y + r);
            path.cubic_to(x, y + k, x + k, y, x + r, y);
            path.close();
        } else {
            path.push_rect(Rect::from_xywh(x, y, w, h).unwrap());
        }
        self.map.fill_path(&path.finish().unwrap(), &paint, FillRule::Winding, Transform::identity(), None);
    }

    /// A picture, enlarged by whole pixels.
    pub fn put(&mut self, picture: &Pixmap, x: f32, y: f32, zoom: f32) {
        let paint = PixmapPaint { quality: FilterQuality::Nearest, ..PixmapPaint::default() };
        let place = Transform::from_row(zoom, 0.0, 0.0, zoom, x, y);
        self.map.draw_pixmap(0, 0, picture.as_ref(), &paint, place, None);
    }

    /// Writes from `x` on the baseline `y`; returns the width.
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, fill: &str, text: &str) -> f32 {
        let face = Face::parse(&self.fonts[bold as usize], 0).unwrap();
        let scale = size / face.units_per_em() as f32;
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(color(fill));
        let mut at = 0.0;
        for glyph in text.chars().map(|c| face.glyph_index(c).unwrap_or_default()) {
            let mut pen = Pen(PathBuilder::new());
            face.outline_glyph(glyph, &mut pen);
            if let Some(path) = pen.0.finish() {
                let place = Transform::from_row(scale, 0.0, 0.0, -scale, x + at, y);
                self.map.fill_path(&path, &paint, FillRule::Winding, place, None);
            }
            at += face.glyph_hor_advance(glyph).unwrap_or(0) as f32 * scale;
        }
        at
    }

    pub fn save(self, path: &Path) {
        let (width, height) = (self.map.width(), self.map.height());
        let rgba = self.map.take_demultiplied();
        let file = std::fs::File::create(path).expect("a place for the picture");
        PngEncoder::new_with_quality(file, CompressionType::Best, FilterType::Adaptive)
            .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
            .expect("the picture is written");
        println!("wrote {} ({width} x {height})", path.file_name().unwrap().to_string_lossy());
    }
}
