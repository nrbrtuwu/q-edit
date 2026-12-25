//! Finished pictures back to memory, several on their way at once, so that neither the graphics card
//! nor the encoder waits for the other.
use crate::Gpu;
use anyhow::{Context, Result, bail};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    /// 8 bit 4:2:0 for encoders, BT.709, limited range: all of Y, then U and V in turn. Width and
    /// height must be even.
    Nv12,
    /// 4 bytes a pixel, as it is in the texture.
    Rgba,
}

impl Pixels {
    /// Bytes of a picture.
    pub fn bytes(self, w: u32, h: u32) -> usize {
        let n = w as usize * h as usize;
        if self == Pixels::Nv12 { n * 3 / 2 } else { n * 4 }
    }
}

/// A queue of pictures: first in, first out.
pub struct Readback {
    gpu: Gpu,
    pixels: Pixels,
    w: u32,
    h: u32,
    /// Bytes from one row to the next on the graphics card.
    row: u32,
    convert: Option<Convert>,
    free: Vec<Slot>,
    waiting: VecDeque<(Slot, wgpu::SubmissionIndex, Arc<AtomicU8>)>,
    depth: usize,
    packed: Vec<u8>,
}

struct Convert {
    pipe: wgpu::ComputePipeline,
    size: wgpu::Buffer,
}

struct Slot {
    /// What the shader writes; can't be read directly.
    made: Option<wgpu::Buffer>,
    read: wgpu::Buffer,
}

impl Readback {
    /// `depth`: how many pictures may be on their way; 3 or 4 keep everything busy.
    pub fn new(gpu: &Gpu, w: u32, h: u32, pixels: Pixels, depth: usize) -> Readback {
        let row = if pixels == Pixels::Nv12 { w.next_multiple_of(4) } else { (w * 4).next_multiple_of(256) };
        let convert = (pixels == Pixels::Nv12).then(|| {
            assert!(w.is_multiple_of(2) && h.is_multiple_of(2), "NV12 needs an even size, not {w} x {h}");
            let module = gpu.device.create_shader_module(wgpu::include_wgsl!("shaders/nv12.wgsl"));
            let pipe = gpu.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("nv12"),
                layout: None,
                module: &module,
                entry_point: Some("nv12"),
                compilation_options: Default::default(),
                cache: None,
            });
            let size = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nv12"),
                contents: bytemuck::cast_slice(&[w, h, row, 0]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            Convert { pipe, size }
        });
        let gpu = gpu.clone();
        let depth = depth.max(1);
        Readback {
            gpu,
            pixels,
            w,
            h,
            row,
            convert,
            free: vec![],
            waiting: VecDeque::new(),
            depth,
            packed: vec![],
        }
    }

    fn slot(&self) -> Slot {
        let rows = if self.pixels == Pixels::Nv12 { self.h * 3 / 2 } else { self.h };
        let make = |usage| {
            self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: self.row as u64 * rows as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        Slot {
            made: self.convert.is_some().then(|| make(U::STORAGE | U::COPY_SRC)),
            read: make(U::MAP_READ | U::COPY_DST),
        }
    }

    /// As many are on their way as allowed: take one out before the next `push`.
    pub fn full(&self) -> bool {
        self.waiting.len() >= self.depth
    }
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Starts fetching a finished picture. The texture can be drawn over right after.
    pub fn push(&mut self, picture: &wgpu::Texture) {
        assert_eq!((picture.width(), picture.height()), (self.w, self.h));
        let slot = self.free.pop().unwrap_or_else(|| self.slot());
        let device = &self.gpu.device;
        let mut enc = device.create_command_encoder(&Default::default());
        if let (Some(c), Some(made)) = (&self.convert, &slot.made) {
            let view = picture.create_view(&Default::default());
            let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &c.pipe.get_bind_group_layout(0),
                entries: &[
                    entry(0, c.size.as_entire_binding()),
                    entry(1, wgpu::BindingResource::TextureView(&view)),
                    entry(2, made.as_entire_binding()),
                ],
            });
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&c.pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(self.w.div_ceil(32), self.h.div_ceil(16), 1);
            drop(pass);
            enc.copy_buffer_to_buffer(made, 0, &slot.read, 0, made.size());
        } else {
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.row),
                rows_per_image: None,
            };
            let to = wgpu::TexelCopyBufferInfo { buffer: &slot.read, layout };
            enc.copy_texture_to_buffer(picture.as_image_copy(), to, picture.size());
        }
        let index = self.gpu.queue.submit([enc.finish()]);
        let state = Arc::new(AtomicU8::new(0));
        let done = state.clone();
        slot.read.map_async(wgpu::MapMode::Read, .., move |r| {
            done.store(if r.is_ok() { 1 } else { 2 }, Ordering::Release);
        });
        self.waiting.push_back((slot, index, state));
    }

    /// The oldest picture can be taken out without waiting.
    pub fn ready(&self) -> bool {
        let Some((_, _, state)) = self.waiting.front() else { return false };
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        state.load(Ordering::Acquire) != 0
    }

    /// Waits for the oldest picture and hands its bytes to `f`, rows without gaps. None when none is
    /// on its way.
    pub fn pop<R>(&mut self, f: impl FnOnce(&[u8]) -> R) -> Result<Option<R>> {
        let Some((slot, index, state)) = self.waiting.pop_front() else { return Ok(None) };
        // when another thread polls at the same moment, that one is told, maybe a little after this wait is over
        let begin = Instant::now();
        while state.load(Ordering::Acquire) == 0 && begin.elapsed() < Duration::from_secs(20) {
            let wait = wgpu::PollType::Wait { submission_index: Some(index.clone()), timeout: None };
            self.gpu.device.poll(wait).context("The graphics card stopped answering.")?;
            if state.load(Ordering::Acquire) == 0 {
                std::thread::sleep(Duration::from_micros(50));
            }
        }
        if state.load(Ordering::Acquire) != 1 {
            bail!("The picture couldn't be fetched from the graphics card.");
        }
        let tight = if self.pixels == Pixels::Nv12 { self.w } else { self.w * 4 };
        let data = slot.read.get_mapped_range(..).context("The picture couldn't be read.")?;
        let r = if tight == self.row {
            f(&data)
        } else {
            self.packed.clear();
            for row in data.chunks_exact(self.row as usize) {
                self.packed.extend_from_slice(&row[..tight as usize]);
            }
            f(&self.packed)
        };
        drop(data);
        slot.read.unmap();
        self.free.push(slot);
        Ok(Some(r))
    }
}

/// One picture as RGBA, waiting for it: for thumbnails, stills and tests.
pub fn read_rgba(gpu: &Gpu, picture: &wgpu::Texture) -> Result<Vec<u8>> {
    let mut r = Readback::new(gpu, picture.width(), picture.height(), Pixels::Rgba, 1);
    r.push(picture);
    Ok(r.pop(<[u8]>::to_vec)?.unwrap_or_default())
}
