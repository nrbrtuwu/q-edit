//! Draws a [`Scene`].
mod mask;

use crate::edits;
use crate::effects::{Numbers, Shape, is_outer, reach};
use crate::flow::Flows;
use crate::geometry::{Motion, Place};
use crate::grade::{self, Grade};
use crate::lut::LutTexture;
use crate::passes::{Canvas, Pipe, Work, fill, texture_2d};
use crate::scene::{Content, GRAIN_FPS, Item, Layer, Mask, Need, Scene, TRAIL};
use crate::{Gpu, text_engine};
use qedit_core::{Backdrop, Blend, ClipId, Color, EffectKind, HideStyle, Prop, Time, TransitionKind};
use qedit_media::{Frame, Layout};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use wgpu::{TextureFormat, TextureUsages, TextureView};

/// Finds the frame for a need. None when it isn't there (yet): the renderer then shows the last one
/// it had of that clip.
pub type Frames<'a> = dyn Fn(&Need) -> Option<Arc<Frame>> + 'a;

/// Memory for frames on the graphics card before old ones are dropped.
const KEEP_BYTES: usize = 1 << 30;

/// Draws scenes, at any size. Everything it needs again (textures of frames, layers in work, looks)
/// is kept and reused.
pub struct Renderer {
    pub(crate) work: Work,
    /// Size of the sequence whose layers are being drawn, for effects that fill the frame.
    pub(crate) frame: (f64, f64),
    pub(crate) uploads: HashMap<Key, Upload>,
    pub(crate) flows: Flows,
    /// The frame last shown of a clip.
    last: HashMap<ClipId, Key>,
    pub(crate) luts: HashMap<PathBuf, (std::time::Instant, Option<LutTexture>)>,
    out: Option<(wgpu::Texture, TextureView)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Frame(u64),
    Text(u64),
    /// The shape of a mask, by what it is made of.
    Mask(u64),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Form {
    Yuv,
    /// Alpha still to be multiplied in.
    Straight,
    Premultiplied,
    /// One channel: how much of a pixel a shape covers.
    Cover,
}

/// A frame or text on the graphics card.
pub(crate) struct Upload {
    pub form: Form,
    pub w: u32,
    pub h: u32,
    textures: Vec<wgpu::Texture>,
    pub views: Vec<TextureView>,
    used: u64,
}

impl Upload {
    fn bytes(&self) -> usize {
        self.w as usize * self.h as usize * if self.form == Form::Yuv { 3 } else { 8 } / 2
    }
}

/// From pixels of the sequence to those of the output.
#[derive(Clone, Copy)]
struct View {
    at: (f64, f64),
    k: (f64, f64),
}

impl View {
    fn unit(&self) -> f64 {
        (self.k.0 * self.k.1).sqrt()
    }
}

/// What is the same for all layers of a scene.
struct Cx<'a> {
    frames: &'a Frames<'a>,
    /// Size of the sequence and of the output.
    frame: (f64, f64),
    size: (u32, u32),
    view: View,
}

/// A rectangle.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
}

impl Area {
    fn centred(w: f64, h: f64) -> Area {
        Area { l: -w / 2.0, t: -h / 2.0, r: w / 2.0, b: h / 2.0 }
    }
    /// The smallest one with both in it.
    fn around(self, o: Area) -> Area {
        Area { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) }
    }
    fn grow(self, by: f64) -> Area {
        Area { l: self.l - by, t: self.t - by, r: self.r + by, b: self.b + by }
    }
    fn clip(self, o: Area) -> Area {
        Area { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) }
    }
    fn empty(&self) -> bool {
        // also when something isn't a number
        !(self.r - self.l > 1e-3 && self.b - self.t > 1e-3)
    }
    fn f32(self) -> [f32; 4] {
        [self.l as f32, self.t as f32, self.r as f32, self.b as f32]
    }
}

/// A picture's place on a canvas. "Layer space" are pixels as large as those of the canvas, but
/// counted from the picture's centre and not turned.
#[derive(Clone, Copy)]
struct Spot {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// The layer's x axis and y axis on the canvas.
    m: [f64; 4],
    turned: bool,
}

impl Spot {
    fn new(p: &Place, v: &View) -> Spot {
        let (x, y) = ((p.x - v.at.0) * v.k.0, (p.y - v.at.1) * v.k.1);
        if p.turn % 360.0 == 0.0 {
            return Spot { x, y, w: p.w * v.k.0, h: p.h * v.k.1, m: [1.0, 0.0, 0.0, 1.0], turned: false };
        }
        let (s, c) = p.turn.to_radians().sin_cos();
        let u = v.unit();
        let (kx, ky) = (v.k.0 / u, v.k.1 / u);
        Spot { x, y, w: p.w * u, h: p.h * u, m: [c * kx, s * ky, -s * kx, c * ky], turned: true }
    }
    /// All of a canvas, `k` of its pixels per unit, with the layer's centre at (x, y).
    fn plain(x: f64, y: f64, k: f64) -> Spot {
        Spot { x, y, w: 0.0, h: 0.0, m: [k, 0.0, 0.0, k], turned: false }
    }
    /// The part of layer space that can be seen on a canvas of this size.
    fn visible(&self, to: &Canvas) -> Area {
        let [a, b, c, d] = self.m;
        let det = a * d - b * c;
        let mut v = Area { l: f64::MAX, t: f64::MAX, r: f64::MIN, b: f64::MIN };
        for (x, y) in [(0, 0), (to.w, 0), (0, to.h), (to.w, to.h)] {
            let (x, y) = (x as f64 - self.x, y as f64 - self.y);
            let (px, py) = ((d * x - c * y) / det, (a * y - b * x) / det);
            v = Area { l: v.l.min(px), t: v.t.min(py), r: v.r.max(px), b: v.b.max(py) };
        }
        v
    }
}

/// Where the pixels of a layer come from.
struct Src {
    /// See `kind` in draw.wgsl.
    kind: u32,
    views: Vec<TextureView>,
    /// Texels in use.
    tex: (f64, f64),
    /// Texel at the centre of the layer; texels per layer pixel.
    map: [f64; 4],
    /// Its extent in layer space.
    area: Area,
    /// There is nothing around it, so blur and glow may spread; else its edge goes on.
    open: bool,
    color: [f32; 4],
}

