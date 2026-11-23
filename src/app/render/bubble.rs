//! Pass 1: Instanced SDF rounded glass bubbles + beat-reactive blurred cover flow.
use amlyric_core::{
    aurora::{AuroraUniforms, BLUR_SIDE, neutral_blur},
    geom::{Point, Rect, Vec2},
    layout::{RADIUS, Role, Scene},
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BubbleInstance {
    pub rect_px: [f32; 4],
    pub uv_rect: [f32; 4],
    pub tint_opacity: [f32; 4],
    pub flags: [f32; 4],
}

impl BubbleInstance {
    fn write_bytes(&self, out: &mut Vec<u8>) {
        for vec in [self.rect_px, self.uv_rect, self.tint_opacity, self.flags] {
            for f in vec {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
    }
}

pub struct BubblePass {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_cap: usize,
    instance_count: u32,
    staging: Vec<u8>,
    curr_blur_tex: wgpu::Texture,
    prev_blur_tex: wgpu::Texture,
    cover_tex: wgpu::Texture,
    has_cover: bool,
}

impl BubblePass {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let make_tex = |label: &str, initial: &[u8]| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: BLUR_SIDE as u32,
                    height: BLUR_SIDE as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                initial,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(BLUR_SIDE as u32 * 4),
                    rows_per_image: Some(BLUR_SIDE as u32),
                },
                wgpu::Extent3d {
                    width: BLUR_SIDE as u32,
                    height: BLUR_SIDE as u32,
                    depth_or_array_layers: 1,
                },
            );
            tex
        };

        let neutral = neutral_blur();
        let curr_blur_tex = make_tex("aurora-curr-blur", &neutral);
        let prev_blur_tex = make_tex("aurora-prev-blur", &neutral);
        let cover_tex = make_tex("cover-rgba", &neutral);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aurora-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aurora-uniforms"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bubble-bind-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(80),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bubble-bind-group"),
            layout: &bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &curr_blur_tex.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &prev_blur_tex.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        &cover_tex.create_view(&Default::default()),
                    ),
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bubble-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("bubble.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bubble-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bubble-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<BubbleInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 16,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 32,
                            shader_location: 2,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 48,
                            shader_location: 3,
                        },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
        });

        let instance_cap = 32;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bubble-instances"),
            size: (instance_cap * std::mem::size_of::<BubbleInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bind_group,
            uniforms,
            instances,
            instance_cap,
            instance_count: 0,
            staging: Vec::with_capacity(instance_cap * 64),
            curr_blur_tex,
            prev_blur_tex,
            cover_tex,
            has_cover: false,
        }
    }

    pub fn upload_textures(
        &mut self,
        queue: &wgpu::Queue,
        cover_rgba: Option<&[u8]>,
        blur_curr: &[u8],
        blur_prev: Option<&[u8]>,
    ) {
        let write = |tex: &wgpu::Texture, bytes: &[u8]| {
            if bytes.len() == BLUR_SIDE * BLUR_SIDE * 4 {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    bytes,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(BLUR_SIDE as u32 * 4),
                        rows_per_image: Some(BLUR_SIDE as u32),
                    },
                    wgpu::Extent3d {
                        width: BLUR_SIDE as u32,
                        height: BLUR_SIDE as u32,
                        depth_or_array_layers: 1,
                    },
                );
            }
        };
        write(&self.curr_blur_tex, blur_curr);
        if let Some(prev) = blur_prev {
            write(&self.prev_blur_tex, prev);
        }
        if let Some(cover) = cover_rgba {
            write(&self.cover_tex, cover);
            self.has_cover = true;
        } else {
            self.has_cover = false;
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: [u32; 2],
        scale: f32,
        aurora: &AuroraUniforms,
        scene: &Scene,
    ) {
        let mut uniform_bytes = [0u8; 80];
        let screen = [viewport[0] as f32, viewport[1] as f32, scale, 0.0];
        for (i, f) in screen.iter().enumerate() {
            uniform_bytes[i * 4..(i + 1) * 4].copy_from_slice(&f.to_le_bytes());
        }
        uniform_bytes[16..80].copy_from_slice(&aurora.to_bytes());
        queue.write_buffer(&self.uniforms, 0, &uniform_bytes);

        let field = Rect::from_center_size(scene.cover.min, Vec2::new(1200.0, 1000.0));
        let radius_px = RADIUS * scale;
        self.staging.clear();
        let mut count = 0usize;

        // Draw cover tile first so its soft ambient halo glows behind lyric bubbles.
        let cover_inst = BubbleInstance {
            rect_px: [
                scene.cover.left() * scale,
                scene.cover.top() * scale,
                scene.cover.width() * scale,
                scene.cover.height() * scale,
            ],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            tint_opacity: [1.0, 1.0, 1.0, 1.0],
            flags: [radius_px, 1.0, 0.0, if self.has_cover { 1.0 } else { 0.0 }],
        };
        cover_inst.write_bytes(&mut self.staging);
        count += 1;

        for surface in &scene.surfaces {
            if surface.opacity <= 0.002 {
                continue;
            }
            let mesh_scale = surface.mesh.max(0.5);
            let center = surface.rect.center();
            let min = Point::new(
                center.x + (surface.rect.left() - center.x) * mesh_scale,
                center.y + (surface.rect.top() - center.y) * mesh_scale,
            );
            let max = Point::new(
                center.x + (surface.rect.right() - center.x) * mesh_scale,
                center.y + (surface.rect.bottom() - center.y) * mesh_scale,
            );
            let cover_side = if scene.cover.center().x > center.x {
                1.0
            } else {
                0.0
            };
            let inst = BubbleInstance {
                rect_px: [
                    surface.rect.left() * scale,
                    surface.rect.top() * scale,
                    surface.rect.width() * scale,
                    surface.rect.height() * scale,
                ],
                uv_rect: [
                    (min.x - field.left()) / field.width(),
                    (min.y - field.top()) / field.height(),
                    (max.x - field.left()) / field.width(),
                    (max.y - field.top()) / field.height(),
                ],
                tint_opacity: [
                    surface.tint[0],
                    surface.tint[1],
                    surface.tint[2],
                    surface.opacity,
                ],
                flags: [
                    radius_px,
                    0.0,
                    if surface.role != Role::Lead { 1.0 } else { 0.0 },
                    cover_side,
                ],
            };
            inst.write_bytes(&mut self.staging);
            count += 1;
        }

        if count > self.instance_cap {
            self.instance_cap = count.next_power_of_two();
            self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bubble-instances"),
                size: (self.instance_cap * std::mem::size_of::<BubbleInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !self.staging.is_empty() {
            queue.write_buffer(&self.instances, 0, &self.staging);
        }
        self.instance_count = count as u32;
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.instance_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, 0..self.instance_count);
    }
}
