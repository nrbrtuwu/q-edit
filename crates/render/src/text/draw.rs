//! Paints a layout: shadow, boxes, outline, letters, emoji.

use super::layout::{Glyph, Layout};
use super::{State, TextPicture, color};
use qedit_core::{Color, Text};
use rustybuzz::ttf_parser::{self, GlyphId, OutlineBuilder};
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

/// Graphics cards take no larger textures; what sticks out of this is far outside any frame.
const MAX_SIDE: f32 = 8192.0;

struct Outline(PathBuilder);

impl OutlineBuilder for Outline {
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

/// The outline of a glyph in font units.
pub(crate) fn glyph_path(face: &ttf_parser::Face, id: GlyphId) -> Option<Path> {
    let mut o = Outline(PathBuilder::new());
    face.outline_glyph(id, &mut o)?;
    o.0.finish()
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r < 0.5 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    // control points of a quarter circle
    let k = r * 0.448;
    let (x1, y1) = (x + w, y + h);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x1 - r, y);
    p.cubic_to(x1 - k, y, x1, y + k, x1, y + r);
    p.line_to(x1, y1 - r);
    p.cubic_to(x1, y1 - k, x1 - k, y1, x1 - r, y1);
    p.line_to(x + r, y1);
    p.cubic_to(x + k, y1, x, y1 - k, x, y1 - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + k, x + k, y, x + r, y);
    p.close();
    p.finish()
}

fn fill(mask: &mut Mask, path: &Path) {
    mask.fill_path(path, FillRule::Winding, true, Transform::identity());
}

/// Lays `color` over the picture where the mask covers, shifted by whole pixels.
fn paint(out: &mut Pixmap, mask: &[u8], color: Color, opacity: f32, shift: (i32, i32)) {
    let alpha = (color.a as f32 * opacity).round() as u32;
    if alpha == 0 {
        return;
    }
    let (w, h) = (out.width() as i32, out.height() as i32);
    let data = out.data_mut();
    let rgb = [color.r as u32, color.g as u32, color.b as u32];
    let (from, to) = (shift.0.max(0), w.min(w + shift.0));
    for y in shift.1.max(0)..h.min(h + shift.1) {
        let row = ((y - shift.1) * w) as usize;
        let cover = &mask[row + (from - shift.0) as usize..row + (to - shift.0).max(from - shift.0) as usize];
        let line = &mut data[((y * w + from) * 4) as usize..];
        for (n, chunk) in cover.chunks(32).enumerate() {
            // most of a text's picture is empty
            if chunk.iter().fold(0, |a, &m| a | m) == 0 {
                continue;
            }
            for (i, &m) in chunk.iter().enumerate().filter(|(_, m)| **m != 0) {
                let a = (m as u32 * alpha + 127) / 255;
                let px = &mut line[(n * 32 + i) * 4..][..4];
                for c in 0..3 {
                    px[c] = ((rgb[c] * a + px[c] as u32 * (255 - a) + 127) / 255) as u8;
                }
                px[3] = (a + (px[3] as u32 * (255 - a) + 127) / 255) as u8;
            }
        }
    }
}

/// Three box blurs in each direction, close to a Gaussian.
fn blur(mask: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 {
        return;
    }
    let mut line = vec![0u8; w.max(h)];
    let mut pass = |mask: &mut [u8], start: usize, step: usize, n: usize| {
        for (i, v) in line[..n].iter_mut().enumerate() {
            *v = mask[start + i * step];
        }
        let size = (2 * r + 1) as u32;
        let mut sum: u32 = line[..n.min(r + 1)].iter().map(|&v| v as u32).sum();
        for i in 0..n {
            mask[start + i * step] = ((sum + size / 2) / size) as u8;
            if i + r + 1 < n {
                sum += line[i + r + 1] as u32;
            }
            if i >= r {
                sum -= line[i - r] as u32;
            }
        }
    };
    for _ in 0..3 {
        (0..h).for_each(|y| pass(mask, y * w, 1, w));
        (0..w).for_each(|x| pass(mask, x, w, h));
    }
}

