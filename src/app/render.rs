//! Native Windows D3D11 + DirectComposition compact visual renderer (Pass 1 bubbles + Pass 2 text).
mod bubble;
pub mod text;

use super::state::TextureUpload;
use amlyric_core::{aurora::AuroraUniforms, layout::Scene};
use bubble::BubblePass;
use text::TextPass;
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::{
                D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_0,
                D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
                D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            },
            Direct3D11::{
                D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA,
                D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC,
                D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_FILL_SOLID,
                D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
                D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC,
                D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP,
                D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
                D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer, ID3D11Device,
                ID3D11DeviceContext, ID3D11RasterizerState, ID3D11RenderTargetView,
                ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
            },
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
                IDCompositionVisual,
            },
            Dxgi::{
                Common::{
                    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
                },
                CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
                DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
                DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter,
                IDXGIAdapter1, IDXGIDevice, IDXGIFactory2, IDXGIFactory6, IDXGISwapChain1,
            },
        },
    },
    core::Interface as _,
};

const MIN_SWAP_DIM: u32 = 256;
const SWAP_BUCKET: u32 = 64;
const SHRINK_HYSTERESIS_PX: u32 = 160;
const SHRINK_DELAY_FRAMES: u32 = 120;

pub(super) fn create_dynamic_buffer(
    device: &ID3D11Device,
    byte_width: u32,
    bind_flags: u32,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width.max(16),
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: bind_flags,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buf = None;
    unsafe {
        device
            .CreateBuffer(&desc, None, Some(&mut buf))
            .map_err(|e| format!("create buffer: {e}"))?;
    }
    buf.ok_or_else(|| "missing d3d11 buffer".to_string())
}

pub(super) fn upload_dynamic(context: &ID3D11DeviceContext, buf: &ID3D11Buffer, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    if unsafe { context.Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }.is_ok() {
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.pData.cast(), bytes.len());
            context.Unmap(buf, 0);
        }
    }
}

pub(super) fn create_linear_clamp_sampler(
    device: &ID3D11Device,
) -> Result<ID3D11SamplerState, String> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MipLODBias: 0.0,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: f32::MAX,
    };
    let mut sampler = None;
    unsafe {
        device
            .CreateSamplerState(&desc, Some(&mut sampler))
            .map_err(|e| format!("create sampler: {e}"))?;
    }
    sampler.ok_or_else(|| "missing d3d11 sampler".to_string())
}

pub(super) fn create_rgba_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    initial: Option<&[u8]>,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView), String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let sub = initial.map(|bytes| D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    });
    let mut tex = None;
    unsafe {
        device
            .CreateTexture2D(&desc, sub.as_ref().map(|s| s as *const _), Some(&mut tex))
            .map_err(|e| format!("create texture: {e}"))?;
    }
    let tex = tex.ok_or_else(|| "missing d3d11 texture".to_string())?;
    let mut srv = None;
    unsafe {
        device
            .CreateShaderResourceView(&tex, None, Some(&mut srv))
            .map_err(|e| format!("create srv: {e}"))?;
    }
    let srv = srv.ok_or_else(|| "missing d3d11 srv".to_string())?;
    Ok((tex, srv))
}

pub fn compute_scene_bounds(scene: &Scene, scale: f32, desktop: [u32; 2]) -> (i32, i32, u32, u32) {
    let dw = desktop[0].max(1) as i32;
    let dh = desktop[1].max(1) as i32;
    let cover_pad = (amlyric_core::design::COVER_GLOW_PAD + 2.0) * scale;
    let surf_pad = 4.0 * scale;

    let mut min_x = scene.cover.left() * scale - cover_pad;
    let mut min_y = scene.cover.top() * scale - cover_pad;
    let mut max_x = scene.cover.right() * scale + cover_pad;
    let mut max_y = scene.cover.bottom() * scale + cover_pad;

    for surface in &scene.surfaces {
        if surface.opacity <= 0.002 {
            continue;
        }
        min_x = min_x.min(surface.rect.left() * scale - surf_pad);
        min_y = min_y.min(surface.rect.top() * scale - surf_pad);
        max_x = max_x.max(surface.rect.right() * scale + surf_pad);
        max_y = max_y.max(surface.rect.bottom() * scale + surf_pad);
    }

    let ox = (min_x.floor() as i32).clamp(0, dw - 1);
    let oy = (min_y.floor() as i32).clamp(0, dh - 1);
    let rx = (max_x.ceil() as i32).clamp(ox + 1, dw);
    let by = (max_y.ceil() as i32).clamp(oy + 1, dh);
    (ox, oy, (rx - ox) as u32, (by - oy) as u32)
}

