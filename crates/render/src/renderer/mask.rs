//! Masks. Their shapes are drawn with smooth edges by the processor, once for every size and place they are needed in, and
//! put together, softened and applied on the graphics card.
use super::*;
use crate::geometry::natural_size;
use qedit_core::{MaskForm, MaskMode, MaskNow, MaskPoint, straight};
use std::hash::{Hash, Hasher};
use tiny_skia::{FillRule, LineJoin, Path, PathBuilder, Stroke, Transform};

/// The place of a layer's picture on a canvas, as the masks need it.
#[derive(Clone, Copy)]
struct Onto {
    /// From picture pixels to those of the canvas.
    m: [f64; 4],
    at: (f64, f64),
    /// Size of the picture at a zoom of 100 %.
    size: (f64, f64),
    /// Pixels of the canvas per picture pixel.
    k: f64,
}

/// A shape drawn into memory: the part of the canvas around it, maybe smaller.
struct Drawn {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

fn bezier(points: &[MaskPoint], to: impl Fn((f64, f64)) -> (f32, f32)) -> Option<Path> {
    let mut b = PathBuilder::new();
    let first = to(points.first()?.at);
    b.move_to(first.0, first.1);
    for (i, p) in points.iter().enumerate() {
        let q = &points[(i + 1) % points.len()];
        let end = to(q.at);
        if straight(p, q) {
            b.line_to(end.0, end.1);
        } else {
            let one = to((p.at.0 + p.after.0, p.at.1 + p.after.1));
            let two = to((q.at.0 + q.before.0, q.at.1 + q.before.1));
            b.cubic_to(one.0, one.1, two.0, two.1, end.0, end.1);
        }
    }
    b.close();
    b.finish()
}

/// `path` with everything up to `grow` pixels around it, or without that much along its edge if it is negative.
fn draw(path: &Path, grow: f32, w: u32, h: u32) -> Option<Drawn> {
    let mut out = tiny_skia::Mask::new(w, h)?;
    out.fill_path(path, FillRule::Winding, true, Transform::identity());
    if grow.abs() > 0.01 {
        let stroke = Stroke { width: grow.abs() * 2.0, line_join: LineJoin::Round, ..Stroke::default() };
        if let Some(line) = path.stroke(&stroke, 1.0) {
            if grow > 0.0 {
                out.fill_path(&line, FillRule::Winding, true, Transform::identity());
            } else {
                let mut cut = tiny_skia::Mask::new(w, h)?;
                cut.fill_path(&line, FillRule::Winding, true, Transform::identity());
                for (a, b) in out.data_mut().iter_mut().zip(cut.data()) {
                    *a = (*a as u32 * (255 - *b as u32) / 255) as u8;
                }
            }
        }
    }
    Some(Drawn { w, h, data: out.take() })
}

impl Renderer {
    /// How much of a layer its masks let through, as a canvas like `to`. `spot` is the layer's place on that.
    fn cover(&mut self, l: &Layer, spot: &Spot, size: (f64, f64), to: &Canvas) -> Canvas {
        let way = |v: f64, whole: f64, flip: bool| v / whole.max(1e-6) * if flip { -1.0 } else { 1.0 };
        let (kx, ky) = (way(spot.w, size.0, l.flip.0), way(spot.h, size.1, l.flip.1));
        let m = [spot.m[0] * kx, spot.m[1] * kx, spot.m[2] * ky, spot.m[3] * ky];
        let k = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let onto = Onto { m, at: (spot.x, spot.y), size, k };
        // a first mask that takes something away takes it from the whole picture
        let start = if l.masks.first().is_some_and(|m| m.mode == MaskMode::Add) { 0.0 } else { 1.0 };
        let mut all: Option<Canvas> = None;
        for m in &l.masks {
            let mut next = self.work.canvas(to.w, to.h);
            let mut n = Numbers::of(&next);
            n.p[1] = [m.mode as u32 as f32, m.invert as u32 as f32, m.opacity as f32, start];
            n.p[2][2] = all.is_none() as u32 as f32;
            let shape = self.shape(m, &onto, to);
            let mut soft = None;
            let view = shape.map(|(view, size, corner, q, sigma)| {
                n.p[0] = [corner.0 as f32, corner.1 as f32, q as f32, 0.0];
                (n.p[2][0], n.p[2][1], n.p[2][3]) = (size.0 as f32, size.1 as f32, 1.0);
                if sigma <= 0.0 {
                    return view;
                }
                let mut c = self.work.canvas(size.0, size.1);
                let copy = Draw::copy(&c, size, (0.0, 0.0), 1.0);
                self.work.pass(Pipe::Draw, &mut c, &[&view], &copy);
                let c = self.blur(c, sigma);
                let view = c.view();
                soft = Some(c);
                view
            });
            let before = all.as_ref().map(Canvas::view);
            let blank = to.view();
            let views = [before.as_ref().unwrap_or(&blank), view.as_ref().unwrap_or(&blank)];
            self.work.pass(Pipe::MaskShape, &mut next, &views, &n);
            soft.into_iter().chain(all.replace(next)).for_each(|c| self.work.give(c));
        }
        all.unwrap_or_else(|| self.work.canvas(to.w, to.h))
    }

