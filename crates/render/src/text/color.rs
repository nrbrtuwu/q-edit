//! Colour emoji: the layers of a COLR glyph (Segoe UI Emoji).

use super::draw::glyph_path;
use qedit_core::Color;
use rustybuzz::ttf_parser::colr::{ClipBox, CompositeMode, GradientExtend, Paint, Painter};
use rustybuzz::ttf_parser::{self, GlyphId, RgbaColor};
use tiny_skia::{
    BlendMode, FillRule, GradientStop, LinearGradient, Mask, Path, PathBuilder, Pixmap, PixmapPaint, Point,
    RadialGradient, Rect, Shader, SpreadMode, Transform,
};

/// Draws one colour glyph with its origin at (x, y), `k` pixels per font unit. False when the
/// font has no layers for it, so its plain outline should be drawn.
pub(crate) fn draw(
    face: &ttf_parser::Face,
    id: GlyphId,
    onto: &mut Pixmap,
    x: f32,
    y: f32,
    k: f32,
    foreground: Color,
) -> bool {
    // a canvas around the glyph only, so clipping is cheap
    let em = face.units_per_em() as f32 * k;
    let advance = face.glyph_hor_advance(id).unwrap_or(0) as f32 * k;
    let (left, top) = ((x - em * 0.5).floor(), (y - em * 1.5).floor());
    let (w, h) = ((advance + em).ceil() as u32 + 1, (em * 2.0).ceil() as u32 + 1);
    let Some(canvas) = Pixmap::new(w, h) else { return false };
    let mut p = Emoji {
        face,
        layers: vec![(canvas, BlendMode::SourceOver)],
        clips: Vec::new(),
        transforms: vec![Transform::from_row(k, 0.0, 0.0, -k, x - left, y - top)],
        outline: None,
    };
    let c = foreground;
    let fg = RgbaColor::new(c.r, c.g, c.b, c.a);
    if face.paint_color_glyph(id, 0, fg, &mut p).is_none() {
        return false;
    }
    let canvas = &p.layers[0].0;
    onto.draw_pixmap(
        left as i32,
        top as i32,
        canvas.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    true
}

struct Emoji<'f, 'a> {
    face: &'f ttf_parser::Face<'a>,
    layers: Vec<(Pixmap, BlendMode)>,
    clips: Vec<Mask>,
    transforms: Vec<Transform>,
    /// The outline named last, not yet used.
    outline: Option<Path>,
}

impl Emoji<'_, '_> {
    fn now(&self) -> Transform {
        *self.transforms.last().expect("never emptied")
    }

    fn clip(&mut self, path: Option<Path>) {
        let (w, h) = (self.layers[0].0.width(), self.layers[0].0.height());
        let Some(mut mask) = self.clips.last().cloned().or_else(|| Mask::new(w, h)) else { return };
        match path {
            Some(p) if self.clips.is_empty() => {
                mask.fill_path(&p, FillRule::Winding, true, Transform::identity())
            }
            Some(p) => mask.intersect_path(&p, FillRule::Winding, true, Transform::identity()),
            None => mask.clear(),
        }
        self.clips.push(mask);
    }
}

fn skia(c: RgbaColor) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(c.red, c.green, c.blue, c.alpha)
}

fn stops(it: impl Iterator<Item = ttf_parser::colr::ColorStop>) -> Vec<GradientStop> {
    it.map(|s| GradientStop::new(s.stop_offset, skia(s.color))).collect()
}

fn spread(e: GradientExtend) -> SpreadMode {
    match e {
        GradientExtend::Pad => SpreadMode::Pad,
        GradientExtend::Repeat => SpreadMode::Repeat,
        GradientExtend::Reflect => SpreadMode::Reflect,
    }
}

impl<'a> Painter<'a> for Emoji<'_, 'a> {
    fn outline_glyph(&mut self, id: GlyphId) {
        let t = self.now();
        self.outline = glyph_path(self.face, id).and_then(|p| p.transform(t));
    }

