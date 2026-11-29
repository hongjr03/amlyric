//! Pass 2: Cached cosmic-text OpenType shaping + dynamic glyph atlas + feathered karaoke sweep.
use amlyric_core::{
    Line,
    layout::{HORIZONTAL, Role, Scene, TextContent, TextEngine, TextMetrics},
};
use cosmic_text::{
    Align, Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent,
    Weight, Wrap, fontdb,
};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

const ATLAS_SIZE: u32 = 1024;
const MAX_CACHED_BLOCKS: usize = 128;

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextKey {
    text: String,
    size_q: u32,
    max_w_q: u32,
    scale_q: u32,
    bold: bool,
    hant: bool,
}

struct CachedBlock {
    buffer: Buffer,
    metrics: TextMetrics,
    line_height_px: f32,
    row_count: usize,
}

#[derive(Clone, Copy)]
struct AtlasEntry {
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    is_color: bool,
}

struct Atlas {
    texture: wgpu::Texture,
    entries: HashMap<CacheKey, Option<AtlasEntry>>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
}

impl Atlas {
    fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph-atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            texture,
            entries: HashMap::new(),
            cursor_x: 1,
            cursor_y: 1,
            row_height: 0,
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.cursor_x = 1;
        self.cursor_y = 1;
        self.row_height = 0;
    }

    fn get_or_rasterize(
        &mut self,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        swash: &mut SwashCache,
        key: CacheKey,
    ) -> (Option<AtlasEntry>, bool) {
        if let Some(cached) = self.entries.get(&key) {
            return (*cached, false);
        }
        let Some(image) = swash.get_image(font_system, key).as_ref() else {
            return (None, false);
        };
        let w = image.placement.width;
        let h = image.placement.height;
        if w == 0 || h == 0 || w + 2 > ATLAS_SIZE || h + 2 > ATLAS_SIZE {
            self.entries.insert(key, None);
            return (None, false);
        }
        if self.cursor_x + w + 1 > ATLAS_SIZE {
            self.cursor_x = 1;
            self.cursor_y += self.row_height + 1;
            self.row_height = 0;
        }
        let mut cleared = false;
        if self.cursor_y + h + 1 > ATLAS_SIZE {
            self.clear();
            cleared = true;
        }
        let x = self.cursor_x;
        let y = self.cursor_y;
        self.cursor_x += w + 1;
        self.row_height = self.row_height.max(h);

        let is_color = matches!(image.content, SwashContent::Color);
        let rgba: Vec<u8> = match image.content {
            SwashContent::Mask => image
                .data
                .iter()
                .flat_map(|&a| [255, 255, 255, a])
                .collect(),
            SwashContent::SubpixelMask => image
                .data
                .chunks_exact(3)
                .flat_map(|rgb| {
                    let a = ((u16::from(rgb[0]) + u16::from(rgb[1]) + u16::from(rgb[2])) / 3) as u8;
                    [255, 255, 255, a]
                })
                .collect(),
            SwashContent::Color => image.data.clone(),
        };

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );

        let inv = 1.0 / ATLAS_SIZE as f32;
        let entry = AtlasEntry {
            u0: x as f32 * inv,
            v0: y as f32 * inv,
            u1: (x + w) as f32 * inv,
            v1: (y + h) as f32 * inv,
            left: image.placement.left,
            top: image.placement.top,
            width: w,
            height: h,
            is_color,
        };
        self.entries.insert(key, Some(entry));
        (Some(entry), cleared)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GlyphInstance {
    rect_px: [f32; 4],
    atlas_uv: [f32; 4],
    dim_color: [f32; 4],
    bright_color: [f32; 4],
    wipe: [f32; 4],
}