/// Blurs; a wide blur is done at half size, which looks the same and takes a quarter of the time.
fn soften(mask: &mut [u8], w: usize, h: usize, r: usize) {
    if r < 4 {
        return blur(mask, w, h, r);
    }
    let (sw, sh) = (w.div_ceil(2), h.div_ceil(2));
    let mut small = vec![0u8; sw * sh];
    for (y, row) in small.chunks_mut(sw).enumerate() {
        let (a, b) = (y * 2 * w, (y * 2 + 1).min(h - 1) * w);
        for (x, v) in row.iter_mut().enumerate() {
            let (l, r) = (x * 2, (x * 2 + 1).min(w - 1));
            *v = ((mask[a + l] as u32 + mask[a + r] as u32 + mask[b + l] as u32 + mask[b + r] as u32 + 2) / 4)
                as u8;
        }
    }
    blur(&mut small, sw, sh, r / 2);
    for (y, row) in mask.chunks_mut(w).enumerate() {
        let (a, b) = (y / 2, if y % 2 == 0 { (y / 2).saturating_sub(1) } else { (y / 2 + 1).min(sh - 1) });
        for (x, v) in row.iter_mut().enumerate() {
            let (c, d) =
                (x / 2, if x % 2 == 0 { (x / 2).saturating_sub(1) } else { (x / 2 + 1).min(sw - 1) });
            let near = 3 * small[a * sw + c] as u32 + small[a * sw + d] as u32;
            let far = 3 * small[b * sw + c] as u32 + small[b * sw + d] as u32;
            *v = ((3 * near + far + 8) / 16) as u8;
        }
    }
}

fn empty() -> TextPicture {
    TextPicture { id: 0, width: 1, height: 1, rgba: vec![0; 4], x: 0.0, y: 0.0, size: (0.0, 0.0) }
}

