//! Movement: pictures in between those of a file (blended, or made with optical flow) and motion blur.
//!
//! Optical flow says for every place of a picture where it is in the next one. It is found from coarse to fine: pieces are
//! searched on small copies of both pictures, and what was found is made exact by solving equations, on larger and larger
//! copies. Both ways are done, so that it is known what gets hidden and what appears. All of it is in shaders/flow.wgsl.
use crate::passes::{Canvas, SLOT, Work, texture_2d};
use crate::renderer::{Form, Key, Renderer};
use crate::scene::Mid;
use qedit_core::Between;
use std::collections::HashMap;
use std::sync::OnceLock;
use wgpu::TextureFormat::{Depth32Float, Rgba16Float};
use wgpu::{TextureUsages, TextureView};

/// The finest level has at most so many texels: half the size for 1080p, a quarter for 4K.
const FINEST: u32 = 600_000;
/// On the processor less has to do.
const FINEST_SOFTWARE: u32 = 80_000;
/// More of the picture than this looks different although movement was looked for: it is a cut.
const CUT: f32 = 0.62;
/// Texels a tile of the motion blur covers.
const TILE: u32 = 16;
/// Movements not used for so many pictures are dropped.
const KEEP: u64 = 60;

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Take,
    Shrink,
    Features,
    Search,
    Match,
    Data,
    Solve,
    Median,
    Check,
    Mend,
    Mean,
    Under,
    Splat,
    Tidy,
    Fade,
    Between,
    Tiles,
    Spread,
    Smear,
    Trail,
    Sum,
    Keep,
}

/// (function, how many textures it draws into, how it is mixed with what is there)
const OPS: [(&str, usize, Option<wgpu::BlendState>); 22] = [
    ("fs_take", 1, None),
    ("fs_shrink", 1, None),
    ("fs_features", 1, None),
    ("fs_search", 1, None),
    ("fs_match", 1, None),
    ("fs_data", 2, None),
    ("fs_solve", 1, None),
    ("fs_median", 1, None),
    ("fs_check", 1, None),
    ("fs_mend", 1, None),
    ("fs_mean", 1, None),
    ("fs_under", 1, None),
    ("fs_splat", 1, None),
    ("fs_tidy", 1, None),
    ("fs_fade", 1, None),
    ("fs_between", 1, None),
    ("fs_tiles", 2, None),
    ("fs_spread", 2, None),
    ("fs_smear", 1, None),
    ("fs_trail", 1, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)),
    ("fs_sum", 1, Some(ADD)),
    ("fs_keep", 1, None),
];
const ADD: wgpu::BlendState = {
    let one = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState { color: one, alpha: one }
};

const TEXTURES: usize = 10;

/// The shaders of this file, compiled when the first clip needs them.
pub(crate) struct Pipes {
    bind: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    made: [OnceLock<wgpu::RenderPipeline>; OPS.len()],
    sampler: wgpu::Sampler,
    blank: TextureView,
}

