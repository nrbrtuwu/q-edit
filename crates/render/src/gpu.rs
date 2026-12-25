//! The graphics card.
use crate::passes::Pipes;
use anyhow::{Context, Result, bail};
use std::sync::{Arc, OnceLock};

/// Cheap to clone. Clones share their compiled shaders, so everything that draws should use clones
/// of the same one.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Of the card, e.g. "AMD Radeon RX 9060 XT".
    pub name: String,
    /// "Vulkan" or "Direct3D 12"
    pub backend: String,
    /// Drawn by the processor: right, but far slower than a graphics card.
    pub software: bool,
    pub(crate) pipes: Arc<OnceLock<Arc<Pipes>>>,
}

impl Gpu {
    /// The card something else (egui) has already opened.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Gpu {
        let info = device.adapter_info();
        let backend = match info.backend {
            wgpu::Backend::Vulkan => "Vulkan".into(),
            wgpu::Backend::Dx12 => "Direct3D 12".into(),
            other => format!("{other:?}"),
        };
        let software = info.device_type == wgpu::DeviceType::Cpu;
        Gpu { name: info.name, backend, software, device, queue, pipes: Arc::default() }
    }

    /// The limits to open a device with: the usual ones, but textures as large as the card can, for
    /// 8K and photos. Also meant for egui's device.
    pub fn limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
        let card = adapter.limits();
        wgpu::Limits {
            max_texture_dimension_2d: card.max_texture_dimension_2d.min(16384),
            max_buffer_size: card.max_buffer_size,
            max_storage_buffer_binding_size: card.max_storage_buffer_binding_size,
            ..wgpu::Limits::default().or_worse_values_from(&card)
        }
    }

    /// Without a window. None: Vulkan, else Direct3D 12. QEDIT_SOFTWARE=1 takes Windows' software
    /// renderer, as on a computer without a graphics card.
    pub fn headless(backends: Option<wgpu::Backends>) -> Result<Gpu> {
        let software = std::env::var_os("QEDIT_SOFTWARE").is_some();
        let backends = if software { Some(wgpu::Backends::DX12) } else { backends };
        let tries = backends.map_or(vec![wgpu::Backends::VULKAN, wgpu::Backends::DX12], |b| vec![b]);
        for backends in tries {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backends;
            let options = wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: software,
                ..Default::default()
            };
            let instance = wgpu::Instance::new(desc);
            let Ok(adapter) = pollster::block_on(instance.request_adapter(&options)) else { continue };
            let device = adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("q-edit"),
                required_limits: Gpu::limits(&adapter),
                ..Default::default()
            });
            let (device, queue) =
                pollster::block_on(device).context("The graphics card couldn't be opened.")?;
            return Ok(Gpu::new(device, queue));
        }
        bail!("No graphics card with Vulkan or Direct3D 12 was found.")
    }
}
