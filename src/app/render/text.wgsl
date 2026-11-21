// Pass 2: Instanced glyph rendering with smooth feathered karaoke sweep.
// Outputs premultiplied alpha to DirectComposition.

struct Screen {
    // xy = physical viewport size, zw = unused
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var atlas_samp: sampler;
@group(0) @binding(2) var atlas_tex: texture_2d<f32>;

struct GlyphInstance {
    @location(0) rect_px: vec4<f32>,      // x, y, w, h in physical px
    @location(1) atlas_uv: vec4<f32>,     // u0, v0, u1, v1
    @location(2) dim_color: vec4<f32>,    // rgb, opacity
    @location(3) bright_color: vec4<f32>, // rgb, is_color (0.0 or 1.0)
    @location(4) wipe: vec4<f32>,         // wipe_x_px, feather_px, 0, 0
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) dim_color: vec4<f32>,
    @location(2) bright_color: vec4<f32>,
    @location(3) wipe: vec2<f32>,
    @location(4) frag_x: f32,
};

@vertex
fn vs(@builtin(vertex_index) vid: u32, inst: GlyphInstance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let corner = corners[vid];
    let p = inst.rect_px.xy + corner * inst.rect_px.zw;
    let ndc = vec2<f32>(
        (p.x / max(screen.size.x, 1.0)) * 2.0 - 1.0,
        1.0 - (p.y / max(screen.size.y, 1.0)) * 2.0,
    );
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(inst.atlas_uv.xy, inst.atlas_uv.zw, corner);
    out.dim_color = inst.dim_color;
    out.bright_color = inst.bright_color;
    out.wipe = inst.wipe.xy;
    out.frag_x = p.x;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let sample = textureSample(atlas_tex, atlas_samp, in.uv);
    let opacity = in.dim_color.a;
    if (in.bright_color.a > 0.5) {
        let a = sample.a * opacity;
        return vec4<f32>(sample.rgb * a, a);
    }
    let feather = max(in.wipe.y, 0.5);
    let t = 1.0 - smoothstep(in.wipe.x - feather, in.wipe.x + feather, in.frag_x);
    let rgb = mix(in.dim_color.rgb, in.bright_color.rgb, t);
    let a = sample.a * opacity;
    return vec4<f32>(rgb * a, a);
}