pub(crate) fn draw(text: &Text, state: State, l: &Layout) -> TextPicture {
    if l.height == 0.0 {
        return empty();
    }
    let fs = l.fs;
    let outline = fs * (text.outline.clamp(0.0, 100.0) as f32) / 100.0;
    let shadow = fs * (text.shadow.clamp(0.0, 100.0) as f32) / 100.0;
    let boxed = text.box_opacity > 0.0;
    let (pad_x, pad_y) = (fs * 0.32, fs * 0.14);
    let spread = if boxed { pad_x.max(outline) } else { outline };
    let margin = spread + shadow * 2.0 + fs * 0.3;
    let w = (l.width + 2.0 * margin).ceil().min(MAX_SIDE);
    let h = (l.height + 2.0 * margin).ceil().min(MAX_SIDE);
    // where the block's top left corner is in the picture
    let (left, top) = ((w - l.width) / 2.0, (h - l.height) / 2.0);
    let (wi, hi) = (w as u32, h as u32);
    let (Some(mut out), Some(blank)) = (Pixmap::new(wi, hi), Mask::new(wi, hi)) else { return empty() };

    let mut boxes = blank.clone();
    let mut word_boxes = blank.clone();
    let mut edges = blank.clone();
    let mut letters = blank.clone();
    let mut lit = blank.clone();
    let mut emoji: Option<Pixmap> = None;
    let faces: Vec<_> = l.fonts.iter().map(|f| (f.face(), fs / (f.ascent + f.descent))).collect();
    let stroke = Stroke {
        width: outline * 2.0,
        line_join: LineJoin::Round,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    let see_through = text.color.a < 255 || text.highlight_color.a < 255;
    let edge = |edges: &mut Mask, path: &Path| {
        if outline > 0.0 {
            if see_through {
                fill(edges, path);
            }
            if let Some(s) = path.stroke(&stroke, 1.0) {
                fill(edges, &s);
            }
        }
    };
    let shown = |g: &Glyph| g.word < state.words && g.letter < state.chars;

    for (n, line) in l.lines.iter().enumerate() {
        if line.glyphs.is_empty() {
            continue;
        }
        let (x0, y0) = (left + line.x, top + l.step * n as f32);
        if boxed {
            let (bw, bh) = (line.width + 2.0 * pad_x, fs + 2.0 * pad_y);
            let round = text.box_round.clamp(0.0, 100.0) as f32;
            // 20 % is the corner of the old versions, 100 % a pill
            let radius = if round <= 20.0 {
                fs * 0.011 * round
            } else {
                fs * 0.22 + (round - 20.0) / 80.0 * (bh / 2.0 - fs * 0.22)
            };
            if let Some(p) = rounded(x0 - pad_x, y0 - pad_y, bw, bh, radius) {
                fill(&mut boxes, &p);
            }
        }
        let active = |g: &Glyph| state.active == Some(g.word) && shown(g);
        if text.highlight_box {
            let span = line.glyphs.iter().filter(|g| active(g)).fold(None, |s: Option<(f32, f32)>, g| {
                let (a, b) = s.unwrap_or((g.x, g.x + g.advance));
                Some((a.min(g.x), b.max(g.x + g.advance)))
            });
            if let Some(p) =
                span.and_then(|(a, b)| rounded(x0 + a - fs * 0.08, y0, b - a + fs * 0.16, fs, fs * 0.18))
            {
                fill(&mut word_boxes, &p);
            }
        }
        for g in line.glyphs.iter().filter(|g| shown(g)) {
            let (face, k) = &faces[g.font];
            let (x, y) = (x0 + g.x, y0 + l.baseline + g.y);
            let id = GlyphId(g.id);
            if face.is_color_glyph(id) {
                let layer = match &mut emoji {
                    Some(p) => p,
                    None => emoji.insert(Pixmap::new(wi, hi).expect("same size as the picture")),
                };
                if color::draw(face, id, layer, x, y, *k, text.color) {
                    continue;
                }
            }
            let Some(path) =
                glyph_path(face, id).and_then(|p| p.transform(Transform::from_row(*k, 0.0, 0.0, -*k, x, y)))
            else {
                continue;
            };
            if active(g) && text.highlight_box {
                fill(&mut letters, &path);
                continue;
            }
            edge(&mut edges, &path);
            fill(if active(g) { &mut lit } else { &mut letters }, &path);
        }
        if text.underline {
            let visible = line.glyphs.iter().filter(|g| shown(g));
            let (a, b) = visible.fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(g.x), b.max(g.x + g.advance)));
            let thick = (fs * 0.06).max(1.0);
            let under = y0 + l.baseline + fs * 0.07;
            if let Some(r) = Rect::from_xywh(x0 + a, under, b - a, thick) {
                let path = PathBuilder::from_rect(r);
                edge(&mut edges, &path);
                fill(&mut letters, &path);
            }
        }
    }

    let box_alpha = (text.box_opacity.clamp(0.0, 100.0) / 100.0) as f32;
    if shadow > 0.0 {
        let mut s = blank.clone();
        let layers = [Some(&edges), Some(&letters), Some(&lit), boxed.then_some(&boxes)];
        for layer in layers.into_iter().flatten() {
            for (d, &v) in s.data_mut().iter_mut().zip(layer.data()) {
                *d = (*d).max(v);
            }
        }
        if let Some(e) = &emoji {
            for (d, v) in s.data_mut().iter_mut().zip(e.data().as_chunks::<4>().0.iter()) {
                *d = (*d).max(v[3]);
            }
        }
        soften(s.data_mut(), wi as usize, hi as usize, (shadow * 0.3).round() as usize);
        let shift = ((shadow * 0.4).round() as i32, (shadow * 0.7).round() as i32);
        paint(&mut out, s.data(), text.shadow_color, 1.0, shift);
    }
    if boxed {
        paint(&mut out, boxes.data(), text.box_color, box_alpha, (0, 0));
    }
    if text.highlight_box && state.active.is_some() {
        paint(&mut out, word_boxes.data(), text.highlight_color, 1.0, (0, 0));
    }
    if outline > 0.0 {
        paint(&mut out, edges.data(), text.outline_color, 1.0, (0, 0));
    }
    paint(&mut out, letters.data(), text.color, 1.0, (0, 0));
    if state.active.is_some() {
        paint(&mut out, lit.data(), text.highlight_color, 1.0, (0, 0));
    }
    if let Some(e) = &emoji {
        out.draw_pixmap(0, 0, e.as_ref(), &Default::default(), Transform::identity(), None);
    }

    TextPicture {
        id: 0,
        width: wi,
        height: hi,
        rgba: out.take(),
        x: -(w as f64) / 2.0,
        y: -(h as f64) / 2.0,
        size: (l.width as f64, l.height as f64),
    }
}