    fn paint(&mut self, paint: Paint<'a>) {
        let t = self.now();
        let coords = self.face.variation_coordinates();
        let shader = match paint {
            Paint::Solid(c) => Some(Shader::SolidColor(skia(c))),
            Paint::LinearGradient(g) => {
                // the third point turns the gradient: its lines run parallel to p0-p2
                let (dx, dy) = (g.x2 - g.x0, g.y2 - g.y0);
                let len = (dx * dx + dy * dy).max(1e-6);
                let along = ((g.x1 - g.x0) * dx + (g.y1 - g.y0) * dy) / len;
                let end = Point::from_xy(g.x1 - along * dx, g.y1 - along * dy);
                LinearGradient::new(
                    Point::from_xy(g.x0, g.y0),
                    end,
                    stops(g.stops(0, coords)),
                    spread(g.extend),
                    t,
                )
            }
            Paint::RadialGradient(g) => RadialGradient::new(
                Point::from_xy(g.x0, g.y0),
                g.r0.max(0.0),
                Point::from_xy(g.x1, g.y1),
                g.r1.max(0.01),
                stops(g.stops(0, coords)),
                spread(g.extend),
                t,
            ),
            // rare: its first colour stands in
            Paint::SweepGradient(g) => g.stops(0, coords).next().map(|s| Shader::SolidColor(skia(s.color))),
        };
        let Some(shader) = shader else { return };
        let paint = tiny_skia::Paint { shader, ..Default::default() };
        let clip = self.clips.last();
        let layer = &mut self.layers.last_mut().expect("never emptied").0;
        match self.outline.take() {
            // simple glyphs: fill the outline just named
            Some(path) => layer.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), clip),
            // otherwise fill whatever the clips leave open
            None => {
                if let Some(all) = Rect::from_xywh(0.0, 0.0, layer.width() as f32, layer.height() as f32) {
                    let all = PathBuilder::from_rect(all);
                    layer.fill_path(&all, &paint, FillRule::Winding, Transform::identity(), clip);
                }
            }
        }
    }

    fn push_clip(&mut self) {
        let path = self.outline.take();
        self.clip(path);
    }

    fn push_clip_box(&mut self, b: ClipBox) {
        let path = Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max)
            .and_then(|r| PathBuilder::from_rect(r).transform(self.now()));
        self.clip(path);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        use CompositeMode as C;
        let mode = match mode {
            C::Clear => BlendMode::Clear,
            C::Source => BlendMode::Source,
            C::Destination => BlendMode::Destination,
            C::SourceOver => BlendMode::SourceOver,
            C::DestinationOver => BlendMode::DestinationOver,
            C::SourceIn => BlendMode::SourceIn,
            C::DestinationIn => BlendMode::DestinationIn,
            C::SourceOut => BlendMode::SourceOut,
            C::DestinationOut => BlendMode::DestinationOut,
            C::SourceAtop => BlendMode::SourceAtop,
            C::DestinationAtop => BlendMode::DestinationAtop,
            C::Xor => BlendMode::Xor,
            C::Plus => BlendMode::Plus,
            C::Screen => BlendMode::Screen,
            C::Overlay => BlendMode::Overlay,
            C::Darken => BlendMode::Darken,
            C::Lighten => BlendMode::Lighten,
            C::ColorDodge => BlendMode::ColorDodge,
            C::ColorBurn => BlendMode::ColorBurn,
            C::HardLight => BlendMode::HardLight,
            C::SoftLight => BlendMode::SoftLight,
            C::Difference => BlendMode::Difference,
            C::Exclusion => BlendMode::Exclusion,
            C::Multiply => BlendMode::Multiply,
            C::Hue => BlendMode::Hue,
            C::Saturation => BlendMode::Saturation,
            C::Color => BlendMode::Color,
            C::Luminosity => BlendMode::Luminosity,
        };
        let base = &self.layers[0].0;
        let layer = Pixmap::new(base.width(), base.height()).expect("same size as the first");
        self.layers.push((layer, mode));
    }

    fn pop_layer(&mut self) {
        if self.layers.len() > 1 {
            let (top, blend_mode) = self.layers.pop().expect("checked");
            let paint = PixmapPaint { blend_mode, ..Default::default() };
            let below = &mut self.layers.last_mut().expect("checked").0;
            below.draw_pixmap(0, 0, top.as_ref(), &paint, Transform::identity(), None);
        }
    }

    fn push_transform(&mut self, t: ttf_parser::Transform) {
        let t = self.now().pre_concat(Transform::from_row(t.a, t.b, t.c, t.d, t.e, t.f));
        self.transforms.push(t);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }
}
