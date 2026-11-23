// Pass 1: Instanced SDF rounded glass bubbles + serene rotating blurred cover
// + cover-side beat glow wave + still sharp cover over centered 2D Gaussian backlight.

struct Uniforms {
    // xy = physical viewport size, z = display scale (pixels_per_point), w = unused
    screen: vec4<f32>,
    // [flow, beat, energy, crossfade]
    state: vec4<f32>,
    // [cos, sin, zoom, 0]
    vortex_a: vec4<f32>,
    // reserved
    vortex_b: vec4<f32>,
    // [dx, dy, 0, bloom]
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
    // radius_px, kind (0=bubble,1=cover), subordinate, kind==1 ? has_cover : cover_side
    @location(3) flags: vec4<f32>,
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
    let scale = max(u.screen.z, 1.0);
    let pad = select(1.5, 26.0 * scale, inst.flags.y > 0.5);
    let p = mix(
        inst.rect_px.xy - vec2<f32>(pad),
        inst.rect_px.xy + inst.rect_px.zw + vec2<f32>(pad),
        corner,
    );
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

fn fold_uv(p: vec2<f32>) -> vec2<f32> {
    let m = p - 2.0 * floor(p * 0.5);
    return vec2<f32>(1.0) - abs(m - vec2<f32>(1.0));
}

fn single_rotate(uv: vec2<f32>, cs: vec2<f32>, zoom: f32, offset: vec2<f32>) -> vec2<f32> {
    let d = (uv - vec2<f32>(0.5)) * zoom;
    let r = vec2<f32>(d.x * cs.x - d.y * cs.y, d.x * cs.y + d.y * cs.x) + vec2<f32>(0.5) + offset;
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

fn boost_vibrance(lin: vec3<f32>, amount: f32) -> vec3<f32> {
    let luma = dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat = max(lin.r, max(lin.g, lin.b)) - min(lin.r, min(lin.g, lin.b));
    let vibrance = 1.0 + amount * (1.0 - sat);
    return max(vec3<f32>(0.0), mix(vec3<f32>(luma), lin, vec3<f32>(vibrance)));
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn erf_approx(x: f32) -> f32 {
    let s = sign(x);
    let a = abs(x);
    let t = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    let t2 = t * t;
    return s - s / (t2 * t2);
}

fn rounded_box_blur(p: vec2<f32>, half: vec2<f32>, radius: f32, sigma: f32) -> f32 {
    let r = min(radius, min(half.x, half.y));
    let inv_s2 = 1.0 / max(sigma * 1.41421356, 1e-4);
    let y_low = max(-half.y, p.y - 3.2 * sigma);
    let y_high = min(half.y, p.y + 3.2 * sigma);
    if (y_high <= y_low) {
        return 0.0;
    }
    let step = (y_high - y_low) * 0.125;
    let inner_x = half.x - r;
    let inner_y = half.y - r;
    var sum = 0.0;
    for (var i = 0; i < 8; i = i + 1) {
        let y0 = y_low + f32(i) * step;
        let y1 = y0 + step;
        let ym = 0.5 * (y0 + y1);
        let dy = max(abs(ym) - inner_y, 0.0);
        let w = inner_x + sqrt(max(r * r - dy * dy, 0.0));
        let gx = 0.5 * (erf_approx((p.x + w) * inv_s2) - erf_approx((p.x - w) * inv_s2));
        let gy = 0.5 * (erf_approx((y1 - p.y) * inv_s2) - erf_approx((y0 - p.y) * inv_s2));
        sum = sum + gx * gy;
    }
    return clamp(sum, 0.0, 1.0);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let scale = max(u.screen.z, 1.0);
    let beat = u.state.y;
    let energy = u.state.z;
    let fade = smoothstep(0.0, 1.0, u.state.w);

    // Sample all textures unconditionally to satisfy uniform control flow.
    let sample_uv = single_rotate(in.field_uv, u.vortex_a.xy, u.vortex_a.z, u.drift.xy);
    let curr_fluid = textureSample(curr_blur_tex, tex_sampler, sample_uv).rgb;
    let prev_fluid = textureSample(prev_blur_tex, tex_sampler, sample_uv).rgb;

    let halo_uv = clamp(
        vec2<f32>(0.5) + (in.cover_uv - vec2<f32>(0.5)) * 0.55,
        vec2<f32>(0.06),
        vec2<f32>(0.94),
    );
    let curr_halo = textureSample(curr_blur_tex, tex_sampler, halo_uv).rgb;
    let prev_halo = textureSample(prev_blur_tex, tex_sampler, halo_uv).rgb;

    let cover_sample = textureSample(cover_tex, tex_sampler, clamp(in.cover_uv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;

    // Cover tile: still, sharp artwork over a centered 2D Gaussian ambient backlight.
    if (in.flags.y > 0.5) {
        let d_cover = sd_rounded_box(in.local_pos, in.half_size, in.flags.x);
        let aa = max(fwidth(d_cover), 0.75);
        let shape_alpha = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d_cover);
        let outer_mask = 1.0 - shape_alpha;
        let cover_rim = smoothstep(-1.2 * scale, -0.3 * scale, d_cover)
            * (1.0 - smoothstep(-0.3 * scale, 0.25 * scale, d_cover));

        var halo_a = 0.0;
        var halo_srgb = vec3<f32>(0.0);
        if (outer_mask > 0.001) {
            let sigma_inner = (3.2 + 0.6 * energy + 1.2 * beat) * scale;
            let sigma_outer = (6.8 + 1.1 * energy + 1.9 * beat) * scale;
            let inner = min(
                rounded_box_blur(in.local_pos, in.half_size, in.flags.x, sigma_inner) * 2.0,
                1.0,
            );
            let outer = min(
                rounded_box_blur(in.local_pos, in.half_size, in.flags.x, sigma_outer) * 2.0,
                1.0,
            );
            let quad_fade = 1.0 - smoothstep(18.0 * scale, 25.5 * scale, max(d_cover, 0.0));
            let inner_w = 0.16 + 0.06 * energy + 0.18 * beat;
            let outer_w = 0.16 + 0.08 * energy + 0.16 * beat;
            let no_cover_scale = select(0.45, 1.0, in.flags.w > 0.5);
            let halo_raw = clamp(
                (1.0 - (1.0 - inner * inner_w) * (1.0 - outer * outer_w))
                    * quad_fade
                    * no_cover_scale,
                0.0,
                0.65,
            );
            let dither = (hash12(in.pos.xy) + hash12(in.pos.xy + vec2<f32>(17.3, 9.1)) - 1.0)
                * (0.75 / 255.0);
            halo_a = select(0.0, clamp(halo_raw + dither, 0.0, 1.0), halo_raw > 0.0015);

            if (halo_a > 0.0005) {
                let halo_lin = mix(srgb_to_linear3(prev_halo), srgb_to_linear3(curr_halo), fade);
                let halo_vivid = boost_vibrance(halo_lin, 0.95);
                let halo_peak = max(halo_vivid.r, max(halo_vivid.g, halo_vivid.b));
                let halo_norm = halo_vivid / max(halo_peak, 1e-4);
                let hot = inner * (0.14 + 0.16 * beat);
                let lit_lin = mix(halo_norm * (0.72 + 0.22 * beat), vec3<f32>(1.0), hot);
                halo_srgb = linear_to_srgb3(clamp(lit_lin, vec3<f32>(0.0), vec3<f32>(1.0)));
            }
        }

        let out_a = clamp(shape_alpha + halo_a * outer_mask, 0.0, 1.0);
        if (out_a <= 0.001) {
            discard;
        }

        var cover_rgb: vec3<f32>;
        if (in.flags.w > 0.5) {
            cover_rgb = cover_sample;
        } else {
            let ring_dist = abs(length(in.local_pos) - in.half_size.x * 0.46);
            let ring = 1.0 - smoothstep(0.6 * scale, 1.5 * scale, ring_dist);
            cover_rgb = mix(vec3<f32>(0.11, 0.14, 0.18), vec3<f32>(0.34, 0.39, 0.45), ring);
        }
        cover_rgb = mix(cover_rgb, vec3<f32>(1.0), cover_rim * mix(0.10, 0.03, in.norm_y));

        let out_rgb = cover_rgb * shape_alpha + halo_srgb * (halo_a * outer_mask);
        return vec4<f32>(out_rgb, out_a);
    }

    // Lyric bubble surface.
    let d = sd_rounded_box(in.local_pos, in.half_size, in.flags.x);
    let aa = max(fwidth(d), 0.75);
    let shape_alpha = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);
    if (shape_alpha <= 0.001) {
        discard;
    }
    let rim = smoothstep(-1.35 * scale, -0.35 * scale, d)
        * (1.0 - smoothstep(-0.35 * scale, 0.25 * scale, d));

    let lin = mix(srgb_to_linear3(prev_fluid), srgb_to_linear3(curr_fluid), fade);
    let vivid = boost_vibrance(lin, 1.25);
    let v_luma = max(dot(vivid, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-4);
    let target_luma = 0.032 + 0.088 * (1.0 - exp(-v_luma * 2.5));
    let colored = min(vivid * (target_luma / v_luma), vec3<f32>(0.28));

    // Cover-side ambient beat wave: soft glow swells from the album cover edge outward.
    let d_from_cover = select(clamp(in.cover_uv.x, 0.0, 1.0), 1.0 - clamp(in.cover_uv.x, 0.0, 1.0), in.flags.w > 0.5);
    let wave_reach = 0.28 + 0.54 * beat;
    let cover_falloff = exp(-(d_from_cover * d_from_cover) / max(wave_reach * wave_reach * 0.48, 0.02));
    let glow_gain = 1.0 + 0.08 * energy + 0.38 * beat * (0.25 + 0.75 * cover_falloff);
    var out_lin = colored * glow_gain;

    if (any(in.tint_opacity.rgb != vec3<f32>(1.0))) {
        let tint_lin = srgb_to_linear3(in.tint_opacity.rgb);
        out_lin = mix(out_lin, tint_lin, 0.28);
    }
    if (in.flags.z > 0.5) {
        out_lin = out_lin * 0.86;
    }

    var rgb = linear_to_srgb3(clamp(out_lin, vec3<f32>(0.0), vec3<f32>(1.0)));
    let rim_alpha = mix(0.14, 0.03, in.norm_y) + 0.11 * beat * cover_falloff;
    rgb = mix(rgb, vec3<f32>(1.0), clamp(rim * rim_alpha, 0.0, 0.35));
    let dither = (hash12(in.pos.xy) + hash12(in.pos.xy + vec2<f32>(17.3, 9.1)) - 1.0) * (0.5 / 255.0);
    rgb = clamp(rgb + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));

    let final_alpha = clamp(shape_alpha * in.tint_opacity.a, 0.0, 1.0);
    return vec4<f32>(rgb * final_alpha, final_alpha);
}