pub fn quantize_swap_dim(req: u32, max_dim: u32) -> u32 {
    let cap = max_dim.max(1);
    let min_dim = MIN_SWAP_DIM.min(cap);
    let target = req.max(min_dim);
    let bucket = target.div_ceil(SWAP_BUCKET) * SWAP_BUCKET;
    bucket.min(cap)
}

pub fn clamp_visual_origin(ox: i32, oy: i32, swap: [u32; 2], desktop: [u32; 2]) -> [i32; 2] {
    let max_x = desktop[0].saturating_sub(swap[0]) as i32;
    let max_y = desktop[1].saturating_sub(swap[1]) as i32;
    [ox.clamp(0, max_x), oy.clamp(0, max_y)]
}

fn create_rtv(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain1,
) -> Result<ID3D11RenderTargetView, String> {
    let back_buffer: ID3D11Texture2D = unsafe {
        swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("swapchain backbuffer: {e}"))?
    };
    let mut rtv = None;
    unsafe {
        device
            .CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))
            .map_err(|e| format!("create rtv: {e}"))?;
    }
    rtv.ok_or_else(|| "missing d3d11 rtv".to_string())
}

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    rtv: Option<ID3D11RenderTargetView>,
    blend_state: ID3D11BlendState,
    rasterizer: ID3D11RasterizerState,
    dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    desktop_size: [u32; 2],
    swap_size: [u32; 2],
    visual_origin: [i32; 2],
    shrink_frames: u32,
    needs_commit: bool,
    bubbles: BubblePass,
    pub text: TextPass,
}