impl Src {
    fn picture(kind: u32, views: Vec<TextureView>, tex: (f64, f64), spot: &Spot, flip: (bool, bool)) -> Src {
        let way = |f: bool| if f { -1.0 } else { 1.0 };
        Src {
            kind,
            views,
            tex,
            map: [tex.0 / 2.0, tex.1 / 2.0, tex.0 / spot.w * way(flip.0), tex.1 / spot.h * way(flip.1)],
            area: Area::centred(spot.w, spot.h),
            open: false,
            color: [1.0; 4],
        }
    }
    fn colour(kind: u32, color: [f32; 4], spot: &Spot) -> Src {
        let area = Area::centred(spot.w, spot.h);
        Src { kind, views: vec![], tex: (1.0, 1.0), map: [0.5, 0.5, 0.0, 0.0], area, open: false, color }
    }
    /// A canvas with `k` texels per layer pixel.
    fn canvas(c: &Canvas, k: f64) -> Src {
        let (w, h) = (c.w as f64, c.h as f64);
        let area = Area { l: c.at.0 / k, t: c.at.1 / k, r: (c.at.0 + w) / k, b: (c.at.1 + h) / k };
        let map = [-c.at.0, -c.at.1, k, k];
        Src { kind: 1, views: vec![c.view()], tex: (w, h), map, area, open: true, color: [1.0; 4] }
    }
    fn refs(&self) -> Vec<&TextureView> {
        self.views.iter().collect()
    }
}

/// The visible part of a picture, in layer space.
#[derive(Clone, Copy)]
struct Edge {
    area: Area,
    soft: [f64; 4],
    round: f64,
    ellipse: bool,
}

impl Edge {
    fn hard(area: Area) -> Edge {
        Edge { area, soft: [0.0; 4], round: 0.0, ellipse: false }
    }
    fn new(m: &Mask, src: Area, spot: &Spot) -> Edge {
        let cut = [m.left, m.top, m.right, m.bottom];
        let cropped = cut.iter().any(|v| *v > 0.0);
        let whole = Area::centred(spot.w, spot.h);
        let area = if cropped {
            Area {
                l: whole.l + m.left * spot.w,
                t: whole.t + m.top * spot.h,
                r: whole.r - m.right * spot.w,
                b: whole.b - m.bottom * spot.h,
            }
        } else {
            src
        };
        let half = (area.r - area.l).min(area.b - area.t) / 2.0;
        let soft = cut.map(|v| if !cropped || v > 0.0 { m.soft * half } else { 0.0 });
        Edge { area, soft, round: m.round * half, ellipse: false }
    }
}

/// The numbers of draw.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Draw {
    m: [f32; 4],
    at: [f32; 2],
    canvas: [f32; 2],
    rect: [f32; 4],
    src: [f32; 4],
    tex: [f32; 2],
    kind: u32,
    flags: u32,
    edge: [f32; 4],
    soft: [f32; 4],
    color: [f32; 4],
    round: f32,
    opacity: f32,
    unit: f32,
    seed: f32,
    gain: [f32; 4],
    lift: [f32; 4],
    gamma: [f32; 4],
    tone: [f32; 4],
    ends: [f32; 4],
    chroma: [f32; 4],
    middle: [f32; 4],
}

const EXACT: u32 = 1;
const VIGNETTE: u32 = 16;
const GRAIN: u32 = 32;
const EDGE: u32 = 64;
const ELLIPSE: u32 = 128;
const ROUGH: u32 = 256;

impl Draw {
    fn new(to: &Canvas, spot: &Spot, rect: Area, unit: f64) -> Draw {
        let mut d = <Draw as bytemuck::Zeroable>::zeroed();
        d.m = spot.m.map(|v| v as f32);
        d.at = [spot.x as f32, spot.y as f32];
        d.canvas = [to.w as f32, to.h as f32];
        d.rect = rect.f32();
        d.color = [1.0; 4];
        d.opacity = 1.0;
        d.unit = unit as f32;
        d
    }
    /// Every pixel of a canvas from the same one, or `off` further, of another picture.
    fn copy(to: &Canvas, tex: (u32, u32), off: (f64, f64), unit: f64) -> Draw {
        let all = Area { l: 0.0, t: 0.0, r: to.w as f64, b: to.h as f64 };
        let mut d = Draw::new(to, &Spot::plain(0.0, 0.0, 1.0), all, unit);
        d.lying(tex, off);
        d
    }
    fn lying(&mut self, tex: (u32, u32), off: (f64, f64)) {
        self.kind = 3;
        self.tex = [tex.0 as f32, tex.1 as f32];
        self.src = [-off.0 as f32, -off.1 as f32, 1.0, 1.0];
    }
    fn source(&mut self, s: &Src, spot: &Spot) {
        self.kind = s.kind;
        self.src = s.map.map(|v| v as f32);
        self.tex = [s.tex.0 as f32, s.tex.1 as f32];
        self.color = s.color;
        // when every pixel lies on exactly one texel, that one is taken as it is
        let k = spot.m[0].hypot(spot.m[1]);
        let one = |step: f64, texels: f64| (step.abs() / k - 1.0).abs() * texels < 0.02;
        let middle = |centre: f64, at: f64, step: f64| {
            let x = at + (0.5 - centre) / k * step;
            (x - x.floor() - 0.5).abs() < 0.02
        };
        let [ax, ay, sx, sy] = s.map;
        if !spot.turned
            && one(sx, s.tex.0)
            && one(sy, s.tex.1)
            && middle(spot.x, ax, sx)
            && middle(spot.y, ay, sy)
        {
            self.flags |= EXACT;
        }
    }
    fn grade(&mut self, g: &Grade) {
        let n = g.numbers();
        self.flags |= n.flags;
        self.gain[..3].copy_from_slice(&n.gain);
        self.lift[..3].copy_from_slice(&n.lift);
        self.gamma[..3].copy_from_slice(&n.gamma);
        (self.tone, self.ends, self.chroma) = (n.tone, n.ends, n.chroma);
        // the curve needs its roll-off even when only channels were changed
        debug_assert!(n.flags & !(grade::GAINS | grade::CURVE | grade::CHROMA) == 0);
    }
    fn edge(&mut self, e: &Edge) {
        self.flags |= EDGE | if e.ellipse { ELLIPSE } else { 0 };
        self.edge = e.area.f32();
        self.soft = e.soft.map(|v| v as f32);
        self.round = e.round as f32;
    }
    /// What comes last on a picture: vignette and film grain.
    fn finish(&mut self, l: &Layer, shown: Area) {
        let (vignette, grain) = (l.grade.get(Prop::Vignette), l.grade.get(Prop::Grain));
        if vignette != 0.0 {
            self.flags |= VIGNETTE;
            self.gain[3] = vignette / 100.0;
            let (w, h) = (shown.r - shown.l, shown.b - shown.t);
            self.middle =
                [(shown.l + w / 2.0) as f32, (shown.t + h / 2.0) as f32, (w / 2.0) as f32, (h / 2.0) as f32];
        }
        if grain > 0.0 {
            self.flags |= GRAIN;
            // grains smaller than a pixel would even out
            self.lift[3] = grain / 100.0 * 0.1 * (self.unit * 1.5).clamp(0.4, 1.0);
            self.seed = (GRAIN_FPS.frame(Time::from_secs(l.time)) % 65536) as f32;
        }
    }
}

