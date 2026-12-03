//! Pass 2: Lazy font-mapped cosmic-text shaping + dynamic D3D11 glyph atlas + feathered karaoke sweep.
use super::{create_dynamic_buffer, create_linear_clamp_sampler, create_rgba_texture, upload_dynamic};
use amlyric_core::{
    Line,
    layout::{HORIZONTAL, Role, Scene, TextContent, TextEngine, TextMetrics},
};
use cosmic_text::{
    Align, Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent,
    Weight, Wrap, fontdb,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use windows::{
    Win32::Graphics::{
        Direct3D11::{
            D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_VERTEX_BUFFER, D3D11_BOX,
            D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_INSTANCE_DATA, ID3D11Buffer,
            ID3D11ClassLinkage, ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout,
            ID3D11PixelShader, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
            ID3D11VertexShader,
        },
        Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT,
    },
    core::s,
};

const ATLAS_SIZE: u32 = 1024;
const MAX_CACHED_BLOCKS: usize = 128;

const TEXT_VS_CSO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/text_vs.cso"));
const TEXT_PS_CSO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/text_ps.cso"));

fn has_base_fonts(dir: &Path) -> bool {
    dir.join("IBMPlexSans-Regular.ttf").is_file() && dir.join("IBMPlexSans-SemiBold.ttf").is_file()
}

pub(crate) fn find_font_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join("fonts"));
        candidates.push(exe_dir.join("assets").join("fonts"));
        for ancestor in exe_dir.ancestors().skip(1).take(4) {
            candidates.push(ancestor.join("assets").join("fonts"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets").join("fonts"));
        candidates.push(cwd.join("fonts"));
    }
    candidates.push(crate::paths::data_dir().join("fonts"));
    candidates.into_iter().find(|dir| has_base_fonts(dir))
}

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
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    entries: HashMap<CacheKey, Option<AtlasEntry>>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
}

impl Atlas {
    fn new(device: &ID3D11Device) -> Result<Self, String> {
        let (texture, srv) = create_rgba_texture(device, ATLAS_SIZE, ATLAS_SIZE, None)?;
        Ok(Self {
            texture,
            srv,
            entries: HashMap::new(),
            cursor_x: 1,
            cursor_y: 1,
            row_height: 0,
        })
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.cursor_x = 1;
        self.cursor_y = 1;
        self.row_height = 0;
    }

    fn get_or_rasterize(
        &mut self,
        context: &ID3D11DeviceContext,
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

        let dst_box = D3D11_BOX {
            left: x,
            top: y,
            front: 0,
            right: x + w,
            bottom: y + h,
            back: 1,
        };
        unsafe {
            context.UpdateSubresource(
                &self.texture,
                0,
                Some(&dst_box),
                rgba.as_ptr().cast(),
                w * 4,
                0,
            );
        }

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
    font_dir: Option<PathBuf>,
    loaded_sc: bool,
    loaded_tc: bool,
    loaded_system: bool,
}

impl ShaperState {
    fn load_pair(db: &mut fontdb::Database, dir: &Path, regular: &str, semibold: &str) -> bool {
        db.load_font_file(dir.join(regular)).is_ok()
            && db.load_font_file(dir.join(semibold)).is_ok()
    }

    fn new() -> Self {
        let mut db = fontdb::Database::new();
        let font_dir = find_font_dir();
        let base_loaded = font_dir.as_ref().is_some_and(|dir| {
            Self::load_pair(
                &mut db,
                dir,
                "IBMPlexSans-Regular.ttf",
                "IBMPlexSans-SemiBold.ttf",
            )
        });
        let loaded_system = if base_loaded {
            false
        } else {
            db.load_system_fonts();
            true
        };
        Self {
            font_system: FontSystem::new_with_locale_and_db("zh-CN".to_string(), db),
            swash: SwashCache::new(),
            cache: HashMap::new(),
            scale: 1.0,
            font_dir,
            loaded_sc: false,
            loaded_tc: false,
            loaded_system,
        }
    }

    fn ensure_system_fonts(&mut self) {
        if !self.loaded_system {
            self.font_system.db_mut().load_system_fonts();
            self.loaded_system = true;
        }
    }