impl Renderer {
    pub fn new(hwnd: isize, desktop_width: u32, desktop_height: u32) -> Result<Self, String> {
        let factory: IDXGIFactory2 = unsafe {
            CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))
                .map_err(|e| format!("dxgi factory: {e}"))?
        };
        let low_power_adapter: Option<IDXGIAdapter> = factory
            .cast::<IDXGIFactory6>()
            .ok()
            .and_then(|f6| unsafe {
                f6.EnumAdapterByGpuPreference::<IDXGIAdapter1>(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
                    .ok()
            })
            .and_then(|a| a.cast::<IDXGIAdapter>().ok());

        let levels = [
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        let mut device = None;
        let mut context = None;
        let driver = if low_power_adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_HARDWARE
        };
        unsafe {
            D3D11CreateDevice(
                low_power_adapter.as_ref(),
                driver,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| format!("d3d11 device: {e}"))?;
        }
        let device = device.ok_or_else(|| "missing d3d11 device".to_string())?;
        let context = context.ok_or_else(|| "missing d3d11 context".to_string())?;

        let blend_desc = D3D11_BLEND_DESC {
            AlphaToCoverageEnable: false.into(),
            IndependentBlendEnable: false.into(),
            RenderTarget: [
                D3D11_RENDER_TARGET_BLEND_DESC {
                    BlendEnable: true.into(),
                    SrcBlend: D3D11_BLEND_ONE,
                    DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                    BlendOp: D3D11_BLEND_OP_ADD,
                    SrcBlendAlpha: D3D11_BLEND_ONE,
                    DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                    BlendOpAlpha: D3D11_BLEND_OP_ADD,
                    RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
                },
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ],
        };
        let mut blend_state = None;
        unsafe {
            device
                .CreateBlendState(&blend_desc, Some(&mut blend_state))
                .map_err(|e| format!("blend state: {e}"))?;
        }
        let blend_state = blend_state.ok_or_else(|| "missing blend state".to_string())?;

        let rast_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let mut rasterizer = None;
        unsafe {
            device
                .CreateRasterizerState(&rast_desc, Some(&mut rasterizer))
                .map_err(|e| format!("rasterizer state: {e}"))?;
        }
        let rasterizer = rasterizer.ok_or_else(|| "missing rasterizer state".to_string())?;

        let desktop_size = [desktop_width.max(1), desktop_height.max(1)];
        let swap_size = [
            MIN_SWAP_DIM.min(desktop_size[0]),
            MIN_SWAP_DIM.min(desktop_size[1]),
        ];

        let dxgi_device: IDXGIDevice = device.cast().map_err(|e| format!("dxgi device: {e}"))?;
        let dcomp: IDCompositionDevice = unsafe {
            DCompositionCreateDevice(&dxgi_device).map_err(|e| format!("dcomp device: {e}"))?
        };
        let target = unsafe {
            dcomp
                .CreateTargetForHwnd(HWND(hwnd as *mut _), true)
                .map_err(|e| format!("dcomp target: {e}"))?
        };
        let visual = unsafe {
            dcomp
                .CreateVisual()
                .map_err(|e| format!("dcomp visual: {e}"))?
        };

        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: swap_size[0],
            Height: swap_size[1],
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap_chain = unsafe {
            factory
                .CreateSwapChainForComposition(&device, &sc_desc, None)
                .map_err(|e| format!("composition swapchain: {e}"))?
        };
        unsafe {
            visual
                .SetContent(&swap_chain)
                .map_err(|e| format!("visual SetContent: {e}"))?;
            target
                .SetRoot(&visual)
                .map_err(|e| format!("target SetRoot: {e}"))?;
            dcomp
                .Commit()
                .map_err(|e| format!("dcomp initial Commit: {e}"))?;
        }

        let rtv = create_rtv(&device, &swap_chain)?;
        let bubbles = BubblePass::new(&device)?;
        let text = TextPass::new(&device)?;

        Ok(Self {
            device,
            context,
            swap_chain,
            rtv: Some(rtv),
            blend_state,
            rasterizer,
            dcomp,
            _target: target,
            visual,
            desktop_size,
            swap_size,
            visual_origin: [0, 0],
            shrink_frames: 0,
            needs_commit: true,
            bubbles,
            text,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.desktop_size = [width.max(1), height.max(1)];
    }

    fn resize_swap_chain(&mut self, new_w: u32, new_h: u32) {
        if self.swap_size == [new_w, new_h] {
            return;
        }
        unsafe {
            self.context.OMSetRenderTargets(None, None);
        }
        self.rtv = None;
        if unsafe {
            self.swap_chain.ResizeBuffers(
                2,
                new_w,
                new_h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            )
        }
        .is_ok()
        {
            self.swap_size = [new_w, new_h];
            self.needs_commit = true;
        }
        if let Ok(rtv) = create_rtv(&self.device, &self.swap_chain) {
            self.rtv = Some(rtv);
        }
    }

    pub fn upload(&mut self, upload: &TextureUpload) {
        self.bubbles.upload_textures(
            &self.context,
            upload.cover_rgba.as_deref(),
            &upload.blur_curr,
            upload.blur_prev.as_deref(),
        );
    }

    pub fn render(&mut self, scale: f32, aurora: &AuroraUniforms, scene: &Scene, ms: i64) {
        let (ox, oy, req_w, req_h) = compute_scene_bounds(scene, scale, self.desktop_size);

        let needs_grow = req_w > self.swap_size[0] || req_h > self.swap_size[1];
        let exceeds_desktop =
            self.swap_size[0] > self.desktop_size[0] || self.swap_size[1] > self.desktop_size[1];
        let want_shrink = !needs_grow
            && (req_w + SHRINK_HYSTERESIS_PX < self.swap_size[0]
                || req_h + SHRINK_HYSTERESIS_PX < self.swap_size[1]);

        if needs_grow || exceeds_desktop {
            self.shrink_frames = 0;
            let next_w = quantize_swap_dim(req_w, self.desktop_size[0]);
            let next_h = quantize_swap_dim(req_h, self.desktop_size[1]);
            self.resize_swap_chain(next_w, next_h);
        } else if want_shrink {
            self.shrink_frames += 1;
            if self.shrink_frames >= SHRINK_DELAY_FRAMES {
                self.shrink_frames = 0;
                let next_w = quantize_swap_dim(req_w, self.desktop_size[0]);
                let next_h = quantize_swap_dim(req_h, self.desktop_size[1]);
                self.resize_swap_chain(next_w, next_h);
            }
        } else {
            self.shrink_frames = 0;
        }

        let origin = clamp_visual_origin(ox, oy, self.swap_size, self.desktop_size);
        let origin_f = [origin[0] as f32, origin[1] as f32];

        self.bubbles.prepare(
            &self.device,
            &self.context,
            self.swap_size,
            origin_f,
            scale,
            aurora,
            scene,
        );
        self.text.prepare(
            &self.device,
            &self.context,
            self.swap_size,
            origin_f,
            scale,
            scene,
            ms,
        );

        let Some(rtv) = self.rtv.as_ref() else {
            return;
        };
        let viewport = [D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: self.swap_size[0] as f32,
            Height: self.swap_size[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }];
        let targets = [Some(rtv.clone())];
        unsafe {
            self.context.OMSetRenderTargets(Some(&targets), None);
            self.context.RSSetViewports(Some(&viewport));
            self.context.RSSetState(&self.rasterizer);
            self.context
                .OMSetBlendState(&self.blend_state, None, 0xffff_ffff);
            self.context
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context
                .ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 0.0]);
        }
        self.bubbles.draw(&self.context);
        self.text.draw(&self.context);

        let _ = unsafe { self.swap_chain.Present(1, DXGI_PRESENT(0)) };
        if origin != self.visual_origin || self.needs_commit {
            let _ = unsafe { self.visual.SetOffsetX2(origin[0] as f32) };
            let _ = unsafe { self.visual.SetOffsetY2(origin[1] as f32) };
            let _ = unsafe { self.dcomp.Commit() };
            self.visual_origin = origin;
            self.needs_commit = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amlyric_core::{
        geom::{Point, Rect, Vec2},
        layout::{Role, Surface},
    };

    fn test_surface(min: [f32; 2], size: [f32; 2], opacity: f32) -> Surface {
        Surface {
            rect: Rect::from_min_size(Point::new(min[0], min[1]), Vec2::new(size[0], size[1])),
            radius: amlyric_core::design::surface_radius(size[0], size[1]),
            opacity,
            role: Role::Lead,
            tint: [1.0; 3],
            mesh: 1.0,
            content: None,
            line: None,
            voice: Some(0),
        }
    }

    #[test]
    fn scene_bounds_and_visual_origin_containment() {
        let scene = Scene {
            cover: Rect::from_min_size(Point::new(100.0, 200.0), Vec2::new(64.0, 64.0)),
            surfaces: vec![
                test_surface([178.0, 180.0], [320.0, 84.0], 1.0),
                test_surface([900.0, 900.0], [100.0, 40.0], 0.0),
            ],
        };
        let desktop = [1920, 1080];
        let (ox, oy, rw, rh) = compute_scene_bounds(&scene, 1.5, desktop);
        let sw = quantize_swap_dim(rw, desktop[0]);
        let sh = quantize_swap_dim(rh, desktop[1]);
        let origin = clamp_visual_origin(ox, oy, [sw, sh], desktop);
        assert!(origin[0] <= ox && origin[0] + sw as i32 >= ox + rw as i32);
        assert!(origin[1] <= oy && origin[1] + sh as i32 >= oy + rh as i32);
        // Zero-opacity retired surface must not inflate bounds.
        assert!(rw < 900);
        assert!(rh < 600);
    }

    #[test]
    fn right_edge_and_tucked_cover_stay_within_swapchain() {
        let scene = Scene {
            cover: Rect::from_min_size(Point::new(1921.0, 980.0), Vec2::new(64.0, 64.0)),
            surfaces: vec![test_surface([1600.0, 960.0], [280.0, 80.0], 1.0)],
        };
        let desktop = [1920, 1080];
        let (ox, oy, rw, rh) = compute_scene_bounds(&scene, 1.0, desktop);
        let sw = quantize_swap_dim(rw, desktop[0]);
        let sh = quantize_swap_dim(rh, desktop[1]);
        let origin = clamp_visual_origin(ox, oy, [sw, sh], desktop);
        assert!(origin[0] >= 0 && origin[0] + sw as i32 <= desktop[0] as i32);
        assert!(origin[1] >= 0 && origin[1] + sh as i32 <= desktop[1] as i32);
        assert!(origin[0] <= ox && origin[0] + sw as i32 >= ox + rw as i32);
        assert!(origin[1] <= oy && origin[1] + sh as i32 >= oy + rh as i32);
    }
}
