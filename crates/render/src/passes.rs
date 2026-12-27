//! The plumbing of the renderer: shaders, textures to draw into, and the passes a picture is made of.
use crate::Gpu;
use std::sync::{Arc, OnceLock};
use wgpu::TextureFormat::{Rgba8Unorm, Rgba16Float};

/// Bytes of numbers a pass can have; every shader's struct is exactly as large.
pub(crate) const SLOT: usize = 256;
/// Passes that fit into one submission.
const PASSES: usize = 512;

#[derive(Clone, Copy, PartialEq)]
enum File {
    Draw,
    Effects,
    Mix,
    Edits,
    Moves,
}

macro_rules! pipes {
    ($($name:ident $file:ident $entry:literal $format:ident $over:literal;)*) => {
        /// A shader with where its result goes.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub(crate) enum Pipe { $($name),* }
        /// (file, function, format, whether it is drawn over what is there)
        const PIPES: &[(File, &str, wgpu::TextureFormat, bool)] =
            &[$((File::$file, $entry, $format, $over)),*];
    };
}
pipes! {
    Draw Draw "fs_draw" Rgba16Float true;
    Premultiply Mix "fs_premultiply" Rgba8Unorm false;
    Finish Mix "fs_finish" Rgba8Unorm false;
    Blend Mix "fs_blend" Rgba16Float false;
    Transition Mix "fs_transition" Rgba16Float true;
    Half Effects "fs_half" Rgba16Float false;
    Gauss Effects "fs_gauss" Rgba16Float false;
    Up Effects "fs_up" Rgba16Float false;
    Line Effects "fs_line" Rgba16Float false;
    Zoom Effects "fs_zoom" Rgba16Float false;
    Cells Effects "fs_cells" Rgba16Float false;
    Squares Effects "fs_squares" Rgba16Float false;
    Bright Effects "fs_bright" Rgba16Float false;
    Glow Effects "fs_glow" Rgba16Float false;
    Leak Effects "fs_leak" Rgba16Float false;
    Colour Effects "fs_colour" Rgba16Float false;
    Lut Effects "fs_lut" Rgba16Float false;
    Chroma Effects "fs_chroma" Rgba16Float false;
    Luma Effects "fs_luma" Rgba16Float false;
    Split Effects "fs_split" Rgba16Float false;
    Glitch Effects "fs_glitch" Rgba16Float false;
    Tube Effects "fs_tube" Rgba16Float false;
    Dots Effects "fs_dots" Rgba16Float false;
    Edges Effects "fs_edges" Rgba16Float false;
    Mirror Effects "fs_mirror" Rgba16Float false;
    Lens Effects "fs_lens" Rgba16Float false;
    Shake Effects "fs_shake" Rgba16Float false;
    Border Effects "fs_border" Rgba16Float false;
    Outline Effects "fs_outline" Rgba16Float false;
    Shadow Effects "fs_shadow" Rgba16Float false;
    Sharpen Effects "fs_sharpen" Rgba16Float false;
    MaskShape Mix "fs_mask_shape" Rgba16Float false;
    Masked Mix "fs_masked" Rgba16Float false;
    Turn Edits "fs_turn" Rgba16Float false;
    Fringe Edits "fs_fringe" Rgba16Float false;
    Shining Edits "fs_shining" Rgba16Float false;
    Gather Edits "fs_gather" Rgba16Float false;
    Shine Edits "fs_shine" Rgba16Float false;
    Streak Edits "fs_streak" Rgba16Float false;
    Neon Edits "fs_neon" Rgba16Float false;
    NeonMix Edits "fs_neon_mix" Rgba16Float false;
    Light Edits "fs_light" Rgba16Float false;
    Burn Edits "fs_burn" Rgba16Float false;
    Vhs Edits "fs_vhs" Rgba16Float false;
    Dust Edits "fs_dust" Rgba16Float false;
    Rush Edits "fs_rush" Rgba16Float false;
    Impact Edits "fs_impact" Rgba16Float false;
    ShakeBlur Edits "fs_shake_blur" Rgba16Float false;
    Tile Edits "fs_tile" Rgba16Float false;
    Bend Edits "fs_bend" Rgba16Float false;
    Kaleido Edits "fs_kaleido" Rgba16Float false;
    Seed Edits "fs_seed" Rgba16Float false;
    Flood Edits "fs_flood" Rgba16Float false;
    Sticker Edits "fs_sticker" Rgba16Float false;
    Move Moves "fs_move" Rgba16Float true;
    Pull Moves "fs_pull" Rgba16Float true;
    Card Moves "fs_card" Rgba16Float true;
    Cube Moves "fs_cube" Rgba16Float true;
    Cover Moves "fs_cover" Rgba16Float true;
    Melt Moves "fs_melt" Rgba16Float true;
    Ink Moves "fs_ink" Rgba16Float true;
    Burnt Moves "fs_burnt" Rgba16Float true;
}