impl Pipes {
    pub fn new(device: &wgpu::Device) -> Pipes {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty,
            count: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let numbers = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(SLOT as u64),
        };
        let mut entries = vec![
            entry(0, numbers),
            entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ];
        entries.extend((0..TEXTURES as u32).map(|i| entry(2 + i, texture)));
        let bind = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flow"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("flow"),
            bind_group_layouts: &[Some(&bind)],
            immediate_size: 0,
        });
        let code = [include_str!("shaders/lib.wgsl"), include_str!("shaders/flow.wgsl")].concat();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("flow"),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank = texture_2d(device, 1, 1, Rgba16Float, TextureUsages::TEXTURE_BINDING);
        let blank = blank.create_view(&Default::default());
        Pipes { bind, layout, module, made: Default::default(), sampler, blank }
    }

    fn get(&self, device: &wgpu::Device, op: Op) -> &wgpu::RenderPipeline {
        self.made[op as usize].get_or_init(|| {
            let (entry, targets, blend) = OPS[op as usize];
            let splat = op == Op::Splat;
            let target = Some(wgpu::ColorTargetState {
                format: Rgba16Float,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.module,
                    entry_point: Some(if splat { "vs_splat" } else { "vs_all" }),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: if splat {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    ..Default::default()
                },
                depth_stencil: splat.then(|| wgpu::DepthStencilState {
                    format: Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &self.module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &vec![target; targets],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

/// The numbers of flow.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Numbers {
    size: [f32; 2],
    from: [f32; 2],
    p: [[f32; 4]; 15],
}

impl Numbers {
    fn new(size: (u32, u32), from: (u32, u32), p: &[[f32; 4]]) -> Numbers {
        let f = |(w, h): (u32, u32)| [w as f32, h as f32];
        let mut n = Numbers { size: f(size), from: f(from), p: [[0.0; 4]; 15] };
        n.p[..p.len()].copy_from_slice(p);
        n
    }
}

/// One size of both pictures, one above the other.
struct Level {
    w: u32,
    h: u32,
    plain: TextureView,
    features: TextureView,
    flow: [TextureView; 3],
    data: [TextureView; 2],
}

/// Room to work in, for pictures of one size.
struct Desk {
    size: (u32, u32),
    /// The finest first.
    levels: Vec<Level>,
    /// Movement at a moment in between, before and after tidying up; the same size as the finest level.
    mid: [TextureView; 2],
    depth: TextureView,
    used: u64,
}

/// The movement between two pictures.
struct Flow {
    /// Both ways, one above the other: x, y, whether it is seen in the other picture, too, and how different it is.
    field: TextureView,
    /// Its mean, a single texel, and that of areas of 64 x 64 texels.
    mean: TextureView,
    areas: TextureView,
    size: (u32, u32),
    used: u64,
}

/// What the renderer keeps for this.
#[derive(Default)]
pub(crate) struct Flows {
    desks: Vec<Desk>,
    known: HashMap<(Key, Key), Flow>,
}

impl Flows {
    /// Drops what wasn't needed for a while.
    pub fn tidy(&mut self, tick: u64) {
        self.desks.retain(|d| d.used + KEEP > tick);
        self.known.retain(|_, f| f.used + KEEP > tick);
    }
}

pub fn knob(name: &str, d: f32) -> f32 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

fn target(work: &Work, w: u32, h: u32) -> TextureView {
    let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
    texture_2d(&work.gpu.device, w, h, Rgba16Float, usage).create_view(&Default::default())
}

struct Pass<'a> {
    op: Op,
    to: &'a [&'a TextureView],
    /// Left, top, width, height.
    part: (u32, u32, u32, u32),
    /// What is there stays, instead of being cleared.
    keep: bool,
    depth: Option<&'a TextureView>,
    /// Pieces to draw.
    count: u32,
}

impl<'a> Pass<'a> {
    fn new(op: Op, to: &'a [&'a TextureView], w: u32, h: u32) -> Pass<'a> {
        Pass { op, to, part: (0, 0, w, h), keep: false, depth: None, count: 1 }
    }
    fn run(&self, work: &mut Work, tex: &[&TextureView], n: &Numbers) {
        let offset = work.store(n);
        self.again(work, tex, offset);
    }
    /// With numbers that were stored before.
    fn again(&self, work: &mut Work, tex: &[&TextureView], offset: u32) {
        let shared = work.pipes.clone();
        let device = work.gpu.device.clone();
        let pipes = shared.flow.get_or_init(|| Pipes::new(&device));
        let numbers = wgpu::BufferBinding {
            buffer: &work.numbers,
            offset: 0,
            size: wgpu::BufferSize::new(SLOT as u64),
        };
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(numbers) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&pipes.sampler) },
        ];
        entries.extend((0..TEXTURES).map(|i| wgpu::BindGroupEntry {
            binding: 2 + i as u32,
            resource: wgpu::BindingResource::TextureView(tex.get(i).copied().unwrap_or(&pipes.blank)),
        }));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipes.bind,
            entries: &entries,
        });
        let load = if self.keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) };
        let colors: Vec<_> = self
            .to
            .iter()
            .map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })
            })
            .collect();
        let depth = self.depth.map(|view| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        });
        let mut pass = work.encoder().begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &colors,
            depth_stencil_attachment: depth,
            ..Default::default()
        });
        let (x, y, w, h) = self.part;
        pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
        pass.set_scissor_rect(x, y, w, h);
        pass.set_pipeline(pipes.get(&device, self.op));
        pass.set_bind_group(0, &bind, &[offset]);
        if self.op == Op::Splat { pass.draw(0..4, 0..self.count) } else { pass.draw(0..3, 0..1) }
    }
}