    fn ensure_cjk(&mut self, hant: bool) {
        if hant {
            if self.loaded_tc {
                return;
            }
            self.loaded_tc = true;
            let loaded = self.font_dir.as_ref().is_some_and(|dir| {
                Self::load_pair(
                    self.font_system.db_mut(),
                    dir,
                    "IBMPlexSansTC-Regular.ttf",
                    "IBMPlexSansTC-SemiBold.ttf",
                )
            });
            if !loaded {
                self.ensure_system_fonts();
            }
        } else {
            if self.loaded_sc {
                return;
            }
            self.loaded_sc = true;
            let loaded = self.font_dir.as_ref().is_some_and(|dir| {
                Self::load_pair(
                    self.font_system.db_mut(),
                    dir,
                    "IBMPlexSansSC-Regular.ttf",
                    "IBMPlexSansSC-SemiBold.ttf",
                )
            });
            if !loaded {
                self.ensure_system_fonts();
            }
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

        if content.text.chars().any(is_cjk) {
            self.ensure_cjk(content.hant);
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
        let shape_runs = |font_system: &mut FontSystem, buf: &mut Buffer| {
            let spans = split_script_runs(text, &latin_attrs, &cjk_attrs);
            buf.set_rich_text(spans, &latin_attrs, Shaping::Advanced, Some(Align::Left));
            buf.shape_until_scroll(font_system, false);
        };
        shape_runs(&mut self.font_system, &mut buffer);

        if !self.loaded_system
            && buffer
                .layout_runs()
                .any(|run| run.glyphs.iter().any(|g| g.glyph_id == 0))
        {
            self.ensure_system_fonts();
            shape_runs(&mut self.font_system, &mut buffer);
        }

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
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    sampler: ID3D11SamplerState,
    uniforms: ID3D11Buffer,
    instances: ID3D11Buffer,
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
    pub fn new(device: &ID3D11Device) -> Result<Self, String> {
        let atlas = Atlas::new(device)?;
        let sampler = create_linear_clamp_sampler(device)?;
        let uniforms = create_dynamic_buffer(device, 32, D3D11_BIND_CONSTANT_BUFFER.0 as u32)?;

        let mut vs = None;
        unsafe {
            device
                .CreateVertexShader(TEXT_VS_CSO, None::<&ID3D11ClassLinkage>, Some(&mut vs))
                .map_err(|e| format!("text vs: {e}"))?;
        }
        let vs = vs.ok_or("missing text vs")?;

        let mut ps = None;
        unsafe {
            device
                .CreatePixelShader(TEXT_PS_CSO, None::<&ID3D11ClassLinkage>, Some(&mut ps))
                .map_err(|e| format!("text ps: {e}"))?;
        }
        let ps = ps.ok_or("missing text ps")?;

        let layout_desc = [0u32, 1, 2, 3, 4].map(|slot| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: s!("TEXCOORD"),
            SemanticIndex: slot,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            InputSlot: 0,
            AlignedByteOffset: slot * 16,
            InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
            InstanceDataStepRate: 1,
        });
        let mut input_layout = None;
        unsafe {
            device
                .CreateInputLayout(&layout_desc, TEXT_VS_CSO, Some(&mut input_layout))
                .map_err(|e| format!("text input layout: {e}"))?;
        }
        let input_layout = input_layout.ok_or("missing text input layout")?;

        let instance_cap = 256;
        let instances = create_dynamic_buffer(
            device,
            (instance_cap * std::mem::size_of::<GlyphInstance>()) as u32,
            D3D11_BIND_VERTEX_BUFFER.0 as u32,
        )?;

        Ok(Self {
            shaper: RefCell::new(ShaperState::new()),
            atlas,
            vs,
            ps,
            input_layout,
            sampler,
            uniforms,
            instances,
            instance_cap,
            instance_count: 0,
            staging: Vec::with_capacity(instance_cap * std::mem::size_of::<GlyphInstance>()),
        })
    }

    pub fn set_scale(&self, scale: f32) {
        self.shaper.borrow_mut().scale = scale.max(0.5);
    }

    pub fn prepare(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        viewport: [u32; 2],
        origin: [f32; 2],
        scale: f32,
        scene: &Scene,
        ms: i64,
    ) {
        let mut screen = [0u8; 32];
        for (i, f) in [
            viewport[0] as f32,
            viewport[1] as f32,
            0.0,
            0.0,
            origin[0],
            origin[1],
            0.0,
            0.0,
        ]
        .iter()
        .enumerate()
        {
            screen[i * 4..(i + 1) * 4].copy_from_slice(&f.to_le_bytes());
        }
        upload_dynamic(context, &self.uniforms, &screen);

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
                            context,
                            &mut shaper.font_system,
                            &mut shaper.swash,
                            phys.cache_key,
                        );
                        if did_clear && attempt == 0 {
                            // Keep CPU rasterized cache bounded to the active atlas generation.
                            shaper.swash = SwashCache::new();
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
            let next_cap = count.next_power_of_two();
            if let Ok(buf) = create_dynamic_buffer(
                device,
                (next_cap * std::mem::size_of::<GlyphInstance>()) as u32,
                D3D11_BIND_VERTEX_BUFFER.0 as u32,
            ) {
                self.instance_cap = next_cap;
                self.instances = buf;
            }
        }
        if !self.staging.is_empty() && count <= self.instance_cap {
            upload_dynamic(context, &self.instances, &self.staging);
            self.instance_count = count as u32;
        } else {
            self.instance_count = 0;
        }
    }

    pub fn draw(&self, context: &ID3D11DeviceContext) {
        if self.instance_count == 0 {
            return;
        }
        let stride = std::mem::size_of::<GlyphInstance>() as u32;
        let offset = 0u32;
        let vbs = [Some(self.instances.clone())];
        let cbs = [Some(self.uniforms.clone())];
        let samplers = [Some(self.sampler.clone())];
        let srvs = [Some(self.atlas.srv.clone())];
        unsafe {
            context.IASetInputLayout(&self.input_layout);
            context.IASetVertexBuffers(0, 1, Some(vbs.as_ptr()), Some(&stride), Some(&offset));
            context.VSSetShader(&self.vs, None);
            context.PSSetShader(&self.ps, None);
            context.VSSetConstantBuffers(0, Some(&cbs));
            context.PSSetSamplers(0, Some(&samplers));
            context.PSSetShaderResources(0, Some(&srvs));
            context.DrawInstanced(6, self.instance_count, 0, 0);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_font_dir_resolves_workspace_assets() {
        let dir = find_font_dir().expect("workspace assets/fonts directory should resolve");
        assert!(has_base_fonts(&dir));
    }

    #[test]
    fn shaper_loads_cjk_and_system_fonts_lazily() {
        let mut shaper = ShaperState::new();
        assert!(!shaper.loaded_sc);
        assert!(!shaper.loaded_tc);
        assert!(!shaper.loaded_system);

        let latin = TextContent {
            text: Arc::from("Hello world"),
            size: 29.0,
            max_width: 400.0,
            bold: true,
            hant: false,
            right: false,
        };
        shaper.shape(&latin, 1.0);
        assert!(!shaper.loaded_sc);
        assert!(!shaper.loaded_tc);
        assert!(!shaper.loaded_system);

        let sc = TextContent {
            text: Arc::from("你好世界"),
            size: 29.0,
            max_width: 400.0,
            bold: true,
            hant: false,
            right: false,
        };
        shaper.shape(&sc, 1.0);
        assert!(shaper.loaded_sc);
        assert!(!shaper.loaded_tc);
        assert!(!shaper.loaded_system);

        let tc = TextContent {
            text: Arc::from("繁體中文"),
            size: 29.0,
            max_width: 400.0,
            bold: true,
            hant: true,
            right: false,
        };
        shaper.shape(&tc, 1.0);
        assert!(shaper.loaded_sc);
        assert!(shaper.loaded_tc);
        assert!(!shaper.loaded_system);

        let ko = TextContent {
            text: Arc::from("안녕 🎵"),
            size: 29.0,
            max_width: 400.0,
            bold: true,
            hant: false,
            right: false,
        };
        shaper.shape(&ko, 1.0);
        assert!(shaper.loaded_system);
    }
}