impl GlyphInstance {
    fn write_bytes(&self, out: &mut Vec<u8>) {
        for vec in [
            self.rect_px,
            self.atlas_uv,
            self.dim_color,
            self.bright_color,
            self.wipe,
        ] {
            for f in vec {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
    }
}

struct ShaperState {
    font_system: FontSystem,
    swash: SwashCache,
    cache: HashMap<TextKey, Arc<CachedBlock>>,
    scale: f32,
}

impl ShaperState {
    fn new() -> Self {
        let mut db = fontdb::Database::new();
        for bytes in [
            include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf").as_slice(),
            include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf").as_slice(),
            include_bytes!("../../../assets/fonts/IBMPlexSansSC-Regular.ttf").as_slice(),
            include_bytes!("../../../assets/fonts/IBMPlexSansSC-SemiBold.ttf").as_slice(),
            include_bytes!("../../../assets/fonts/IBMPlexSansTC-Regular.ttf").as_slice(),
            include_bytes!("../../../assets/fonts/IBMPlexSansTC-SemiBold.ttf").as_slice(),
        ] {
            db.load_font_data(bytes.to_vec());
        }
        db.load_system_fonts();
        Self {
            font_system: FontSystem::new_with_locale_and_db("zh-CN".to_string(), db),
            swash: SwashCache::new(),
            cache: HashMap::new(),
            scale: 1.0,
        }
    }

    fn shape(&mut self, content: &TextContent, scale: f32) -> Arc<CachedBlock> {
        let key = TextKey {
            text: content.text.to_string(),
            size_q: (content.size * 100.0).round() as u32,
            max_w_q: (content.max_width * 100.0).round() as u32,
            scale_q: (scale * 100.0).round() as u32,
            bold: content.bold,
            hant: content.hant,
        };
        if let Some(hit) = self.cache.get(&key) {
            return Arc::clone(hit);
        }
        if self.cache.len() >= MAX_CACHED_BLOCKS {
            self.cache.clear();
        }

        let font_size_px = (content.size * scale).max(1.0);
        let line_height_px = (content.size * 1.4 * scale).max(1.0);
        let max_width_px = (content.max_width * scale).max(1.0);

        let mut buffer = Buffer::new(
            &mut self.font_system,
            Metrics::new(font_size_px, line_height_px),
        );
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(Some(max_width_px), None);

        let weight = if content.bold {
            Weight::SEMIBOLD
        } else {
            Weight::NORMAL
        };
        let cjk_family = if content.hant {
            "IBM Plex Sans TC"
        } else {
            "IBM Plex Sans SC"
        };
        let latin_attrs = Attrs::new()
            .family(Family::Name("IBM Plex Sans"))
            .weight(weight);
        let cjk_attrs = Attrs::new().family(Family::Name(cjk_family)).weight(weight);

        let text = content.text.as_ref();
        let spans = split_script_runs(text, &latin_attrs, &cjk_attrs);
        buffer.set_rich_text(spans, &latin_attrs, Shaping::Advanced, Some(Align::Left));
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut max_w = 0.0_f32;
        let mut rows = 0usize;
        for run in buffer.layout_runs() {
            max_w = max_w.max(run.line_w);
            rows += 1;
        }
        let metrics = TextMetrics {
            width: (max_w / scale).ceil().min(content.max_width),
            lines: rows.max(1),
        };
        let block = Arc::new(CachedBlock {
            buffer,
            metrics,
            line_height_px,
            row_count: rows.max(1),
        });
        self.cache.insert(key, Arc::clone(&block));
        block
    }
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x2E80..=0x2EFF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3100..=0x312F
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFFEF
            | 0x20000..=0x2FA1F
    )
}

fn split_script_runs<'a, 's>(
    text: &'s str,
    latin: &Attrs<'a>,
    cjk: &Attrs<'a>,
) -> Vec<(&'s str, Attrs<'a>)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut current_cjk: Option<bool> = None;
    for (idx, ch) in text.char_indices() {
        let cjk_char = is_cjk(ch);
        match current_cjk {
            Some(flag) if flag != cjk_char => {
                out.push((
                    &text[start..idx],
                    if flag { cjk.clone() } else { latin.clone() },
                ));
                start = idx;
                current_cjk = Some(cjk_char);
            }
            None => current_cjk = Some(cjk_char),
            _ => {}
        }
    }
    if start < text.len() {
        let flag = current_cjk.unwrap_or(false);
        out.push((
            &text[start..],
            if flag { cjk.clone() } else { latin.clone() },
        ));
    }
    if out.is_empty() {
        out.push(("", latin.clone()));
    }
    out
}

pub struct TextPass {
    shaper: RefCell<ShaperState>,
    atlas: Atlas,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_cap: usize,
    instance_count: u32,
    staging: Vec<u8>,
}