impl Desk {
    fn new(work: &Work, size: (u32, u32)) -> Desk {
        let most = if work.gpu.software { FINEST_SOFTWARE } else { FINEST };
        let mut part = 1;
        while (size.0 / part) * (size.1 / part) > most {
            part *= 2;
        }
        let (mut w, mut h) = (size.0.div_ceil(part).max(2), size.1.div_ceil(part).max(2));
        let mut levels = vec![];
        loop {
            let make = || target(work, w, 2 * h);
            levels.push(Level {
                w,
                h,
                plain: make(),
                features: make(),
                flow: [make(), make(), make()],
                data: [make(), make()],
            });
            if w.min(h) <= 24 {
                break;
            }
            (w, h) = (w.div_ceil(2), h.div_ceil(2));
        }
        let (w, h) = (levels[0].w, levels[0].h);
        let usage = TextureUsages::RENDER_ATTACHMENT;
        let depth = texture_2d(&work.gpu.device, w, h, Depth32Float, usage);
        Desk {
            size,
            levels,
            mid: [target(work, w, h), target(work, w, h)],
            depth: depth.create_view(&Default::default()),
            used: 0,
        }
    }

    /// Finds the movement. `a`, `b`: the textures of the two pictures.
    fn flow(&self, work: &mut Work, a: &[TextureView], b: &[TextureView], yuv: bool) -> Flow {
        let top = &self.levels[0];
        for (i, side) in [a, b].into_iter().enumerate() {
            let y = i as u32 * top.h;
            let mut p = Pass::new(Op::Take, &[], top.w, top.h);
            let to = [&top.plain];
            (p.to, p.part, p.keep) = (&to, (0, y, top.w, top.h), i > 0);
            let n = Numbers::new((top.w, top.h), self.size, &[[y as f32, f32::from(yuv), 0.0, 0.0]]);
            p.run(work, &side.iter().collect::<Vec<_>>(), &n);
        }
        for l in self.levels.windows(2) {
            let n = Numbers::new((l[1].w, l[1].h), (l[0].w, l[0].h), &[]);
            Pass::new(Op::Shrink, &[&l[1].plain], l[1].w, 2 * l[1].h).run(work, &[&l[0].plain], &n);
        }
        let mut coarser: Option<&Level> = None;
        for (i, l) in self.levels.iter().enumerate().rev() {
            let (size, rows) = ((l.w, l.h), 2 * l.h);
            Pass::new(Op::Features, &[&l.features], l.w, rows).run(
                work,
                &[&l.plain],
                &Numbers::new(size, size, &[]),
            );
            // the movement goes round between three textures; 0 has it at the end
            match coarser {
                None => Pass::new(Op::Search, &[&l.flow[0]], l.w, rows).run(
                    work,
                    &[&l.features],
                    &Numbers::new(size, size, &[[5.0, 0.0, 0.0, 0.0]]),
                ),
                Some(c) => {
                    let first = if i == 0 { 0.0 } else { 1.0 };
                    let n = Numbers::new(size, (c.w, c.h), &[[first, knob("PEN", 0.0008), knob("STAY", 12.0), 0.0]]);
                    Pass::new(Op::Match, &[&l.flow[0]], l.w, rows).run(work, &[&l.features, &c.flow[0]], &n);
                }
            }
            let (warps, rounds) = if i == 0 { (knob("W0", 2.0) as i32, knob("R0", 5.0) as i32) } else { (knob("W1", 3.0) as i32, knob("R1", 8.0) as i32) };
            for w in 0..warps {
                let last = w + 1 == warps;
                let n = Numbers::new(size, size, &[[knob("GK", 14.0), knob("GF", 0.04), knob("DE", 0.09), knob("DL", 0.05)]]);
                Pass::new(Op::Data, &[&l.data[0], &l.data[1]], l.w, rows).run(
                    work,
                    &[&l.features, &l.flow[0]],
                    &n,
                );
                let turns = [0.0, 1.0].map(|turn| Numbers::new(size, size, &[[if last { knob("A1", 0.12) } else { knob("A0", 0.12) }, knob("OM", 1.6), turn, if last { knob("E1", 0.01) } else { knob("E0", 0.01) }]]));
                let mut now = 0;
                for _ in 0..rounds {
                    for n in &turns {
                        let next = if now == 1 { 2 } else { 1 };
                        let tex = [&l.flow[now], &l.flow[0], &l.data[0], &l.data[1]];
                        Pass::new(Op::Solve, &[&l.flow[next]], l.w, rows).run(work, &tex, n);
                        now = next;
                    }
                }
                let n = Numbers::new(size, size, &[[1.0, 0.0, 0.0, 0.0]]);
                Pass::new(Op::Median, &[&l.flow[0]], l.w, rows).run(work, &[&l.flow[now], &l.features], &n);
            }
            let n = Numbers::new(size, size, &[]);
            Pass::new(Op::Check, &[&l.flow[1]], l.w, rows).run(work, &[&l.features, &l.flow[0]], &n);
            Pass::new(Op::Mend, &[&l.flow[0]], l.w, rows).run(work, &[&l.features, &l.flow[1]], &n);
            coarser = Some(l);
        }
        let field = target(work, top.w, 2 * top.h);
        let size = (top.w, top.h);
        Pass::new(Op::Keep, &[&field], top.w, 2 * top.h).run(work, &[&top.flow[0]], &Numbers::new(size, size, &[]));
        let (mut mean, mut at) = (field.clone(), (top.w, 2 * top.h));
        let mut areas = field.clone();
        while at != (1, 1) {
            let to = (at.0.div_ceil(4), at.1.div_ceil(4));
            let next = target(work, to.0, to.1);
            Pass::new(Op::Mean, &[&next], to.0, to.1).run(work, &[&mean], &Numbers::new(to, at, &[]));
            (mean, at) = (next, to);
            if at.0 * 32 > top.w {
                areas = mean.clone();
            }
        }
        Flow { field, mean, areas, size, used: 0 }
    }

