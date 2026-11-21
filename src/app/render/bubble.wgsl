// Pass 1: Instanced SDF rounded glass bubbles + Apple Music iOS-style
// beat-reactive fluid artwork + cover image. Outputs premultiplied alpha.

struct Uniforms {
    // xy = physical viewport size, z = display scale (pixels_per_point), w = unused
    screen: vec4<f32>,
    // [flow, pulse, energy, crossfade]
    state: vec4<f32>,
    // [ax, ay, radius_a, angle_a]
    vortex_a: vec4<f32>,
    // [bx, by, radius_b, angle_b]
    vortex_b: vec4<f32>,
    // [dx, dy, breathe_inv_scale, bloom]
    drift: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var curr_blur_tex: texture_2d<f32>;
@group(0) @binding(3) var prev_blur_tex: texture_2d<f32>;
@group(0) @binding(4) var cover_tex: texture_2d<f32>;

struct Instance {
    @location(0) rect_px: vec4<f32>,
    @location(1) uv_rect: vec4<f32>,
    @location(2) tint_opacity: vec4<f32>,
    @location(3) flags: vec4<f32>, // radius_px, kind (0=bubble,1=cover), subordinate, has_cover
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) field_uv: vec2<f32>,
    @location(3) cover_uv: vec2<f32>,
    @location(4) tint_opacity: vec4<f32>,
    @location(5) flags: vec4<f32>,
    @location(6) norm_y: f32,
};

@vertex
fn vs(@builtin(vertex_index) vid: u32, inst: Instance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let corner = corners[vid];
    let pad = 1.5;
    let p = inst.rect_px.xy + (corner * (inst.rect_px.zw + vec2<f32>(pad * 2.0)) - vec2<f32>(pad));
    let ndc = vec2<f32>(
        (p.x / max(u.screen.x, 1.0)) * 2.0 - 1.0,
        1.0 - (p.y / max(u.screen.y, 1.0)) * 2.0,
    );
    let rel = (p - inst.rect_px.xy) / max(inst.rect_px.zw, vec2<f32>(1.0));
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = p - (inst.rect_px.xy + inst.rect_px.zw * 0.5);
    out.half_size = inst.rect_px.zw * 0.5;
    out.field_uv = mix(inst.uv_rect.xy, inst.uv_rect.zw, rel);
    out.cover_uv = rel;
    out.tint_opacity = inst.tint_opacity;
    out.flags = inst.flags;
    out.norm_y = clamp(rel.y, 0.0, 1.0);
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let rr = min(r, min(b.x, b.y));
    let q = abs(p) - b + vec2<f32>(rr);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - rr;
}

fn swirl(p: vec2<f32>, c: vec2<f32>, radius: f32, angle: f32) -> vec2<f32> {
    let d = p - c;
    let dist = length(d);
    if (dist < radius) {
        let k = 1.0 - dist / radius;
        let theta = angle * k * k;
        let s = sin(theta);
        let co = cos(theta);
        return c + vec2<f32>(d.x * co - d.y * s, d.x * s + d.y * co);
    }
    return p;
}

fn fold_uv(p: vec2<f32>) -> vec2<f32> {
    let m = p - 2.0 * floor(p * 0.5);
    return vec2<f32>(1.0) - abs(m - vec2<f32>(1.0));
}

fn rotate_scale(p: vec2<f32>, angle: f32, scale: f32, offset: vec2<f32>) -> vec2<f32> {
    let d = p - vec2<f32>(0.5);
    let s = sin(angle);
    let c = cos(angle);
    let r = vec2<f32>(d.x * c - d.y * s, d.x * s + d.y * c) * scale + vec2<f32>(0.5) + offset;
    return fold_uv(r);
}