impl TextEngine for TextPass {
    fn measure(&self, content: &TextContent) -> TextMetrics {
        let mut shaper = self.shaper.borrow_mut();
        let scale = shaper.scale;
        shaper.shape(content, scale).metrics
    }
}

impl TextPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let atlas = Atlas::new(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glyph-atlas-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("text-screen-uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("text-bind-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(16),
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
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("text-bind-group"),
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
                        &atlas.texture.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("text-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("text.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("text-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("text-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GlyphInstance>() as u64,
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
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 64,
                            shader_location: 4,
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

        let instance_cap = 256;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glyph-instances"),
            size: (instance_cap * std::mem::size_of::<GlyphInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            shaper: RefCell::new(ShaperState::new()),
            atlas,
            pipeline,
            bind_group,
            uniforms,
            instances,
            instance_cap,
            instance_count: 0,
            staging: Vec::with_capacity(instance_cap * 80),
        }
    }

    pub fn set_scale(&self, scale: f32) {
        self.shaper.borrow_mut().scale = scale.max(0.5);
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: [u32; 2],
        scale: f32,
        scene: &Scene,
        ms: i64,
    ) {
        let mut screen = [0u8; 16];
        screen[0..4].copy_from_slice(&(viewport[0] as f32).to_le_bytes());
        screen[4..8].copy_from_slice(&(viewport[1] as f32).to_le_bytes());
        queue.write_buffer(&self.uniforms, 0, &screen);

        let mut count = 0usize;
        let feather = 10.0 * scale;
        let mut shaper = self.shaper.borrow_mut();
        let shaper = &mut *shaper;

        for attempt in 0..2 {
            self.staging.clear();
            count = 0;
            let mut cleared = false;
            'surfaces: for surface in &scene.surfaces {
                if surface.opacity <= 0.002 {
                    continue;
                }
                let Some(content) = &surface.content else {
                    continue;
                };
                let block = shaper.shape(content, scale);
                let top_y = surface.rect.center().y * scale
                    - (block.row_count as f32 * block.line_height_px) * 0.5;
                let (dim_rgb, bright_rgb) = surface_colors(
                    surface.role,
                    surface.tint,
                    surface.voice.is_none(),
                    content.bold,
                );
                let run_wipes = compute_row_wipes(&block.buffer, surface.line.as_deref(), ms);

                for (row_idx, run) in block.buffer.layout_runs().enumerate() {
                    let run_x = if content.right {
                        surface.rect.right() * scale - HORIZONTAL * scale - run.line_w
                    } else {
                        surface.rect.left() * scale + HORIZONTAL * scale
                    };
                    let wipe_x = match run_wipes.get(row_idx).copied().unwrap_or(RowWipe::Unsung) {
                        RowWipe::Unsung => -1e6,
                        RowWipe::Sung => 1e6,
                        RowWipe::At(offset) => run_x + offset,
                    };

                    for glyph in run.glyphs {
                        let phys = glyph.physical((run_x, top_y + run.line_y), 1.0);
                        let (entry, did_clear) = self.atlas.get_or_rasterize(
                            queue,
                            &mut shaper.font_system,
                            &mut shaper.swash,
                            phys.cache_key,
                        );
                        if did_clear && attempt == 0 {
                            cleared = true;
                            break 'surfaces;
                        }
                        if let Some(entry) = entry {
                            let gx = phys.x as f32 + entry.left as f32;
                            let gy = phys.y as f32 - entry.top as f32;
                            let inst = GlyphInstance {
                                rect_px: [gx, gy, entry.width as f32, entry.height as f32],
                                atlas_uv: [entry.u0, entry.v0, entry.u1, entry.v1],
                                dim_color: [dim_rgb[0], dim_rgb[1], dim_rgb[2], surface.opacity],
                                bright_color: [
                                    bright_rgb[0],
                                    bright_rgb[1],
                                    bright_rgb[2],
                                    if entry.is_color { 1.0 } else { 0.0 },
                                ],
                                wipe: [wipe_x, feather, 0.0, 0.0],
                            };
                            inst.write_bytes(&mut self.staging);
                            count += 1;
                        }
                    }
                }
            }
            if !cleared {
                break;
            }
        }

        if count > self.instance_cap {
            self.instance_cap = count.next_power_of_two();
            self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("glyph-instances"),
                size: (self.instance_cap * std::mem::size_of::<GlyphInstance>()) as u64,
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

fn surface_colors(role: Role, tint: [f32; 3], is_status: bool, bold: bool) -> ([f32; 3], [f32; 3]) {
    if is_status {
        let c = if bold {
            [0.88, 0.90, 0.93]
        } else {
            [0.76, 0.79, 0.82]
        };
        return (c, c);
    }
    match role {
        Role::Lead => (
            [0.58, 0.60, 0.63],
            [
                0.98 * 0.85 + tint[0] * 0.15,
                0.98 * 0.85 + tint[1] * 0.15,
                0.98 * 0.85 + tint[2] * 0.15,
            ],
        ),
        Role::Backing => ([0.50, 0.53, 0.57], [0.86, 0.88, 0.91]),
        Role::Translation => {
            let c = [0.72, 0.75, 0.78];
            (c, c)
        }
    }
}

#[derive(Clone, Copy)]
enum RowWipe {
    Unsung,
    Sung,
    At(f32),
}

fn compute_row_wipes(buffer: &Buffer, line: Option<&Line>, ms: i64) -> Vec<RowWipe> {
    let Some(line) = line else {
        return vec![RowWipe::Unsung; buffer.layout_runs().count()];
    };
    let (byte_start, byte_end, progress) = line.highlight_at(ms);

    if byte_end <= byte_start {
        return buffer
            .layout_runs()
            .map(|run| {
                if byte_start == 0 {
                    return RowWipe::Unsung;
                }
                if byte_start >= line.text.len() {
                    return RowWipe::Sung;
                }
                let mut has_sung = false;
                let mut has_unsung = false;
                let mut sung_end = 0.0_f32;
                for g in run.glyphs {
                    if g.end <= byte_start {
                        has_sung = true;
                        sung_end = sung_end.max(g.x + g.w);
                    } else {
                        has_unsung = true;
                    }
                }
                match (has_sung, has_unsung) {
                    (false, _) => RowWipe::Unsung,
                    (true, false) => RowWipe::Sung,
                    (true, true) => RowWipe::At(sung_end),
                }
            })
            .collect();
    }

    struct RowSpan {
        has_pre: bool,
        has_post: bool,
        active_start: f32,
        active_w: f32,
    }
    let mut rows = Vec::new();
    let mut total_w = 0.0_f32;
    for run in buffer.layout_runs() {
        let mut has_pre = false;
        let mut has_post = false;
        let mut active_start = f32::INFINITY;
        let mut active_end = 0.0_f32;
        for g in run.glyphs {
            if g.end <= byte_start {
                has_pre = true;
            }
            if g.end > byte_end {
                has_post = true;
            }
            let ov_s = g.start.max(byte_start);
            let ov_e = g.end.min(byte_end);
            if ov_e > ov_s {
                let len = (g.end - g.start).max(1) as f32;
                let f0 = (ov_s - g.start) as f32 / len;
                let f1 = (ov_e - g.start) as f32 / len;
                active_start = active_start.min(g.x + g.w * f0);
                active_end = active_end.max(g.x + g.w * f1);
            }
        }
        let active_w = if active_end > active_start {
            active_end - active_start
        } else {
            0.0
        };
        total_w += active_w;
        rows.push(RowSpan {
            has_pre,
            has_post,
            active_start,
            active_w,
        });
    }

    let mut remaining = total_w * progress;
    rows.into_iter()
        .map(|r| {
            if r.active_w > 0.0 {
                let take = remaining.min(r.active_w);
                remaining -= take;
                if take <= 0.0 {
                    if r.has_pre {
                        RowWipe::At(r.active_start)
                    } else {
                        RowWipe::Unsung
                    }
                } else if take >= r.active_w - 0.01 && !r.has_post {
                    RowWipe::Sung
                } else {
                    RowWipe::At(r.active_start + take)
                }
            } else if r.has_pre && !r.has_post {
                RowWipe::Sung
            } else {
                RowWipe::Unsung
            }
        })
        .collect()
}
