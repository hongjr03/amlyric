//! The GPU renderer for the shared background field.
//!
//! The CPU renderer (`core::background::mesh`) produces 128×107 bytes; this
//! produces the same field at 512 texels wide, once per frame, into an offscreen
//! texture that egui then samples per bubble. Resolution is the whole point: the
//! grain rules are identical, but at four times the texels the same feature size
//! is smooth instead of speckled.
//!
//! Everything that decides *what* the field looks like still comes from the
//! shared core — `Look`, `placement` and `shaded_palette` — so the two renderers
//! cannot drift apart. This module only turns those numbers into a uniform block
//! and issues one draw.
use amlyric_core::background::{self as core, Look};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;

/// Field resolution. The aspect matches the 1200×1000 layout field so a bubble
/// samples it without stretching.
pub const FIELD: [u32; 2] = [512, 427];
/// Four palette swatches, four blobs, and three parameter vectors.
const FLOATS: usize = 4 * 4 + 4 * 4 + 4 + 4 + 4;
const UNIFORM_BYTES: usize = FLOATS * std::mem::size_of::<f32>();

/// The pipeline and its output texture. Independent of egui so it can also be
/// driven headless (see the readback test).
pub struct Wash {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    /// Only the readback test needs the handle itself; the view keeps the
    /// texture alive for rendering.
    #[cfg(test)]
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}
#[cfg(test)]
impl Default for Wash {
    fn default() -> Self {
        Self::headless().expect("a GPU adapter for the background field")
    }
}
#[cfg(test)]
impl Wash {
    /// A device with no window behind it, for the readback tests. `None` on a
    /// machine without a usable adapter, so the tests skip instead of failing
    /// where the overlay could never run anyway.
    pub fn headless() -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("background-wash"),
            ..Default::default()
        }))
        .ok()?;
        Some(Self::new(&device, &queue))
    }
}
impl Wash {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let (device, queue) = (device.clone(), queue.clone());
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("background-field"),
            size: wgpu::Extent3d {
                width: FIELD[0],
                height: FIELD[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Gamma-space like egui's own textures, so a value written by the
            // shader is the same byte the CPU renderer would have written.
            format: wgpu::TextureFormat::Rgba8Unorm,
            // COPY_SRC exists for the readback test, which checks the shader
            // against the CPU renderer instead of trusting it.
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("background-wash"),
            source: wgpu::ShaderSource::Wgsl(include_str!("render/wash.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("background-wash"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES as u64),
                },
                count: None,
            }],
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("background-wash"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("background-wash"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("background-wash"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("background-wash"),
                    bind_group_layouts: &[Some(&layout)],
                    immediate_size: 0,
                }),
            ),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
        });
        Self {
            device,
            queue,
            pipeline,
            bind,
            uniforms,
            #[cfg(test)]
            texture: texture.clone(),
            view,
        }
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Re-render the field for this frame's parameters and submit it. The
    /// command buffer is submitted before egui paints, so the frame reads it.
    pub fn render(&self, look: &Look, palette: [[f32; 3]; 4]) {
        self.queue
            .write_buffer(&self.uniforms, 0, &pack(look, palette));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("background-field"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("background-field"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }
}

/// The wash as egui sees it: a native texture id the bubbles sample.
pub struct Field {
    wash: Wash,
    id: egui::TextureId,
}
impl Field {
    pub fn new(state: &RenderState) -> Self {
        let wash = Wash::new(&state.device, &state.queue);
        let id = state.renderer.write().register_native_texture(
            &state.device,
            wash.view(),
            wgpu::FilterMode::Linear,
        );
        Self { wash, id }
    }
    pub fn id(&self) -> egui::TextureId {
        self.id
    }
    pub fn render(&self, look: &Look, palette: [[f32; 3]; 4]) {
        self.wash.render(look, palette);
    }
}

/// Lay the shared core's numbers out in the order `wash.wgsl` declares.
fn pack(look: &Look, palette: [[f32; 3]; 4]) -> Vec<u8> {
    let shaded = core::shaded_palette(palette, look);
    let blobs = core::placement(look);
    let mut floats = Vec::with_capacity(FLOATS);
    for swatch in shaded {
        floats.extend_from_slice(&[swatch[0], swatch[1], swatch[2], 0.0]);
    }
    for blob in blobs {
        floats.extend_from_slice(&blob);
    }
    floats.extend_from_slice(&[look.warp, look.scale, look.detail, look.glow]);
    floats.extend_from_slice(&[
        look.spin,
        look.bright - 0.5,
        core::BAND_FLOOR,
        core::BAND_TOP,
    ]);
    floats.extend_from_slice(&[FIELD[0] as f32, FIELD[1] as f32, 0.0, 0.0]);
    floats
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Render the field and read the bytes back, so the shader can be checked
    /// against the CPU renderer instead of trusted.
    fn readback(wash: &Wash, look: &Look, palette: [[f32; 3]; 4]) -> Vec<u8> {
        wash.render(look, palette);
        let size = FIELD[0] as u64 * FIELD[1] as u64 * 4;
        let buffer = wash.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("field-readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = wash
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("field-readback"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &wash.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    // 512 texels of RGBA8 is already 256-byte aligned.
                    bytes_per_row: Some(FIELD[0] * 4),
                    rows_per_image: Some(FIELD[1]),
                },
            },
            wgpu::Extent3d {
                width: FIELD[0],
                height: FIELD[1],
                depth_or_array_layers: 1,
            },
        );
        wash.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        wash.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("device poll");
        receiver.recv().expect("map callback").expect("map ok");
        buffer
            .slice(..)
            .get_mapped_range()
            .expect("map range")
            .to_vec()
    }

    fn red(pixels: &[u8]) -> Vec<f32> {
        pixels
            .iter()
            .step_by(4)
            .map(|value| *value as f32)
            .collect()
    }

    fn mean(values: &[f32]) -> f32 {
        values.iter().sum::<f32>() / values.len() as f32
    }

    fn spread(values: &[f32]) -> f32 {
        let mean = mean(values);
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32).sqrt()
    }

    const PALETTE: [[f32; 3]; 4] = [
        [0.62, 0.16, 0.22],
        [0.12, 0.28, 0.52],
        [0.55, 0.42, 0.12],
        [0.18, 0.40, 0.30],
    ];

    #[test]
    fn the_gpu_field_matches_the_cpu_field_and_stays_in_the_band() {
        let Some(wash) = Wash::headless() else {
            eprintln!("no GPU adapter: skipping the field readback");
            return;
        };
        let look = Look {
            spin: 0.7,
            bright: 0.55,
            bands: [0.6, 0.4, 0.3],
            width: [0.3; 3],
            ..Look::default()
        };
        let gpu = readback(&wash, &look, PALETTE);
        assert_eq!(gpu.len(), (FIELD[0] * FIELD[1] * 4) as usize);
        // Readability: nothing brighter than the band ceiling, nothing pure black.
        for pixel in gpu.chunks_exact(4) {
            assert!(pixel[3] == 255, "the wash is opaque");
            for channel in &pixel[..3] {
                assert!(
                    (8..=77).contains(channel),
                    "channel {channel} escaped the readability band"
                );
            }
        }
        // The same design as the CPU renderer: a palette gradient plus soft grain.
        let values = red(&gpu);
        let cpu = red(&core::mesh(PALETTE, &look, 128, 107));
        let (gpu_mean, cpu_mean) = (mean(&values), mean(&cpu));
        assert!(
            (gpu_mean - cpu_mean).abs() < 12.0,
            "gpu {gpu_mean} vs cpu {cpu_mean}"
        );
        assert!(spread(&values) > 3.0, "the field is flat");
        // Softness: neighbouring texels must not step hard (that is what read as
        // dense speckle on the CPU field before the grain was tuned down).
        let mut step = 0.0;
        let mut pairs = 0.0;
        for row in 0..FIELD[1] as usize {
            for column in 0..FIELD[0] as usize - 1 {
                let at = row * FIELD[0] as usize + column;
                step += (values[at] - values[at + 1]).abs();
                pairs += 1.0;
            }
        }
        assert!(step / pairs < 3.0, "the grain is speckled again");
    }

    #[test]
    fn the_gpu_field_brightens_on_the_beat_and_follows_the_palette() {
        let Some(wash) = Wash::headless() else {
            eprintln!("no GPU adapter: skipping the field readback");
            return;
        };
        let quiet = Look {
            glow: 0.0,
            ..Look::default()
        };
        let beat = Look {
            glow: 0.16,
            beat: 1.0,
            ..Look::default()
        };
        let before = mean(&red(&readback(&wash, &quiet, PALETTE)));
        let after = mean(&red(&readback(&wash, &beat, PALETTE)));
        assert!(after > before * 1.05, "{before} -> {after}");
        let blue = mean(&red(&readback(&wash, &quiet, [[0.1, 0.2, 0.6]; 4])));
        assert!((blue - before).abs() > 2.0, "palette is ignored");
    }

    #[test]
    fn the_uniform_block_matches_what_the_shader_declares() {
        let look = Look::default();
        let bytes = pack(&look, [[0.25, 0.5, 0.75]; 4]);
        // Four vec4 swatches, four vec4 blobs and three vec4 parameters.
        assert_eq!(bytes.len(), 11 * 16);
    }

    #[test]
    fn the_packed_field_pulls_the_same_numbers_the_cpu_renderer_uses() {
        let look = Look {
            spin: 0.4,
            bright: 0.6,
            warp: 0.03,
            scale: 30.0,
            detail: 0.12,
            glow: 0.05,
            ..Look::default()
        };
        let palette = [
            [0.62, 0.16, 0.22],
            [0.12, 0.28, 0.52],
            [0.55, 0.42, 0.12],
            [0.18, 0.40, 0.30],
        ];
        let bytes = pack(&look, palette);
        let floats: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        // The swatches are the same ones the CPU mesh blends.
        let shaded = core::shaded_palette(palette, &look);
        assert_eq!(floats[0..3], shaded[0][..]);
        // The last blob is the last entry of the shared placement.
        let blobs = core::placement(&look);
        assert_eq!(floats[28..32], blobs[3][..]);
        // Parameters, in declaration order.
        assert_eq!(
            floats[32..36],
            [look.warp, look.scale, look.detail, look.glow]
        );
        assert_eq!(floats[36], look.spin);
        assert_eq!(floats[37], look.bright - 0.5);
        assert_eq!(floats[38], core::BAND_FLOOR);
        assert_eq!(floats[39], core::BAND_TOP);
        assert_eq!(floats[40..42], [FIELD[0] as f32, FIELD[1] as f32]);
    }
}