pub(crate) fn rgba(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, c.a].map(|v| v as f32 / 255.0)
}

impl Renderer {
    /// Shaders are compiled in the background from now on; until one is ready, what needs it waits.
    pub fn new(gpu: &Gpu) -> Renderer {
        Renderer {
            frame: (1.0, 1.0),
            work: Work::new(gpu),
            uploads: HashMap::new(),
            flows: Flows::default(),
            last: HashMap::new(),
            luts: HashMap::new(),
            out: None,
        }
    }

    /// To be called when another project is opened: its clips may have the same numbers, and the last
    /// frames of the old ones must not be shown for them.
    pub fn forget(&mut self) {
        self.last.clear();
    }

    pub fn gpu(&self) -> &Gpu {
        &self.work.gpu
    }

    /// Draws a scene at width x height into a texture of the renderer's own (Rgba8Unorm, as
    /// egui-wgpu wants it). It stays the same one, with new content, as long as the size does.
    pub fn render(&mut self, scene: &Scene, frames: &Frames<'_>, width: u32, height: u32) -> &wgpu::Texture {
        let (w, h) = (width.clamp(1, self.work.max()), height.clamp(1, self.work.max()));
        if self.out.as_ref().is_none_or(|(t, _)| (t.width(), t.height()) != (w, h)) {
            let t = output(&self.work.gpu, w, h);
            let view = t.create_view(&Default::default());
            self.out = Some((t, view));
        }
        let view = self.out.as_ref().unwrap().1.clone();
        self.render_into(scene, frames, w, h, &view);
        &self.out.as_ref().unwrap().0
    }

    /// The same into a texture of the caller, see [`output`].
    pub fn render_into(
        &mut self,
        scene: &Scene,
        frames: &Frames<'_>,
        width: u32,
        height: u32,
        out: &TextureView,
    ) {
        let c = self.scene(scene, frames, width, height);
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        self.work.pass_to(Pipe::Finish, out, (c.w, c.h), clear, &[&c.view()], &Numbers::of(&c));
        self.work.give(c);
        self.work.end();
        self.tidy();
    }

    fn scene(&mut self, s: &Scene, frames: &Frames<'_>, w: u32, h: u32) -> Canvas {
        let k = (w as f64 / s.view.w.max(1.0), h as f64 / s.view.h.max(1.0));
        let view = View { at: (s.view.x, s.view.y), k };
        let cx = Cx { frames, frame: (s.width as f64, s.height as f64), size: (w, h), view };
        let mut acc = self.work.canvas(w, h);
        if let Some(c) = s.background {
            let [r, g, b, _] = rgba(c).map(f64::from);
            acc.fill(wgpu::Color { r, g, b, a: 1.0 });
        }
        for i in &s.items {
            acc = self.item(i, acc, &cx);
        }
        self.work.ready(&mut acc);
        acc
    }

    /// Brings an item onto what is there, in its blend mode.
    fn item(&mut self, item: &Item, mut acc: Canvas, cx: &Cx) -> Canvas {
        fn mode(i: &Item) -> Blend {
            match i {
                Item::Layer(l) => l.blend,
                Item::Transition { from, to, .. } => {
                    to.as_ref().or(from.as_ref()).map_or(Blend::Normal, |i| mode(i))
                }
            }
        }
        let mode = mode(item);
        if mode == Blend::Normal {
            self.draw(item, &mut acc, None, cx);
            return acc;
        }
        self.work.ready(&mut acc);
        let below = acc.view();
        let mut top = self.work.canvas(acc.w, acc.h);
        self.draw(item, &mut top, Some(&below), cx);
        self.work.ready(&mut top);
        let mut mixed = self.work.canvas(acc.w, acc.h);
        let mut n = Numbers::of(&acc);
        n.p[0][0] = mode as u32 as f32;
        self.work.pass(Pipe::Blend, &mut mixed, &[&below, &top.view()], &n);
        self.work.give(acc);
        self.work.give(top);
        mixed
    }

    /// Draws an item over `to`. `below`: the picture under it when that isn't `to` itself, for
    /// adjustment layers and blur boxes.
    fn draw(&mut self, item: &Item, to: &mut Canvas, below: Option<&TextureView>, cx: &Cx) {
        match item {
            Item::Layer(l) => self.layer(l, to, below, cx),
            Item::Transition { from, to: next, kind, at, sweep } => {
                if below.is_none() {
                    self.work.ready(to);
                }
                let below = below.cloned().unwrap_or(to.view());
                let sides = [from, next].map(|i| {
                    let mut c = self.work.canvas(to.w, to.h);
                    if let Some(i) = i {
                        self.draw(i, &mut c, Some(&below), cx);
                    }
                    self.work.ready(&mut c);
                    c
                });
                let full = |i: &Option<Box<Item>>| f32::from(i.as_ref().is_some_and(|i| i.covers(cx.frame)));
                let full = [full(from), full(next)];
                // motion blur; colours that change don't move
                let moves = !matches!(
                    kind,
                    TransitionKind::Dissolve | TransitionKind::DipBlack | TransitionKind::DipWhite
                );
                let way = if moves { (sweep.1 - sweep.0).abs() * to.w.max(to.h) as f64 } else { 0.0 };
                if way < 1.0 {
                    self.transition(&sides, full, *kind, *at, to);
                } else {
                    let one = |r: &mut Renderer, x: f64, c: &mut Canvas| {
                        r.transition(&sides, full, *kind, sweep.0 + (sweep.1 - sweep.0) * x, c);
                    };
                    let c = self.average((way / 4.0).clamp(4.0, 32.0) as usize, (to.w, to.h), one);
                    self.over(&c, 1.0, to);
                    self.work.give(c);
                }
                for c in sides {
                    self.work.give(c);
                }
            }
        }
    }