    /// The shape of one mask as a texture with one channel: its size, the texel at the canvas' corner, its texels per pixel
    /// of the canvas and how much it still has to be blurred. None when nothing of it is to be seen.
    #[allow(clippy::type_complexity)]
    fn shape(
        &mut self,
        m: &MaskNow,
        onto: &Onto,
        to: &Canvas,
    ) -> Option<(TextureView, (u32, u32), (f64, f64), f64, f64)> {
        // a soft edge fades over about four times the blur's sigma
        let sigma = m.feather * onto.k / 4.0;
        let sigma = if sigma < 0.15 { 0.0 } else { sigma };
        // what gets blurred needn't be sharp before
        let q = 0.5f64.powi((sigma / 3.0).max(1.0).log2().floor() as i32);
        let form = matches!(m.form, MaskForm::Path(_));
        let points = m.outline(onto.size, if form { 0.0 } else { m.grown() });
        let grow = if form { m.grown() * onto.k * q } else { 0.0 };
        let put = |p: (f64, f64)| {
            let [a, b, c, d] = onto.m;
            ((onto.at.0 + a * p.0 + c * p.1) * q, (onto.at.1 + b * p.0 + d * p.1) * q)
        };
        let b = qedit_core::bounds(
            &points
                .iter()
                .flat_map(|p| {
                    [
                        p.at,
                        (p.at.0 + p.before.0, p.at.1 + p.before.1),
                        (p.at.0 + p.after.0, p.at.1 + p.after.1),
                    ]
                    .map(put)
                })
                .collect::<Vec<_>>(),
        );
        let around = 3.0 * sigma * q + 2.0;
        let room = Area { l: 0.0, t: 0.0, r: to.w as f64 * q, b: to.h as f64 * q }.grow(around);
        let area = Area { l: b[0], t: b[1], r: b[2], b: b[3] }.grow(around + grow.max(0.0)).clip(room);
        if points.is_empty() || area.empty() {
            return None;
        }
        // on whole texels, and in steps, so that a mask that moves can use the same textures again
        let (x, y) = (area.l.floor(), area.t.floor());
        let step = |v: f64| (v.ceil().max(1.0) as u32).next_multiple_of(64).min(self.work.max());
        let (w, h) = (step(area.r - x), step(area.b - y));
        let place = |p: (f64, f64)| {
            let p = put(p);
            ((p.0 - x) as f32, (p.1 - y) as f32)
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (w, h, (grow as f32).to_bits()).hash(&mut hash);
        for p in &points {
            for v in
                [p.at, (p.at.0 + p.before.0, p.at.1 + p.before.1), (p.at.0 + p.after.0, p.at.1 + p.after.1)]
            {
                let v = place(v);
                (v.0.to_bits(), v.1.to_bits()).hash(&mut hash);
            }
        }
        let key = Key::Mask(hash.finish());
        if !self.uploads.contains_key(&key) {
            let d = draw(&bezier(&points, place)?, grow as f32, w, h)?;
            self.upload(key, Form::Cover, d.w, d.h, &d.data);
        }
        let u = self.uploads.get_mut(&key)?;
        u.used = self.work.tick;
        Some((u.views[0].clone(), (w, h), (-x, -y), q, sigma * q))
    }

    /// Cuts out what the masks of a layer show of its canvas. `k`: texels of the canvas per layer pixel.
    pub(super) fn cut(&mut self, c: Canvas, l: &Layer, spot: &Spot, size: (f64, f64), k: f64) -> Canvas {
        let at = Spot { x: -c.at.0, y: -c.at.1, w: spot.w, h: spot.h, m: [k, 0.0, 0.0, k], turned: false };
        let cover = self.cover(l, &at, size, &c);
        let mut out = self.work.canvas(c.w, c.h);
        // nothing is around it from now on
        (out.at, out.pic, out.unit, out.open) = (c.at, c.pic, c.unit, true);
        let mut n = Numbers::of(&out);
        n.p[0][0] = 1.0;
        self.work.pass(Pipe::Masked, &mut out, &[&c.view(), &c.view(), &cover.view()], &n);
        self.work.give(cover);
        self.work.give(c);
        out
    }

    /// A layer whose masks say where it works: colours and effects of a picture, an adjustment layer or a blur box.
    pub(super) fn limited(&mut self, l: &Layer, to: &mut Canvas, below: Option<&TextureView>, cx: &Cx) {
        let over = matches!(l.content, Content::Adjustment | Content::Hide { .. });
        if over && below.is_none() {
            self.work.ready(to);
        }
        let below = below.cloned().or(over.then(|| to.view()));
        let worked = Layer { masks: vec![], opacity: 1.0, ..l.clone() };
        let mut sides = [true, false].map(|full| {
            let mut c = self.work.canvas(to.w, to.h);
            if full {
                self.layer(&worked, &mut c, below.as_ref(), cx);
            } else if !over {
                let plain = Layer { effects: vec![], grade: Grade::default(), ..worked.clone() };
                self.layer(&plain, &mut c, below.as_ref(), cx);
            }
            c
        });
        sides.iter_mut().for_each(|c| self.work.ready(c));
        let size = natural_size(l, cx.frame);
        let spot = Spot::new(&l.motion.place(cx.frame, size), &cx.view);
        let cover = self.cover(l, &spot, size, to);
        let mut out = self.work.canvas(to.w, to.h);
        let n = Numbers::of(&out);
        let [a, b] = sides;
        self.work.pass(Pipe::Masked, &mut out, &[&a.view(), &b.view(), &cover.view()], &n);
        self.over(&out, l.opacity, to);
        [a, b, cover, out].into_iter().for_each(|c| self.work.give(c));
    }
}