    /// The movement as it is laid out `share` of the way from the first to the second picture.
    fn at(&self, work: &mut Work, f: &Flow, share: f32) {
        let (w, h) = f.size;
        // how far the pieces are apart
        let g = if work.gpu.software { 4 } else { 2 };
        let (across, down) = (w.div_ceil(g), h.div_ceil(g));
        let n = Numbers::new(f.size, f.size, &[[share, g as f32, across as f32, down as f32]]);
        Pass::new(Op::Under, &[&self.mid[0]], w, h).run(work, &[&f.field], &n);
        let mut p = Pass::new(Op::Splat, &[], w, h);
        let to = [&self.mid[0]];
        (p.to, p.keep, p.depth, p.count) = (&to, true, Some(&self.depth), 2 * across * down);
        p.run(work, &[&f.field], &n);
        Pass::new(Op::Tidy, &[&self.mid[1]], w, h).run(work, &[&self.mid[0]], &n);
    }

    /// Blurs a picture along the movement at this moment; `half`: half the time the shutter is open, in pictures.
    fn smear(&self, r: &mut Work, c: Canvas, f: &Flow, half: f32) -> Canvas {
        let (w, h) = f.size;
        let size = (w.div_ceil(TILE), h.div_ceil(TILE));
        let tiles: [TextureView; 4] = std::array::from_fn(|_| target(r, size.0, size.1));
        let n = Numbers::new(size, f.size, &[]);
        Pass::new(Op::Tiles, &[&tiles[0], &tiles[1]], size.0, size.1).run(r, &[&self.mid[1], &f.field], &n);
        for (a, b) in [(0, 2), (2, 0)] {
            Pass::new(Op::Spread, &[&tiles[b], &tiles[b + 1]], size.0, size.1).run(
                r,
                &[&tiles[a], &tiles[a + 1]],
                &n,
            );
        }
        let mut out = r.canvas(c.w, c.h);
        r.ready(&mut out);
        let n =
            Numbers::new((c.w, c.h), f.size, &[[0.0; 4], [half, TILE as f32, size.0 as f32, size.1 as f32]]);
        Pass::new(Op::Smear, &[&out.view()], c.w, c.h).run(
            r,
            &[&c.view(), &self.mid[1], &tiles[0], &tiles[1]],
            &n,
        );
        r.give(c);
        out
    }
}