    /// The mean of what `one` draws `n` times, each time told how far it is (0..1).
    fn average(
        &mut self,
        n: usize,
        (w, h): (u32, u32),
        mut one: impl FnMut(&mut Renderer, f64, &mut Canvas),
    ) -> Canvas {
        let mut sum = self.work.canvas(w, h);
        self.work.ready(&mut sum);
        for i in 0..n {
            let mut c = self.work.canvas(w, h);
            one(self, (i as f64 + 0.5) / n as f64, &mut c);
            self.work.ready(&mut c);
            self.add(&c, 1.0 / n as f64, &sum);
            self.work.give(c);
        }
        sum
    }

    fn transition(
        &mut self,
        sides: &[Canvas; 2],
        full: [f32; 2],
        kind: TransitionKind,
        at: f64,
        to: &mut Canvas,
    ) {
        use TransitionKind as K;
        let (left, right, up, down) = ((-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0));
        let (mode, way) = match kind {
            K::Dissolve | K::BlurOver => (0.0, left),
            K::DipBlack | K::DipWhite => (1.0, left),
            K::SlideLeft => (2.0, left),
            K::SlideRight => (2.0, right),
            K::SlideUp => (2.0, up),
            K::SlideDown => (2.0, down),
            K::PushLeft => (3.0, left),
            K::PushRight => (3.0, right),
            K::PushUp => (3.0, up),
            K::PushDown => (3.0, down),
            K::WipeLeft => (4.0, left),
            K::WipeRight => (4.0, right),
            K::WipeUp => (4.0, up),
            K::WipeDown => (4.0, down),
            K::Iris => (5.0, left),
            K::Clock => (6.0, left),
            K::ZoomIn => (7.0, right),
            K::ZoomOut => (7.0, left),
            K::Spin => (8.0, left),
            K::Glitch => (9.0, left),
            _ => return self.moved(sides, full, kind, at.clamp(0.0, 1.0), to),
        };
        let at = at.clamp(0.0, 1.0);
        let mut n = Numbers::of(&sides[0]);
        n.p[0] = [at as f32, mode, way.0, way.1];
        n.p[1] = [full[0], full[1], f32::from(kind == K::DipWhite), 0.0];
        let (a, b) = (sides[0].view(), sides[1].view());
        if kind != K::BlurOver {
            return self.work.pass(Pipe::Transition, to, &[&a, &b], &n);
        }
        let mut c = self.work.canvas(to.w, to.h);
        self.work.pass(Pipe::Transition, &mut c, &[&a, &b], &n);
        let soft = (at * std::f64::consts::PI).sin() * 0.02 * to.w.max(to.h) as f64;
        let c = self.blur(c, soft);
        self.over(&c, 1.0, to);
        self.work.give(c);
    }

    /// Draws a canvas over another one of the same size.
    pub(crate) fn over(&mut self, c: &Canvas, opacity: f64, to: &mut Canvas) {
        let mut d = Draw::copy(to, (c.w, c.h), (0.0, 0.0), 1.0);
        d.opacity = opacity as f32;
        self.work.pass(Pipe::Draw, to, &[&c.view()], &d);
    }

    fn layer(&mut self, l: &Layer, to: &mut Canvas, below: Option<&TextureView>, cx: &Cx) {
        if l.opacity < 1.0 && l.backdrop != Backdrop::None {
            // both together get transparent, not one behind the other
            let mut c = self.work.canvas(to.w, to.h);
            self.layer(&Layer { opacity: 1.0, ..l.clone() }, &mut c, below, cx);
            self.work.ready(&mut c);
            self.over(&c, l.opacity, to);
            return self.work.give(c);
        }
        if !l.masks.is_empty()
            && (l.mask_effects || matches!(l.content, Content::Adjustment | Content::Hide { .. }))
        {
            return self.limited(l, to, below, cx);
        }
        match l.content {
            Content::Adjustment => return self.adjustment(l, to, below, cx),
            Content::Hide { style, ellipse, color, strength } => {
                return self.hide(l, (style, ellipse, color, strength), to, below, cx);
            }
            _ => {}
        }
        let mut nested = None;
        let Some((src, spot)) = self.source(l, cx, &mut nested) else { return };
        self.backdrop(l, &src, to, cx);
        // a sequence inside of this one has set its own
        self.frame = cx.frame;
        if l.trail.is_empty() {
            self.paint(l, &src, &spot, to, cx.view.unit());
        } else {
            self.trailed(l, &src, &spot, to, cx);
        }
        if let Some(c) = nested {
            self.work.give(c);
        }
    }

    /// Brings a layer's picture to its place, with its colours and effects.
    fn paint(&mut self, l: &Layer, src: &Src, spot: &Spot, to: &mut Canvas, unit: f64) {
        let shown = Edge::new(&l.mask, src.area, spot);
        let seen = spot.visible(to);
        if l.effects.is_empty() && l.grade.get(Prop::Sharpen) == 0.0 && l.masks.is_empty() {
            let rect = shown.area.grow(1.0).clip(seen.grow(1.0));
            if !rect.empty() {
                let mut d = Draw::new(to, spot, rect, unit);
                d.source(src, spot);
                d.grade(&l.grade);
                d.edge(&shown);
                d.finish(l, shown.area);
                d.opacity = l.opacity as f32;
                self.work.pass(Pipe::Draw, to, &src.refs(), &d);
            }
        } else {
            self.worked(l, src, spot, shown, seen, to, unit);
        }
    }

