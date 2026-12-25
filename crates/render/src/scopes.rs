//! Waveform, RGB parade, vectorscope and histogram of a finished picture, measured and drawn on the
//! graphics card.
use crate::{Gpu, output};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Brightness from left to right of the picture; the lines are 0, 25, 50, 75 and 100 %.
    Waveform,
    /// The same for red, green and blue, side by side.
    Parade,
    /// Colours: the further out, the stronger. The boxes are 75 % red, magenta, blue, cyan, green and
    /// yellow; skin lies along the line to the upper left.
    Vectorscope,
    /// How many pixels are how bright, for each channel.
    Histogram,
}

impl Scope {
    pub const ALL: [(Scope, &str); 4] = [
        (Scope::Waveform, "Waveform"),
        (Scope::Parade, "RGB parade"),
        (Scope::Vectorscope, "Vectorscope"),
        (Scope::Histogram, "Histogram"),
    ];
}

pub struct Scopes {
    gpu: Gpu,
    count: wgpu::ComputePipeline,
    peak: wgpu::ComputePipeline,
    /// Waveform and parade, vectorscope, histogram.
    draw: [wgpu::RenderPipeline; 3],
    numbers: wgpu::Buffer,
    drawn: HashMap<Scope, wgpu::Texture>,
}

/// 3 channels x 512 columns x 256 values, 4 bytes each.
const BYTES: u64 = 3 * 512 * 256 * 4;

impl Scopes {
    pub fn new(gpu: &Gpu) -> Scopes {
        let d = &gpu.device;
        let module = d.create_shader_module(wgpu::include_wgsl!("shaders/scopes.wgsl"));
        let compute = |entry| {
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let draw = ["fs_wave", "fs_vector", "fs_histogram"].map(|entry| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_scope"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let numbers = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scope"),
            size: BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (count, peak) = (compute("cs_count"), compute("cs_peak"));
        Scopes { gpu: gpu.clone(), count, peak, draw, numbers, drawn: HashMap::new() }
    }

    /// Measures `picture` and draws the scope w x h pixels large, on a transparent ground
    /// (Rgba8Unorm, for egui). `scale`: pixels per point of the screen, for lines that are as thick
    /// on every screen. The texture stays the same one as long as the size does.
    pub fn draw(
        &mut self,
        picture: &wgpu::Texture,
        what: Scope,
        w: u32,
        h: u32,
        scale: f32,
    ) -> &wgpu::Texture {
        let (w, h) = (w.max(16), h.max(16));
        if self.drawn.get(&what).is_none_or(|t| (t.width(), t.height()) != (w, h)) {
            self.drawn.insert(what, output(&self.gpu, w, h));
        }
        let out = &self.drawn[&what];
        let d = &self.gpu.device;
        // about as many pixels as Full HD has are enough
        let step = ((picture.width() * picture.height()) as f32 / 2_200_000.0).sqrt().ceil().max(1.0) as u32;
        let mut u = [0u32; 8];
        (u[0], u[1], u[4], u[5]) = (picture.width(), picture.height(), what as u32, step);
        (u[2], u[3], u[6]) = ((w as f32).to_bits(), (h as f32).to_bits(), scale.to_bits());
        let size = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scope"),
            contents: bytemuck::cast_slice(&u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let view = picture.create_view(&Default::default());
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let bind = |layout: wgpu::BindGroupLayout, entries: &[wgpu::BindGroupEntry]| {
            d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries })
        };
        let (size, numbers) = (size.as_entire_binding(), self.numbers.as_entire_binding());
        let source = entry(1, wgpu::BindingResource::TextureView(&view));
        let count = bind(
            self.count.get_bind_group_layout(0),
            &[entry(0, size.clone()), source, entry(2, numbers.clone())],
        );
        let mut enc = d.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.numbers, 0, None);
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&self.count);
        pass.set_bind_group(0, &count, &[]);
        let groups = |n: u32| n.div_ceil(step).div_ceil(8);
        pass.dispatch_workgroups(groups(picture.width()), groups(picture.height()), 1);
        if what == Scope::Histogram {
            let peak = bind(self.peak.get_bind_group_layout(0), &[entry(2, numbers.clone())]);
            pass.set_pipeline(&self.peak);
            pass.set_bind_group(0, &peak, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        drop(pass);
        let draw = &self.draw[(what as usize).saturating_sub(1)];
        let shown = bind(draw.get_bind_group_layout(0), &[entry(0, size), entry(3, numbers)]);
        let to = out.create_view(&Default::default());
        let ops = wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        };
        let attachment =
            wgpu::RenderPassColorAttachment { view: &to, depth_slice: None, resolve_target: None, ops };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(attachment)],
            ..Default::default()
        });
        pass.set_pipeline(draw);
        pass.set_bind_group(0, &shown, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        self.gpu.queue.submit([enc.finish()]);
        out
    }
}
