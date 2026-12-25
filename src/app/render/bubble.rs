//! Pass 1: Instanced SDF rounded aurora bubbles + beat-reactive blurred cover flow (D3D11).
use super::{
    create_dynamic_buffer, create_linear_clamp_sampler, create_rgba_texture, upload_dynamic,
};
use amlyric_core::{
    aurora::{AuroraUniforms, BLUR_SIDE, neutral_blur},
    design,
    geom::{Point, Rect, Vec2},
    layout::{Role, Scene},
};
use windows::{
    Win32::Graphics::{
        Direct3D11::{
            D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_VERTEX_BUFFER, D3D11_INPUT_ELEMENT_DESC,
            D3D11_INPUT_PER_INSTANCE_DATA, ID3D11Buffer, ID3D11ClassLinkage, ID3D11Device,
            ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11SamplerState,
            ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
        },
        Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT,
    },
    core::s,
};

const BUBBLE_VS_CSO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bubble_vs.cso"));
const BUBBLE_PS_CSO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bubble_ps.cso"));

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
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    sampler: ID3D11SamplerState,
    uniforms: ID3D11Buffer,
    instances: ID3D11Buffer,
    instance_cap: usize,
    instance_count: u32,
    staging: Vec<u8>,
    curr_blur_tex: ID3D11Texture2D,
    curr_blur_srv: ID3D11ShaderResourceView,
    prev_blur_tex: ID3D11Texture2D,
    prev_blur_srv: ID3D11ShaderResourceView,
    cover_tex: ID3D11Texture2D,
    cover_srv: ID3D11ShaderResourceView,
    has_cover: bool,
}

impl BubblePass {
    pub fn new(device: &ID3D11Device) -> Result<Self, String> {
        let neutral = neutral_blur();
        let side = BLUR_SIDE as u32;
        let (curr_blur_tex, curr_blur_srv) =
            create_rgba_texture(device, side, side, Some(&neutral))?;
        let (prev_blur_tex, prev_blur_srv) =
            create_rgba_texture(device, side, side, Some(&neutral))?;
        let (cover_tex, cover_srv) = create_rgba_texture(device, side, side, Some(&neutral))?;

        let sampler = create_linear_clamp_sampler(device)?;
        let uniforms = create_dynamic_buffer(device, 96, D3D11_BIND_CONSTANT_BUFFER.0 as u32)?;

        let mut vs = None;
        unsafe {
            device
                .CreateVertexShader(BUBBLE_VS_CSO, None::<&ID3D11ClassLinkage>, Some(&mut vs))
                .map_err(|e| format!("bubble vs: {e}"))?;
        }
        let vs = vs.ok_or("missing bubble vs")?;

        let mut ps = None;
        unsafe {
            device
                .CreatePixelShader(BUBBLE_PS_CSO, None::<&ID3D11ClassLinkage>, Some(&mut ps))
                .map_err(|e| format!("bubble ps: {e}"))?;
        }
        let ps = ps.ok_or("missing bubble ps")?;

        let layout_desc = [0u32, 1, 2, 3].map(|slot| D3D11_INPUT_ELEMENT_DESC {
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
                .CreateInputLayout(&layout_desc, BUBBLE_VS_CSO, Some(&mut input_layout))
                .map_err(|e| format!("bubble input layout: {e}"))?;
        }
        let input_layout = input_layout.ok_or("missing bubble input layout")?;

        let instance_cap = 32;
        let instances = create_dynamic_buffer(
            device,
            (instance_cap * std::mem::size_of::<BubbleInstance>()) as u32,
            D3D11_BIND_VERTEX_BUFFER.0 as u32,
        )?;

        Ok(Self {
            vs,
            ps,
            input_layout,
            sampler,
            uniforms,
            instances,
            instance_cap,
            instance_count: 0,
            staging: Vec::with_capacity(instance_cap * std::mem::size_of::<BubbleInstance>()),
            curr_blur_tex,
            curr_blur_srv,
            prev_blur_tex,
            prev_blur_srv,
            cover_tex,
            cover_srv,
            has_cover: false,
        })
    }

    pub fn upload_textures(
        &mut self,
        context: &ID3D11DeviceContext,
        cover_rgba: Option<&[u8]>,
        blur_curr: &[u8],
        blur_prev: Option<&[u8]>,
    ) {
        let row_pitch = BLUR_SIDE as u32 * 4;
        let write = |tex: &ID3D11Texture2D, bytes: &[u8]| {
            if bytes.len() == BLUR_SIDE * BLUR_SIDE * 4 {
                unsafe {
                    context.UpdateSubresource(tex, 0, None, bytes.as_ptr().cast(), row_pitch, 0);
                }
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
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        viewport: [u32; 2],
        origin: [f32; 2],
        scale: f32,
        aurora: &AuroraUniforms,
        scene: &Scene,
    ) {
        let mut uniform_bytes = [0u8; 96];
        let header = [
            viewport[0] as f32,
            viewport[1] as f32,
            scale,
            0.0,
            origin[0],
            origin[1],
            0.0,
            0.0,
        ];
        for (i, f) in header.iter().enumerate() {
            uniform_bytes[i * 4..(i + 1) * 4].copy_from_slice(&f.to_le_bytes());
        }
        uniform_bytes[32..96].copy_from_slice(&aurora.to_bytes());
        upload_dynamic(context, &self.uniforms, &uniform_bytes);

        let field = Rect::from_center_size(scene.cover.min, Vec2::new(1200.0, 1000.0));
        let cover_radius_px = design::artwork_radius(scene.cover.width()) * scale;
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
            flags: [
                cover_radius_px,
                1.0,
                0.0,
                if self.has_cover { 1.0 } else { 0.0 },
            ],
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
                    surface.radius * scale,
                    0.0,
                    if surface.role != Role::Lead { 1.0 } else { 0.0 },
                    cover_side,
                ],
            };
            inst.write_bytes(&mut self.staging);
            count += 1;
        }

        if count > self.instance_cap {
            let next_cap = count.next_power_of_two();
            if let Ok(buf) = create_dynamic_buffer(
                device,
                (next_cap * std::mem::size_of::<BubbleInstance>()) as u32,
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
        let stride = std::mem::size_of::<BubbleInstance>() as u32;
        let offset = 0u32;
        let vbs = [Some(self.instances.clone())];
        let cbs = [Some(self.uniforms.clone())];
        let samplers = [Some(self.sampler.clone())];
        let srvs = [
            Some(self.curr_blur_srv.clone()),
            Some(self.prev_blur_srv.clone()),
            Some(self.cover_srv.clone()),
        ];
        unsafe {
            context.IASetInputLayout(&self.input_layout);
            context.IASetVertexBuffers(0, 1, Some(vbs.as_ptr()), Some(&stride), Some(&offset));
            context.VSSetShader(&self.vs, None);
            context.PSSetShader(&self.ps, None);
            context.VSSetConstantBuffers(0, Some(&cbs));
            context.PSSetConstantBuffers(0, Some(&cbs));
            context.PSSetSamplers(0, Some(&samplers));
            context.PSSetShaderResources(0, Some(&srvs));
            context.DrawInstanced(6, self.instance_count, 0, 0);
        }
    }
}