    /// A layer that moves while the shutter is open: painted once, not turned, and then drawn in all its places.
    fn trailed(&mut self, l: &Layer, src: &Src, spot: &Spot, to: &mut Canvas, cx: &Cx) {
        let unit = cx.view.unit();
        let one = if spot.turned { (unit, unit) } else { cx.view.k };
        let part = |v: f64, by: f64| if by.abs() > 1e-9 { v / by } else { 0.0 };
        let size = (part(spot.w, one.0 * l.motion.scale.0), part(spot.h, one.1 * l.motion.scale.1));
        let place = |m: &Motion| Spot::new(&m.place(cx.frame, size), &cx.view);
        let mut spots = [*spot; TRAIL];
        spots.iter_mut().zip(&l.trail).for_each(|(s, m)| *s = place(m));
        // the part of the picture that is seen from any of them
        let around: f64 = 2.0 + l.effects.iter().map(|f| reach(f, unit, (spot.w, spot.h)).0).sum::<f64>();
        let mut seen = Area { l: f64::MAX, t: f64::MAX, r: f64::MIN, b: f64::MIN };
        for s in &spots {
            let v = s.visible(to);
            let (x, y) = (part(spot.w, s.w), part(spot.h, s.h));
            seen = Area {
                l: seen.l.min(v.l * x),
                t: seen.t.min(v.t * y),
                r: seen.r.max(v.r * x),
                b: seen.b.max(v.b * y),
            };
        }
        // a tiled picture has no end
        let tiled = l.effects.iter().any(|f| f.kind == EffectKind::MotionTile);
        let area = seen.grow(1.0);
        let area = if tiled { area } else { area.clip(src.area.grow(around)) };
        if area.empty() {
            return;
        }
        let mut c = self.work.canvas((area.r - area.l).ceil() as u32, (area.b - area.t).ceil() as u32);
        let flat = Spot { x: -area.l, y: -area.t, m: [1.0, 0.0, 0.0, 1.0], turned: false, ..*spot };
        self.paint(&Layer { opacity: 1.0, ..l.clone() }, src, &flat, &mut c, unit);
        self.work.ready(&mut c);
        let maps = spots.map(|s| {
            let [a, b, c, d] = s.m;
            let det = a * d - b * c;
            let (kx, ky) = (part(spot.w, s.w) / det, part(spot.h, s.h) / det);
            let m = [d * kx, -c * kx, -b * ky, a * ky];
            [m[0], m[1], flat.x - m[0] * s.x - m[1] * s.y, m[2], m[3], flat.y - m[2] * s.x - m[3] * s.y]
        });
        // as many places as the longest way has pixels
        let (w, h) = (to.w as f64, to.h as f64);
        let way = |(x, y): (f64, f64)| -> f64 {
            let at = |m: &[f64; 6]| (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]);
            maps.windows(2).map(|m| (at(&m[0]), at(&m[1]))).map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1)).sum()
        };
        let long = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h), (w / 2.0, h / 2.0)].map(way);
        let n = long.into_iter().fold(0.0, f64::max) / 1.2 + 2.0;
        self.trail(&c, &maps, n, l.opacity, to);
        self.work.give(c);
    }

    /// A layer with effects: they are done on the picture as large as it is shown, but not turned
    /// yet, and only on the part that is seen.
    #[allow(clippy::too_many_arguments)]
    fn worked(
        &mut self,
        l: &Layer,
        src: &Src,
        spot: &Spot,
        shown: Edge,
        seen: Area,
        to: &mut Canvas,
        unit: f64,
    ) {
        let size = (spot.w, spot.h);
        // how far effects look around, those on the picture and those around it
        let (mut near, mut far, mut whole) = (2.0, 2.0, false);
        for f in &l.effects {
            let (px, all) = reach(f, unit, size);
            if is_outer(f.kind) {
                far += px;
            } else {
                near += px;
                whole |= all;
            }
        }
        let extent = if src.open { src.area.grow(near) } else { src.area };
        let tile = edits::tile(&l.effects, shown.area, seen);
        let region = if whole || tile.is_some() { extent } else { extent.clip(seen.grow(near + far)) };
        let Some((mut c, k)) = self.region(region, spot, to, unit, src.open) else { return };
        let at = Spot::plain(-c.at.0, -c.at.1, k);
        let mut d = Draw::new(&c, &at, region.grow(2.0), unit);
        d.source(src, &at);
        d.grade(&l.grade);
        if src.open {
            d.edge(&Edge::hard(src.area));
        }
        self.work.pass(Pipe::Draw, &mut c, &src.refs(), &d);
        if !l.masks.is_empty() {
            let one = |spot: f64, scale: f64| spot / (unit * scale).max(1e-9);
            let size = if src.open {
                (one(spot.w, l.motion.scale.0), one(spot.h, l.motion.scale.1))
            } else {
                l.size
            };
            c = self.cut(c, l, spot, size, k);
        }

        let keyed = |f: &crate::Fx| matches!(f.kind, EffectKind::ChromaKey | EffectKind::LumaKey);
        let mut shape = Shape { edge: shown.area, round: shown.round, alpha: false, turn: l.motion.turn };
        c = self.sharpen(c, l.grade.get(Prop::Sharpen) as f64 / 100.0);
        for (i, f) in l.effects.iter().enumerate().filter(|(_, f)| !is_outer(f.kind)) {
            if tile == Some(i) {
                let want = seen.grow(near + far);
                c = self.tiled(c, f, &shape, if whole { want.around(shown.area) } else { want }, k);
                continue;
            }
            if f.kind == EffectKind::Shake && l.shutter > 0.0 {
                let mut all = self.average(8, (c.w, c.h), |r, x, to| {
                    let mut copy = r.work.canvas(c.w, c.h);
                    (copy.at, copy.pic, copy.unit, copy.open) = (c.at, c.pic, c.unit, c.open);
                    let whole = Draw::copy(&copy, (c.w, c.h), (0.0, 0.0), 1.0);
                    r.work.pass(Pipe::Draw, &mut copy, &[&c.view()], &whole);
                    let done = r.effect(copy, f, &shape, l.time + (x - 0.5) * l.shutter, k);
                    r.work.give(std::mem::replace(to, done));
                });
                (all.at, all.pic, all.unit, all.open) = (c.at, c.pic, c.unit, c.open);
                self.work.give(std::mem::replace(&mut c, all));
                continue;
            }
            c = self.effect(c, f, &shape, l.time, k);
        }
        let framed = if tile.is_some() { seen } else { shown.area };
        let mut edge = (tile.is_none() && (!src.open || l.mask != Mask::default())).then_some(shown);
        if l.effects.iter().any(|f| is_outer(f.kind)) {
            // these go around what is left after cropping
            shape.alpha = src.open || !l.masks.is_empty() || l.effects.iter().any(keyed);
            let inner = Src::canvas(&c, k);
            let region = edge.map_or(inner.area, |e| e.area).grow(far).clip(seen.grow(far));
            let Some((mut cut, k)) = self.region(region, spot, to, unit, true) else {
                return self.work.give(c);
            };
            let at = Spot::plain(-cut.at.0, -cut.at.1, k);
            let mut d = Draw::new(&cut, &at, inner.area, unit);
            d.source(&inner, &at);
            if let Some(e) = edge.take() {
                d.edge(&e);
            }
            self.work.pass(Pipe::Draw, &mut cut, &inner.refs(), &d);
            self.work.give(std::mem::replace(&mut c, cut));
            for f in l.effects.iter().filter(|f| is_outer(f.kind)) {
                c = self.effect(c, f, &shape, l.time, k);
            }
        }
        let done = Src::canvas(&c, c.unit / unit);
        let rect = edge.map_or(done.area, |e| e.area.grow(1.0)).clip(seen.grow(1.0));
        if !rect.empty() {
            let mut d = Draw::new(to, spot, rect, unit);
            d.source(&done, spot);
            if let Some(e) = edge {
                d.edge(&e);
            }
            d.finish(l, framed);
            d.opacity = l.opacity as f32;
            self.work.pass(Pipe::Draw, to, &done.refs(), &d);
        }
        self.work.give(c);
    }

    /// A canvas for a part of a layer, and its texels per layer pixel: 1, or less when the part is
    /// much larger than the output and than 4K. Its texels lie on pixels of `to` when the layer isn't turned.
    fn region(&mut self, a: Area, spot: &Spot, to: &Canvas, unit: f64, open: bool) -> Option<(Canvas, f64)> {
        if a.empty() {
            return None;
        }
        let a = if spot.turned {
            a
        } else {
            Area {
                l: (a.l + spot.x + 1e-6).floor() - spot.x,
                t: (a.t + spot.y + 1e-6).floor() - spot.y,
                r: (a.r + spot.x - 1e-6).ceil() - spot.x,
                b: (a.b + spot.y - 1e-6).ceil() - spot.y,
            }
        };
        let (w, h) = (a.r - a.l, a.b - a.t);
        let most = (1.7 * to.w as f64 * to.h as f64).max(3840.0 * 2160.0);
        let k = (most / (w * h)).sqrt().min(self.work.max() as f64 / w.max(h)).min(1.0);
        let mut c = self.work.canvas((w * k).ceil() as u32, (h * k).ceil() as u32);
        c.at = (a.l * k, a.t * k);
        c.pic = (spot.w * k, spot.h * k);
        c.unit = unit * k;
        c.open = open;
        Some((c, k))
    }

    /// Where a layer's pixels come from and where they go. None when there is nothing to see.
    fn source(&mut self, l: &Layer, cx: &Cx, nested: &mut Option<Canvas>) -> Option<(Src, Spot)> {
        let place = |size| Spot::new(&l.motion.place(cx.frame, size), &cx.view);
        match &l.content {
            Content::Media { need, alpha, mid } => {
                let there = (cx.frames)(need);
                let key = match &there {
                    Some(f) => self.frame(f),
                    None => *self.last.get(&need.clip)?,
                };
                if let Some(m) = mid.as_ref().filter(|_| there.is_some())
                    && let Some(next) = (cx.frames)(&m.next)
                {
                    let next = self.frame(&next);
                    *nested = self.between(key, next, m);
                }
                self.last.insert(need.clip, key);
                let u = self.uploads.get_mut(&key)?;
                u.used = self.work.tick;
                let spot = place(l.size);
                let kind = if u.form == Form::Yuv { 2 } else { 1 };
                let tex = (u.w as f64, u.h as f64);
                let (kind, views) = match &*nested {
                    Some(c) => (1, vec![c.view()]),
                    None => (kind, u.views.clone()),
                };
                let src = Src::picture(kind, views, tex, &spot, l.flip);
                Some((Src { open: *alpha, ..src }, spot))
            }
            Content::Offline => {
                let spot = place(l.size);
                Some((Src::colour(4, [0.2, 0.085, 0.09, 1.0], &spot), spot))
            }
            Content::Solid(c) => {
                let spot = place(l.size);
                Some((Src::colour(0, rgba(*c), &spot), spot))
            }
            Content::Text { text, source, clip } => {
                let want = cx.view.unit() * l.motion.scale.0.abs().max(l.motion.scale.1.abs());
                // The text engine works in steps of 2 %. When none fits, one twice as large, made smaller
                // here, is as sharp as text of the right size.
                let step = |k: f64| 1.02f64.powi((k.clamp(0.01, 40.0).ln() / 1.02f64.ln()).round() as i32);
                let mut k = step(want);
                let fits = (k / want - 1.0).abs() < 2e-4;
                if !fits {
                    k = step(want * 2.0);
                }
                let frame = (cx.frame.0 as u32, cx.frame.1 as u32);
                let p = loop {
                    let p = text_engine().picture(text, *source, *clip, frame, k);
                    let long = p.width.max(p.height);
                    if long <= self.work.max() {
                        break p;
                    }
                    k = step(k * 0.95 * self.work.max() as f64 / long as f64);
                };
                if p.width == 0 || p.height == 0 || p.size.0 <= 0.0 || p.size.1 <= 0.0 {
                    return None;
                }
                let mut spot = place((p.size.0 / k, p.size.1 / k));
                let one = (spot.w / p.size.0, spot.h / p.size.1);
                let side = |at: f64, long: u32, one: f64, flip: bool| {
                    let (a, b) = (at * one, (at + long as f64) * one);
                    if flip { (-b, -a) } else { (a, b) }
                };
                let (x0, x1) = side(p.x, p.width, one.0, l.flip.0);
                let (y0, y1) = side(p.y, p.height, one.1, l.flip.1);
                if l.still && fits && !spot.turned {
                    spot.x += (spot.x + x0).round() - (spot.x + x0);
                    spot.y += (spot.y + y0).round() - (spot.y + y0);
                }
                let key = Key::Text(p.id);
                self.upload(key, Form::Premultiplied, p.width, p.height, &p.rgba);
                let way = |f: bool| if f { -1.0 } else { 1.0 };
                let src = Src {
                    kind: 1,
                    views: self.uploads[&key].views.clone(),
                    tex: (p.width as f64, p.height as f64),
                    map: [-p.x, -p.y, way(l.flip.0) / one.0, way(l.flip.1) / one.1],
                    area: Area { l: x0, t: y0, r: x1, b: y1 },
                    open: true,
                    color: [1.0; 4],
                };
                Some((src, spot))
            }
            Content::Nested(s) => {
                let spot = place(l.size);
                let (w, h) = (s.width.max(1) as f64, s.height.max(1) as f64);
                let most = (2 * cx.size.0.max(cx.size.1)).min(self.work.max()) as f64;
                let k = (spot.w / w).max(spot.h / h).min(most / w.max(h));
                let size = |v: f64| (v * k).round().max(1.0) as u32;
                let c = self.scene(s, cx.frames, size(w), size(h));
                let tex = (c.w as f64, c.h as f64);
                let src = Src::picture(1, vec![c.view()], tex, &spot, l.flip);
                *nested = Some(c);
                Some((src, spot))
            }
            Content::Hide { .. } | Content::Adjustment => None,
        }
    }

    /// What fills the frame behind a picture of another shape.
    fn backdrop(&mut self, l: &Layer, src: &Src, to: &mut Canvas, cx: &Cx) {
        let (fw, fh) = cx.frame;
        let all = Spot::new(&Place { x: fw / 2.0, y: fh / 2.0, w: fw, h: fh, turn: 0.0 }, &cx.view);
        let area = Area::centred(all.w, all.h);
        match l.backdrop {
            Backdrop::None => {}
            Backdrop::Color(c) => {
                let mut d = Draw::new(to, &all, area, 1.0);
                d.source(&Src::colour(0, rgba(c), &all), &all);
                self.work.pass(Pipe::Draw, to, &[], &d);
            }
            Backdrop::Blur => {
                if !matches!(l.content, Content::Media { .. } | Content::Nested(_)) {
                    return;
                }
                // made small and blown up: quick, and as blurred at any size
                let small = 160.0 / fw.max(fh);
                let (w, h) = ((fw * small).ceil(), (fh * small).ceil());
                let mut c = self.work.canvas(w as u32, h as u32);
                let k = (w / l.size.0).max(h / l.size.1);
                let mut at = Spot::plain(w / 2.0, h / 2.0, 1.0);
                (at.w, at.h) = (l.size.0 * k, l.size.1 * k);
                let cover = Src::picture(src.kind, src.views.clone(), src.tex, &at, l.flip);
                let mut d = Draw::new(&c, &at, cover.area, small);
                d.source(&cover, &at);
                d.grade(&l.grade);
                d.flags |= ROUGH;
                self.work.pass(Pipe::Draw, &mut c, &cover.refs(), &d);
                let shape = Shape { edge: cover.area, round: 0.0, alpha: false, turn: 0.0 };
                for f in l.effects.iter().filter(|f| f.kind.meta().group == "Colour") {
                    c = self.effect(c, f, &shape, l.time, 1.0);
                }
                let c = self.blur(c, 5.2);
                let mut d = Draw::new(to, &all, area, 1.0);
                let mut src = Src::picture(1, vec![c.view()], (w, h), &all, (false, false));
                src.color = [0.65, 0.65, 0.65, 1.0];
                d.source(&src, &all);
                self.work.pass(Pipe::Draw, to, &src.refs(), &d);
                self.work.give(c);
            }
        }
    }

    /// Colours and effects on everything below, inside the layer's own shape.
    fn adjustment(&mut self, l: &Layer, to: &mut Canvas, below: Option<&TextureView>, cx: &Cx) {
        if below.is_none() {
            self.work.ready(to);
        }
        let below = below.cloned().unwrap_or(to.view());
        let unit = cx.view.unit();
        let spot = Spot::new(&l.motion.place(cx.frame, l.size), &cx.view);
        let shown = Edge::new(&l.mask, Area::centred(spot.w, spot.h), &spot);
        let rect = shown.area.grow(1.0).clip(spot.visible(to).grow(1.0));
        if rect.empty() {
            return;
        }
        let mut c = self.work.canvas(to.w, to.h);
        c.unit = unit;
        let mut d = Draw::copy(&c, (to.w, to.h), (0.0, 0.0), unit);
        d.grade(&l.grade);
        self.work.pass(Pipe::Draw, &mut c, &[&below], &d);
        let edge = Area::centred(c.pic.0, c.pic.1);
        let shape = Shape { edge, round: 0.0, alpha: false, turn: 0.0 };
        c = self.sharpen(c, l.grade.get(Prop::Sharpen) as f64 / 100.0);
        for f in l.effects.iter().filter(|f| f.kind != EffectKind::DropShadow) {
            c = self.effect(c, f, &shape, l.time, 1.0);
        }
        let mut d = Draw::new(to, &spot, rect, unit);
        d.lying((c.w, c.h), (0.0, 0.0));
        d.edge(&shown);
        d.finish(l, shown.area);
        d.opacity = l.opacity as f32;
        self.work.pass(Pipe::Draw, to, &[&c.view()], &d);
        self.work.give(c);
    }

    /// A box that blurs or covers what is under it, as strong as in the versions before.
    fn hide(
        &mut self,
        l: &Layer,
        (style, ellipse, color, strength): (HideStyle, bool, Color, f64),
        to: &mut Canvas,
        below: Option<&TextureView>,
        cx: &Cx,
    ) {
        if below.is_none() {
            self.work.ready(to);
        }
        let below = below.cloned().unwrap_or(to.view());
        let unit = cx.view.unit();
        let spot = Spot::new(&l.motion.place(cx.frame, l.size), &cx.view);
        let shown = Edge { ellipse, ..Edge::new(&l.mask, Area::centred(spot.w, spot.h), &spot) };
        let rect = shown.area.grow(1.0).clip(spot.visible(to).grow(1.0));
        if rect.empty() {
            return;
        }
        let mut d = Draw::new(to, &spot, rect, unit);
        d.edge(&shown);
        d.opacity = l.opacity as f32;
        if style == HideStyle::Solid {
            d.color = rgba(color);
            return self.work.pass(Pipe::Draw, to, &[], &d);
        }
        let size = (0.1 + 0.9 * strength) * cx.frame.0.min(cx.frame.1) * unit;
        let (size, around) =
            if style == HideStyle::Blur { (size * 0.041, size * 0.13) } else { (size * 0.09, size * 0.18) };
        // the part of the picture under the box and a bit around it
        let (w, h) = (to.w as f64, to.h as f64);
        let mut part = Area { l: f64::MAX, t: f64::MAX, r: f64::MIN, b: f64::MIN };
        for (x, y) in [(rect.l, rect.t), (rect.r, rect.t), (rect.l, rect.b), (rect.r, rect.b)] {
            let [a, b, c, d] = spot.m;
            let (x, y) = (spot.x + a * x + c * y, spot.y + b * x + d * y);
            part = Area { l: part.l.min(x), t: part.t.min(y), r: part.r.max(x), b: part.b.max(y) };
        }
        let part = part.grow(around).clip(Area { l: 0.0, t: 0.0, r: w, b: h });
        let (x, y) = (part.l.floor(), part.t.floor());
        let mut c = self.work.canvas((part.r.ceil() - x) as u32, (part.b.ceil() - y) as u32);
        c.at = (x - spot.x, y - spot.y);
        c.pic = (spot.w, spot.h);
        c.unit = unit;
        let copy = Draw::copy(&c, (to.w, to.h), (x, y), unit);
        self.work.pass(Pipe::Draw, &mut c, &[&below], &copy);
        c = if style == HideStyle::Blur { self.blur(c, size) } else { self.squares(c, size) };
        d.lying((c.w, c.h), (-x, -y));
        self.work.pass(Pipe::Draw, to, &[&c.view()], &d);
        self.work.give(c);
    }

    fn frame(&mut self, f: &Frame) -> Key {
        let key = Key::Frame(f.id);
        let form = if f.layout == Layout::Yuv420 { Form::Yuv } else { Form::Straight };
        let most = self.work.max();
        if f.width.max(f.height) <= most {
            self.upload(key, form, f.width, f.height, &f.data);
        } else if !self.uploads.contains_key(&key) {
            // larger than the card can: every second (third, ...) pixel
            let n = f.width.max(f.height).div_ceil(most);
            let (w, h) = (f.width / n, f.height / n);
            let mut small = Vec::with_capacity(Frame::bytes(w, h, f.layout));
            let mut plane = |from: usize, row: usize, w: u32, h: u32, size: usize| {
                for y in 0..h as usize {
                    for x in 0..w as usize {
                        let at = from + (y * row + x) * n as usize * size;
                        small.extend_from_slice(&f.data[at..at + size]);
                    }
                }
            };
            if form == Form::Yuv {
                let (row, all) = (f.width.div_ceil(2) as usize, (f.width * f.height) as usize);
                let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
                plane(0, f.width as usize, w, h, 1);
                plane(all, row, cw, ch, 1);
                plane(all + row * f.height.div_ceil(2) as usize, row, cw, ch, 1);
            } else {
                plane(0, f.width as usize, w, h, 4);
            }
            self.upload(key, form, w, h, &small);
        }
        key
    }

    /// Brings a picture to the graphics card, unless it is there already.
    fn upload(&mut self, key: Key, form: Form, w: u32, h: u32, data: &[u8]) {
        let tick = self.work.tick;
        if let Some(u) = self.uploads.get_mut(&key) {
            u.used = tick;
            return;
        }
        // Playing needs only a few textures in turn: with some of the same size there, the one not
        // used for longest is written over. Never one of this picture or the last, which may be all that
        // there is of another clip.
        let same = |u: &Upload| (u.form, u.w, u.h) == (form, w, h);
        let mut old: Vec<(u64, Key)> =
            self.uploads.iter().filter(|(_, u)| same(u)).map(|(k, u)| (u.used, *k)).collect();
        old.sort_by_key(|(used, _)| *used);
        let again = (old.len() >= 4 && old[0].0 + 1 < tick).then(|| self.uploads.remove(&old[0].1)).flatten();
        let mut u = again.unwrap_or_else(|| self.textures(form, w, h));
        u.used = tick;
        let queue = &self.work.gpu.queue;
        match form {
            Form::Yuv => {
                let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
                let (y, c) = data.split_at((w * h) as usize);
                let (cb, cr) = c.split_at((cw * ch) as usize);
                fill(queue, &u.textures[0], y, w);
                fill(queue, &u.textures[1], cb, cw);
                fill(queue, &u.textures[2], cr, cw);
            }
            Form::Premultiplied => fill(queue, &u.textures[0], data, w * 4),
            Form::Cover => fill(queue, &u.textures[0], data, w),
            Form::Straight => {
                let usage = TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING;
                let raw = texture_2d(&self.work.gpu.device, w, h, TextureFormat::Rgba8Unorm, usage);
                fill(queue, &raw, data, w * 4);
                let raw = raw.create_view(&Default::default());
                let load = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
                let n = <Numbers as bytemuck::Zeroable>::zeroed();
                self.work.pass_to(Pipe::Premultiply, &u.views[0], (w, h), load, &[&raw], &n);
            }
        }
        self.uploads.insert(key, u);
    }

    fn textures(&self, form: Form, w: u32, h: u32) -> Upload {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let (planes, format) = match form {
            Form::Yuv => (vec![(w, h), (cw, ch), (cw, ch)], TextureFormat::R8Unorm),
            Form::Cover => (vec![(w, h)], TextureFormat::R8Unorm),
            _ => (vec![(w, h)], TextureFormat::Rgba8Unorm),
        };
        let mut usage = TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING;
        if form == Form::Straight {
            usage |= TextureUsages::RENDER_ATTACHMENT;
        }
        let device = &self.work.gpu.device;
        let textures: Vec<_> =
            planes.into_iter().map(|(w, h)| texture_2d(device, w, h, format, usage)).collect();
        let views = textures.iter().map(|t| t.create_view(&Default::default())).collect();
        Upload { form, w, h, textures, views, used: 0 }
    }

    /// Drops frames that weren't used for a while, or the oldest ones when there are too many.
    fn tidy(&mut self) {
        let tick = self.work.tick;
        self.uploads.retain(|_, u| u.used + 240 > tick);
        let mut bytes: usize = self.uploads.values().map(Upload::bytes).sum();
        if bytes > KEEP_BYTES {
            let mut by_age: Vec<_> = self.uploads.iter().map(|(k, u)| (u.used, *k, u.bytes())).collect();
            by_age.sort_by_key(|a| a.0);
            for (used, key, size) in by_age {
                if bytes <= KEEP_BYTES || used + 2 > tick {
                    break;
                }
                self.uploads.remove(&key);
                bytes -= size;
            }
        }
        self.flows.tidy(tick);
        let uploads = &self.uploads;
        self.last.retain(|_, k| uploads.contains_key(k));
    }
}

/// A texture for [`Renderer::render_into`] that can also be shown by egui and read back.
pub fn output(gpu: &Gpu, w: u32, h: u32) -> wgpu::Texture {
    let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC;
    texture_2d(&gpu.device, w, h, TextureFormat::Rgba8Unorm, usage)
}
