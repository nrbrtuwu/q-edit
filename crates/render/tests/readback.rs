//! Several threads fetch pictures from one graphics card at once, as an export and the stills of its page do.
use qedit_render::{Gpu, read_rgba};

#[test]
fn threads_share_a_card() {
    let gpu = Gpu::headless(None).unwrap();
    let failed: Vec<String> = std::thread::scope(|s| {
        let work: Vec<_> = (0..8u8)
            .map(|n| {
                let gpu = &gpu;
                s.spawn(move || {
                    let size = wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 };
                    let made = gpu.device.create_texture(&wgpu::TextureDescriptor {
                        label: None,
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                    let layout = wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: None,
                    };
                    gpu.queue.write_texture(made.as_image_copy(), &[n * 30; 64 * 64 * 4], layout, size);
                    let one = |_| match read_rgba(gpu, &made) {
                        Ok(p) if p.iter().all(|v| *v == n * 30) => None,
                        Ok(_) => Some("another picture".to_owned()),
                        Err(e) => Some(format!("{e:#}")),
                    };
                    (0..400).filter_map(one).collect::<Vec<_>>()
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    assert!(failed.is_empty(), "{} of 3200 failed: {}", failed.len(), failed[0]);
}