impl Renderer {
    /// What is seen between two pictures of a file, as large as these are. None if there is nothing to do, or no way to:
    /// then the first one is shown.
    pub(crate) fn between(&mut self, a: Key, b: Key, mid: &Mid) -> Option<Canvas> {
        let (first, second) = (self.uploads.get(&a)?, self.uploads.get(&b)?);
        if a == b || (first.w, first.h, first.form) != (second.w, second.h, second.form) {
            return None;
        }
        let (w, h, yuv) = (first.w, first.h, first.form == Form::Yuv);
        let (a_views, b_views) = (first.views.clone(), second.views.clone());
        let mut tex: Vec<&TextureView> = vec![];
        let blank;
        {
            // RGBA pictures have one texture, not three
            let shared = self.work.pipes.clone();
            blank = shared.flow.get_or_init(|| Pipes::new(&self.work.gpu.device)).blank.clone();
        }
        for side in [&a_views, &b_views] {
            tex.extend((0..3).map(|i| side.get(i).unwrap_or(&blank)));
        }
        let share = mid.share as f32;
        let mut out = self.work.canvas(w, h);
        self.work.ready(&mut out);
        let to = out.view();
        if mid.way == Between::Blend && mid.smear <= 0.0 {
            let n = Numbers::new((w, h), (w, h), &[[share, f32::from(yuv), 0.0, 0.0]]);
            Pass::new(Op::Fade, &[&to], w, h).run(&mut self.work, &tex, &n);
            return Some(out);
        }
        let tick = self.work.tick;
        let desks = &mut self.flows.desks;
        let i = desks.iter().position(|d| d.size == (w, h)).unwrap_or_else(|| {
            desks.push(Desk::new(&self.work, (w, h)));
            desks.len() - 1
        });
        let desk = &mut desks[i];
        desk.used = tick;
        let flow = self
            .flows
            .known
            .entry((a, b))
            .or_insert_with(|| desk.flow(&mut self.work, &a_views, &b_views, yuv));
        flow.used = tick;
        desk.at(&mut self.work, flow, share);
        let op = if mid.way == Between::Motion { Op::Between } else { Op::Fade };
        let n = Numbers::new((w, h), flow.size, &[[share, f32::from(yuv), CUT, knob("DEBUG", 0.0)]]);
        tex.extend([&desk.mid[1], &flow.field, &flow.mean, &flow.areas]);
        Pass::new(op, &[&to], w, h).run(&mut self.work, &tex, &n);
        if mid.smear > 0.0 {
            out = desk.smear(&mut self.work, out, flow, mid.smear as f32 / 2.0);
        }
        Some(out)
    }

    /// Adds `part` of a canvas to another one of the same size.
    pub(crate) fn add(&mut self, c: &Canvas, part: f64, to: &Canvas) {
        let n = Numbers::new((c.w, c.h), (c.w, c.h), &[[part as f32, 0.0, 0.0, 0.0]]);
        let view = to.view();
        let to = [&view];
        let mut p = Pass::new(Op::Sum, &to, c.w, c.h);
        p.keep = true;
        p.run(&mut self.work, &[&c.view()], &n);
    }

    /// Draws a canvas over `to` in all the places it has while the shutter is open. `maps`: six numbers for each, by which a
    /// pixel of `to` is found on the canvas; `n`: how many places are drawn, those between them included.
    pub(crate) fn trail(&mut self, c: &Canvas, maps: &[[f64; 6]; 8], n: f64, opacity: f64, to: &mut Canvas) {
        let mut p = [[0.0f32; 4]; 13];
        // more would be too slow; noise hides the gaps
        let noise = if n > 96.0 { 1.0 } else { 0.0 };
        p[0] = [n.clamp(2.0, 96.0).ceil() as f32, noise, opacity as f32, 0.0];
        for (i, v) in maps.iter().flatten().enumerate() {
            p[1 + i / 4][i % 4] = *v as f32;
        }
        self.work.ready(to);
        let view = to.view();
        let targets = [&view];
        let mut pass = Pass::new(Op::Trail, &targets, to.w, to.h);
        pass.keep = true;
        pass.run(&mut self.work, &[&c.view()], &Numbers::new((c.w, c.h), (c.w, c.h), &p));
    }
}