/// All shaders of a graphics card, each compiled when first used.
pub(crate) struct Pipes {
    device: wgpu::Device,
    bind: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    files: [OnceLock<wgpu::ShaderModule>; 5],
    made: Vec<OnceLock<wgpu::RenderPipeline>>,
    sampler: wgpu::Sampler,
    blank: wgpu::TextureView,
    pub flow: OnceLock<crate::flow::Pipes>,
}

impl Pipes {
    /// The ones of this card. The first call starts compiling them all in the background.
    pub fn of(gpu: &Gpu) -> Arc<Pipes> {
        let make = || {
            let pipes = Arc::new(Pipes::new(&gpu.device));
            let all = pipes.clone();
            let thread = std::thread::Builder::new().name("shaders".into());
            let started = thread.spawn(move || {
                for i in 0..PIPES.len() {
                    all.get(i);
                }
            });
            if let Err(e) = started {
                log::warn!("shaders are compiled when needed: {e}");
            }
            pipes
        };
        gpu.pipes.get_or_init(make).clone()
    }

    fn new(device: &wgpu::Device) -> Pipes {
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
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let bind = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pass"),
            entries: &[
                entry(0, numbers),
                entry(1, sampler),
                entry(2, texture),
                entry(3, texture),
                entry(4, texture),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pass"),
            bind_group_layouts: &[Some(&bind)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank = texture_2d(device, 1, 1, Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING);
        Pipes {
            device: device.clone(),
            bind,
            layout,
            files: Default::default(),
            made: (0..PIPES.len()).map(|_| OnceLock::new()).collect(),
            sampler,
            blank: blank.create_view(&Default::default()),
            flow: OnceLock::new(),
        }
    }

    fn get(&self, i: usize) -> &wgpu::RenderPipeline {
        self.made[i].get_or_init(|| {
            let (file, entry, format, over) = PIPES[i];
            let module = self.files[file as usize].get_or_init(|| {
                let lib = include_str!("shaders/lib.wgsl");
                let numbers = include_str!("shaders/numbers.wgsl");
                let shots = include_str!("shaders/shots.wgsl");
                let code = match file {
                    File::Draw => [lib, include_str!("shaders/draw.wgsl"), ""].concat(),
                    File::Effects => [lib, numbers, include_str!("shaders/effects.wgsl")].concat(),
                    File::Mix => [
                        lib,
                        numbers,
                        shots,
                        include_str!("shaders/mix.wgsl"),
                        include_str!("shaders/mask.wgsl"),
                    ]
                    .concat(),
                    File::Edits => [lib, numbers, include_str!("shaders/edits.wgsl")].concat(),
                    File::Moves => [lib, numbers, shots, include_str!("shaders/moves.wgsl")].concat(),
                };
                self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(entry),
                    source: wgpu::ShaderSource::Wgsl(code.into()),
                })
            });
            let quad = file == File::Draw;
            self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(if quad { "vs_draw" } else { "vs_full" }),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: if quad {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: over.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

pub(crate) fn texture_2d(
    device: &wgpu::Device,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// Writes tightly packed rows into a texture.
pub(crate) fn fill(queue: &wgpu::Queue, t: &wgpu::Texture, data: &[u8], row: u32) {
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
    queue.write_texture(t.as_image_copy(), data, layout, t.size());
}

/// A texture to draw into, kept for the next picture.
struct Target {
    view: wgpu::TextureView,
    w: u32,
    h: u32,
    used: u64,
}

/// A picture being worked on: the top left `w` x `h` texels of a texture that may be larger.
pub(crate) struct Canvas {
    target: Target,
    pub w: u32,
    pub h: u32,
    /// Its top left corner, in texels from the centre of the picture it belongs to.
    pub at: (f64, f64),
    /// The whole picture, in texels; the canvas may hold only a part of it.
    pub pic: (f64, f64),
    /// Texels in a pixel of the sequence.
    pub unit: f64,
    /// Around the picture is nothing, instead of its edge or mirror image.
    pub open: bool,
    /// What it is filled with before the first pass draws on it; None once that is done.
    fresh: Option<wgpu::Color>,
}

impl Canvas {
    pub fn view(&self) -> wgpu::TextureView {
        self.target.view.clone()
    }
    pub fn fill(&mut self, c: wgpu::Color) {
        self.fresh = Some(c);
    }
}

pub(crate) struct Work {
    pub gpu: Gpu,
    pub pipes: Arc<Pipes>,
    pub numbers: wgpu::Buffer,
    data: Vec<u8>,
    enc: Option<wgpu::CommandEncoder>,
    free: Vec<Target>,
    max: u32,
    /// Counts finished pictures.
    pub tick: u64,
}

impl Work {
    pub fn new(gpu: &Gpu) -> Work {
        let numbers = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("numbers"),
            size: (SLOT * PASSES) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let max = gpu.device.limits().max_texture_dimension_2d;
        let data = Vec::with_capacity(SLOT * PASSES);
        Work { gpu: gpu.clone(), pipes: Pipes::of(gpu), numbers, data, enc: None, free: vec![], max, tick: 1 }
    }

    /// The largest side a texture can have.
    pub fn max(&self) -> u32 {
        self.max
    }

    /// A transparent canvas.
    pub fn canvas(&mut self, w: u32, h: u32) -> Canvas {
        let (w, h) = (w.clamp(1, self.max), h.clamp(1, self.max));
        // in steps, so that something that grows from frame to frame can use the same textures
        let step = |n: u32| n.next_multiple_of(if n > 512 { 128 } else { 32 }).min(self.max);
        let (tw, th) = (step(w), step(h));
        let target = match self.free.iter().position(|t| (t.w, t.h) == (tw, th)) {
            Some(i) => self.free.swap_remove(i),
            None => {
                let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
                let t = texture_2d(&self.gpu.device, tw, th, Rgba16Float, usage);
                Target { view: t.create_view(&Default::default()), w: tw, h: th, used: 0 }
            }
        };
        let (pw, ph) = (w as f64, h as f64);
        let fresh = Some(wgpu::Color::TRANSPARENT);
        Canvas { target, w, h, at: (-pw / 2.0, -ph / 2.0), pic: (pw, ph), unit: 1.0, open: false, fresh }
    }

    /// Gives its texture back for others.
    pub fn give(&mut self, c: Canvas) {
        self.free.push(Target { used: self.tick, ..c.target });
    }

    pub fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        let device = &self.gpu.device;
        self.enc.get_or_insert_with(|| device.create_command_encoder(&Default::default()))
    }

    /// Keeps the numbers of the next pass; returns where they are in the buffer.
    pub fn store<U: bytemuck::Pod>(&mut self, u: &U) -> u32 {
        assert_eq!(size_of::<U>(), SLOT);
        if self.data.len() == SLOT * PASSES {
            self.flush();
        }
        let offset = self.data.len() as u32;
        self.data.extend_from_slice(bytemuck::bytes_of(u));
        offset
    }

    /// Makes sure that a canvas nothing was drawn on is empty before it is read.
    pub fn ready(&mut self, c: &mut Canvas) {
        if let Some(color) = c.fresh.take() {
            let view = c.view();
            let load = wgpu::LoadOp::Clear(color);
            begin(self.encoder(), &view, load);
        }
    }

    /// Draws on a canvas. `u` are the shader's numbers, `tex` the textures it reads.
    pub fn pass<U: bytemuck::Pod>(&mut self, pipe: Pipe, to: &mut Canvas, tex: &[&wgpu::TextureView], u: &U) {
        let load = to.fresh.take().map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear);
        let view = to.view();
        self.pass_to(pipe, &view, (to.w, to.h), load, tex, u);
    }

    pub fn pass_to<U: bytemuck::Pod>(
        &mut self,
        pipe: Pipe,
        view: &wgpu::TextureView,
        size: (u32, u32),
        load: wgpu::LoadOp<wgpu::Color>,
        tex: &[&wgpu::TextureView],
        u: &U,
    ) {
        let offset = self.store(u);
        let pipes = self.pipes.clone();
        let texture = |i: usize| wgpu::BindGroupEntry {
            binding: 2 + i as u32,
            resource: wgpu::BindingResource::TextureView(tex.get(i).copied().unwrap_or(&pipes.blank)),
        };
        let numbers = wgpu::BufferBinding {
            buffer: &self.numbers,
            offset: 0,
            size: wgpu::BufferSize::new(SLOT as u64),
        };
        let bind = self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipes.bind,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(numbers) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&pipes.sampler) },
                texture(0),
                texture(1),
                texture(2),
            ],
        });
        let mut pass = begin(self.encoder(), view, load);
        pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, size.0, size.1);
        pass.set_pipeline(pipes.get(pipe as usize));
        pass.set_bind_group(0, &bind, &[offset]);
        pass.draw(0..if pipe == Pipe::Draw { 4 } else { 3 }, 0..1);
    }

    /// Sends everything recorded so far to the graphics card.
    pub fn flush(&mut self) {
        if let Some(enc) = self.enc.take() {
            self.gpu.queue.write_buffer(&self.numbers, 0, &self.data);
            self.gpu.queue.submit([enc.finish()]);
        }
        self.data.clear();
    }

    /// The picture is finished; textures not used for a while are freed.
    pub fn end(&mut self) {
        self.flush();
        self.tick += 1;
        let tick = self.tick;
        self.free.retain(|t| t.used + 60 > tick);
    }
}

fn begin<'a>(
    enc: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    })
}