fn srgb_to_linear(v: f32) -> f32 {
    if (v <= 0.04045) {
        return v / 12.92;
    }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn linear_to_srgb(v: f32) -> f32 {
    if (v <= 0.0031308) {
        return 12.92 * v;
    }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

fn srgb_to_linear3(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(srgb_to_linear(c.r), srgb_to_linear(c.g), srgb_to_linear(c.b));
}

fn linear_to_srgb3(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(linear_to_srgb(c.r), linear_to_srgb(c.g), linear_to_srgb(c.b));
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let d = sd_rounded_box(in.local_pos, in.half_size, in.flags.x);
    let aa = max(fwidth(d), 0.75);
    let shape_alpha = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);
    if (shape_alpha <= 0.001) {
        discard;
    }

    let scale = max(u.screen.z, 1.0);
    let rim = smoothstep(-1.35 * scale, -0.35 * scale, d) * (1.0 - smoothstep(-0.35 * scale, 0.25 * scale, d));

    // Sample blurred layers unconditionally to satisfy uniform control flow for textureSample.
    let uv_b = (in.field_uv - vec2<f32>(0.5)) * u.drift.z + vec2<f32>(0.5) + u.drift.xy;
    let w = swirl(
        swirl(uv_b, u.vortex_a.xy, u.vortex_a.z, u.vortex_a.w),
        u.vortex_b.xy,
        u.vortex_b.z,
        u.vortex_b.w,
    );
    let flow = u.state.x;
    let uv1 = rotate_scale(w, flow * 0.19, 0.86, u.drift.xy * 0.6);
    let uv2 = rotate_scale(w, -flow * 0.13 + 1.05, 0.74, vec2<f32>(-u.drift.y, u.drift.x) * 0.8);
    let uv3 = rotate_scale(w, flow * 0.08 - 2.1, 0.65, vec2<f32>(u.drift.y, -u.drift.x) * 0.5);

    let curr_mix = textureSample(curr_blur_tex, tex_sampler, uv1).rgb * 0.45
        + textureSample(curr_blur_tex, tex_sampler, uv2).rgb * 0.35
        + textureSample(curr_blur_tex, tex_sampler, uv3).rgb * 0.20;
    let prev_mix = textureSample(prev_blur_tex, tex_sampler, uv1).rgb * 0.45
        + textureSample(prev_blur_tex, tex_sampler, uv2).rgb * 0.35
        + textureSample(prev_blur_tex, tex_sampler, uv3).rgb * 0.20;
    let cover_sample = textureSample(cover_tex, tex_sampler, clamp(in.cover_uv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;

    var rgb: vec3<f32>;
    if (in.flags.y > 0.5) {
        // Cover tile or minimal dark vinyl placeholder.
        if (in.flags.w > 0.5) {
            rgb = cover_sample;
        } else {
            let ring_dist = abs(length(in.local_pos) - in.half_size.x * 0.46);
            let ring = 1.0 - smoothstep(0.6 * scale, 1.5 * scale, ring_dist);
            rgb = mix(vec3<f32>(0.11, 0.14, 0.18), vec3<f32>(0.34, 0.39, 0.45), ring);
        }
        rgb = mix(rgb, vec3<f32>(1.0), rim * mix(0.14, 0.04, in.norm_y));
    } else {
        let fade = smoothstep(0.0, 1.0, u.state.w);
        let curr_lin = srgb_to_linear3(curr_mix);
        let prev_lin = srgb_to_linear3(prev_mix);
        let lin = mix(prev_lin, curr_lin, fade);

        let luma = dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722));
        let max_c = max(lin.r, max(lin.g, lin.b));
        let min_c = min(lin.r, min(lin.g, lin.b));
        let sat = max_c - min_c;
        let vibrance = 1.0 + 0.85 * (1.0 - sat);
        let vivid = max(vec3<f32>(0.0), mix(vec3<f32>(luma), lin, vec3<f32>(vibrance)));
        let v_luma = max(dot(vivid, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-4);
        let target_luma = 0.016 + 0.052 * (1.0 - exp(-v_luma * 3.0));
        let colored = min(vivid * (target_luma / v_luma), vec3<f32>(0.16));
        let bloom = u.drift.w;
        var out_lin = colored * (1.0 + bloom * 0.95);

        if (any(in.tint_opacity.rgb != vec3<f32>(1.0))) {
            let tint_lin = srgb_to_linear3(in.tint_opacity.rgb);
            out_lin = mix(out_lin, tint_lin, 0.28);
        }
        if (in.flags.z > 0.5) {
            out_lin = out_lin * 0.86;
        }
        rgb = linear_to_srgb3(clamp(out_lin, vec3<f32>(0.0), vec3<f32>(1.0)));
        rgb = mix(rgb, vec3<f32>(1.0), rim * mix(0.13, 0.03, in.norm_y));
        let dither = (hash12(in.pos.xy) + hash12(in.pos.xy + vec2<f32>(17.3, 9.1)) - 1.0) * (0.5 / 255.0);
        rgb = clamp(rgb + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    let final_alpha = clamp(shape_alpha * in.tint_opacity.a, 0.0, 1.0);
    return vec4<f32>(rgb * final_alpha, final_alpha);
}
