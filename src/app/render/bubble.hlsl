// Pass 1: Instanced SDF rounded glass bubbles + serene rotating blurred cover
// + cover-side beat glow wave + still sharp cover over centered 2D Gaussian backlight.

cbuffer Uniforms : register(b0) {
    // xy = swapchain physical size, z = display scale (pixels_per_point), w = unused
    float4 u_screen;
    // xy = visual top-left in desktop physical px, zw = unused
    float4 u_origin;
    // [flow, beat, energy, crossfade]
    float4 u_state;
    // [cos, sin, zoom, 0]
    float4 u_vortex_a;
    // reserved
    float4 u_vortex_b;
    // [dx, dy, 0, bloom]
    float4 u_drift;
};

SamplerState tex_sampler : register(s0);
Texture2D<float4> curr_blur_tex : register(t0);
Texture2D<float4> prev_blur_tex : register(t1);
Texture2D<float4> cover_tex : register(t2);

struct VsIn {
    uint vid : SV_VertexID;
    float4 rect_px : TEXCOORD0;
    float4 uv_rect : TEXCOORD1;
    float4 tint_opacity : TEXCOORD2;
    // radius_px, kind (0=bubble,1=cover), subordinate, kind==1 ? has_cover : cover_side
    float4 flags : TEXCOORD3;
};

struct VsOut {
    float4 pos : SV_Position;
    float2 local_pos : TEXCOORD0;
    float2 half_size : TEXCOORD1;
    float2 field_uv : TEXCOORD2;
    float2 cover_uv : TEXCOORD3;
    float4 tint_opacity : TEXCOORD4;
    float4 flags : TEXCOORD5;
    float norm_y : TEXCOORD6;
};

static const float2 CORNERS[6] = {
    float2(0.0, 0.0),
    float2(1.0, 0.0),
    float2(0.0, 1.0),
    float2(1.0, 0.0),
    float2(1.0, 1.0),
    float2(0.0, 1.0),
};

VsOut vs(VsIn inst) {
    float2 corner = CORNERS[inst.vid];
    float scale = max(u_screen.z, 1.0);
    float pad = (inst.flags.y > 0.5) ? (26.0 * scale) : 1.5;
    float2 p = lerp(
        inst.rect_px.xy - float2(pad, pad),
        inst.rect_px.xy + inst.rect_px.zw + float2(pad, pad),
        corner
    );
    float2 local_p = p - u_origin.xy;
    float2 ndc = float2(
        (local_p.x / max(u_screen.x, 1.0)) * 2.0 - 1.0,
        1.0 - (local_p.y / max(u_screen.y, 1.0)) * 2.0
    );
    float2 rel = (p - inst.rect_px.xy) / max(inst.rect_px.zw, float2(1.0, 1.0));

    VsOut output;
    output.pos = float4(ndc, 0.0, 1.0);
    output.local_pos = p - (inst.rect_px.xy + inst.rect_px.zw * 0.5);
    output.half_size = inst.rect_px.zw * 0.5;
    output.field_uv = lerp(inst.uv_rect.xy, inst.uv_rect.zw, rel);
    output.cover_uv = rel;
    output.tint_opacity = inst.tint_opacity;
    output.flags = inst.flags;
    output.norm_y = clamp(rel.y, 0.0, 1.0);
    return output;
}

float sd_rounded_box(float2 p, float2 b, float r) {
    float rr = min(r, min(b.x, b.y));
    float2 q = abs(p) - b + float2(rr, rr);
    return length(max(q, float2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - rr;
}

float2 fold_uv(float2 p) {
    float2 m = p - 2.0 * floor(p * 0.5);
    return float2(1.0, 1.0) - abs(m - float2(1.0, 1.0));
}

float2 single_rotate(float2 uv, float2 cs, float zoom, float2 offset) {
    float2 d = (uv - float2(0.5, 0.5)) * zoom;
    float2 r = float2(d.x * cs.x - d.y * cs.y, d.x * cs.y + d.y * cs.x)
        + float2(0.5, 0.5)
        + offset;
    return fold_uv(r);
}

float srgb_to_linear(float v) {
    if (v <= 0.04045) {
        return v / 12.92;
    }
    return pow(max((v + 0.055) / 1.055, 0.0), 2.4);
}

float linear_to_srgb(float v) {
    if (v <= 0.0031308) {
        return 12.92 * v;
    }
    return 1.055 * pow(max(v, 0.0), 1.0 / 2.4) - 0.055;
}

float3 srgb_to_linear3(float3 c) {
    return float3(srgb_to_linear(c.r), srgb_to_linear(c.g), srgb_to_linear(c.b));
}

float3 linear_to_srgb3(float3 c) {
    return float3(linear_to_srgb(c.r), linear_to_srgb(c.g), linear_to_srgb(c.b));
}

float3 boost_vibrance(float3 lin, float amount) {
    float luma = dot(lin, float3(0.2126, 0.7152, 0.0722));
    float sat = max(lin.r, max(lin.g, lin.b)) - min(lin.r, min(lin.g, lin.b));
    float vibrance = 1.0 + amount * (1.0 - sat);
    return max(float3(0.0, 0.0, 0.0), lerp(float3(luma, luma, luma), lin, float3(vibrance, vibrance, vibrance)));
}

float hash12(float2 p) {
    float3 p3 = frac(float3(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return frac((p3.x + p3.y) * p3.z);
}

float erf_approx(float x) {
    float s = sign(x);
    float a = abs(x);
    float t = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    float t2 = t * t;
    return s - s / (t2 * t2);
}

float rounded_box_blur(float2 p, float2 half_ext, float radius, float sigma) {
    float r = min(radius, min(half_ext.x, half_ext.y));
    float inv_s2 = 1.0 / max(sigma * 1.41421356, 1e-4);
    float y_low = max(-half_ext.y, p.y - 3.2 * sigma);
    float y_high = min(half_ext.y, p.y + 3.2 * sigma);
    if (y_high <= y_low) {
        return 0.0;
    }
    float step_y = (y_high - y_low) * 0.125;
    float inner_x = half_ext.x - r;
    float inner_y = half_ext.y - r;
    float sum = 0.0;
    [unroll]
    for (int i = 0; i < 8; i = i + 1) {
        float y0 = y_low + (float)i * step_y;
        float y1 = y0 + step_y;
        float ym = 0.5 * (y0 + y1);
        float dy = max(abs(ym) - inner_y, 0.0);
        float w = inner_x + sqrt(max(r * r - dy * dy, 0.0));
        float gx = 0.5 * (erf_approx((p.x + w) * inv_s2) - erf_approx((p.x - w) * inv_s2));
        float gy = 0.5 * (erf_approx((y1 - p.y) * inv_s2) - erf_approx((y0 - p.y) * inv_s2));
        sum = sum + gx * gy;
    }
    return clamp(sum, 0.0, 1.0);
}

float4 fs(VsOut input) : SV_Target {
    float scale = max(u_screen.z, 1.0);
    float beat = u_state.y;
    float energy = u_state.z;
    float fade = smoothstep(0.0, 1.0, u_state.w);
    float2 world_px = input.pos.xy + u_origin.xy;

    // Sample all textures unconditionally to satisfy uniform gradient control flow.
    float2 sample_uv = single_rotate(input.field_uv, u_vortex_a.xy, u_vortex_a.z, u_drift.xy);
    float3 curr_fluid = curr_blur_tex.Sample(tex_sampler, sample_uv).rgb;
    float3 prev_fluid = prev_blur_tex.Sample(tex_sampler, sample_uv).rgb;

    float2 halo_uv = clamp(
        float2(0.5, 0.5) + (input.cover_uv - float2(0.5, 0.5)) * 0.55,
        float2(0.06, 0.06),
        float2(0.94, 0.94)
    );
    float3 curr_halo = curr_blur_tex.Sample(tex_sampler, halo_uv).rgb;
    float3 prev_halo = prev_blur_tex.Sample(tex_sampler, halo_uv).rgb;

    float3 cover_sample = cover_tex.Sample(
        tex_sampler,
        clamp(input.cover_uv, float2(0.0, 0.0), float2(1.0, 1.0))
    ).rgb;

    float d = sd_rounded_box(input.local_pos, input.half_size, input.flags.x);
    float aa = max(fwidth(d), 0.75);
    float shape_alpha = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);

    // Cover tile: still, sharp artwork over a centered 2D Gaussian ambient backlight.
    if (input.flags.y > 0.5) {
        float outer_mask = 1.0 - shape_alpha;
        float cover_rim = smoothstep(-1.2 * scale, -0.3 * scale, d)
            * (1.0 - smoothstep(-0.3 * scale, 0.25 * scale, d));

        float halo_a = 0.0;
        float3 halo_srgb = float3(0.0, 0.0, 0.0);
        if (outer_mask > 0.001) {
            float sigma_inner = (3.2 + 0.6 * energy + 1.2 * beat) * scale;
            float sigma_outer = (6.8 + 1.1 * energy + 1.9 * beat) * scale;
            float inner = min(
                rounded_box_blur(input.local_pos, input.half_size, input.flags.x, sigma_inner) * 2.0,
                1.0
            );
            float outer = min(
                rounded_box_blur(input.local_pos, input.half_size, input.flags.x, sigma_outer) * 2.0,
                1.0
            );
            float quad_fade = 1.0 - smoothstep(18.0 * scale, 25.5 * scale, max(d, 0.0));
            float inner_w = 0.16 + 0.06 * energy + 0.18 * beat;
            float outer_w = 0.16 + 0.08 * energy + 0.16 * beat;
            float no_cover_scale = (input.flags.w > 0.5) ? 1.0 : 0.45;
            float halo_raw = clamp(
                (1.0 - (1.0 - inner * inner_w) * (1.0 - outer * outer_w))
                    * quad_fade
                    * no_cover_scale,
                0.0,
                0.65
            );
            float dither = (hash12(world_px) + hash12(world_px + float2(17.3, 9.1)) - 1.0)
                * (0.75 / 255.0);
            halo_a = (halo_raw > 0.0015) ? clamp(halo_raw + dither, 0.0, 1.0) : 0.0;

            if (halo_a > 0.0005) {
                float3 halo_lin = lerp(srgb_to_linear3(prev_halo), srgb_to_linear3(curr_halo), fade);
                float3 halo_vivid = boost_vibrance(halo_lin, 0.95);
                float halo_peak = max(halo_vivid.r, max(halo_vivid.g, halo_vivid.b));
                float3 halo_norm = halo_vivid / max(halo_peak, 1e-4);
                float hot = inner * (0.14 + 0.16 * beat);
                float3 lit_lin = lerp(halo_norm * (0.72 + 0.22 * beat), float3(1.0, 1.0, 1.0), hot);
                halo_srgb = linear_to_srgb3(clamp(lit_lin, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0)));
            }
        }

        float out_a = clamp(shape_alpha + halo_a * outer_mask, 0.0, 1.0);
        if (out_a <= 0.001) {
            discard;
        }

        float3 cover_rgb;
        if (input.flags.w > 0.5) {
            cover_rgb = cover_sample;
        } else {
            float ring_dist = abs(length(input.local_pos) - input.half_size.x * 0.46);
            float ring = 1.0 - smoothstep(0.6 * scale, 1.5 * scale, ring_dist);
            cover_rgb = lerp(float3(0.11, 0.14, 0.18), float3(0.34, 0.39, 0.45), ring);
        }
        cover_rgb = lerp(cover_rgb, float3(1.0, 1.0, 1.0), cover_rim * lerp(0.10, 0.03, input.norm_y));

        float3 out_rgb = cover_rgb * shape_alpha + halo_srgb * (halo_a * outer_mask);
        return float4(out_rgb, out_a);
    }

    // Lyric bubble surface.
    if (shape_alpha <= 0.001) {
        discard;
    }
    float rim = smoothstep(-1.35 * scale, -0.35 * scale, d)
        * (1.0 - smoothstep(-0.35 * scale, 0.25 * scale, d));

    float3 lin = lerp(srgb_to_linear3(prev_fluid), srgb_to_linear3(curr_fluid), fade);
    float3 vivid = boost_vibrance(lin, 1.25);
    float v_luma = max(dot(vivid, float3(0.2126, 0.7152, 0.0722)), 1e-4);
    float target_luma = 0.032 + 0.088 * (1.0 - exp(-v_luma * 2.5));
    float3 colored = min(vivid * (target_luma / v_luma), float3(0.28, 0.28, 0.28));

    // Cover-side ambient beat wave: soft glow swells from the album cover edge outward.
    float clamped_u = clamp(input.cover_uv.x, 0.0, 1.0);
    float d_from_cover = (input.flags.w > 0.5) ? (1.0 - clamped_u) : clamped_u;
    float wave_reach = 0.28 + 0.54 * beat;
    float cover_falloff = exp(-(d_from_cover * d_from_cover) / max(wave_reach * wave_reach * 0.48, 0.02));
    float glow_gain = 1.0 + 0.08 * energy + 0.38 * beat * (0.25 + 0.75 * cover_falloff);
    float3 out_lin = colored * glow_gain;

    if (any(input.tint_opacity.rgb != float3(1.0, 1.0, 1.0))) {
        float3 tint_lin = srgb_to_linear3(input.tint_opacity.rgb);
        out_lin = lerp(out_lin, tint_lin, 0.28);
    }
    if (input.flags.z > 0.5) {
        out_lin = out_lin * 0.86;
    }

    float3 rgb = linear_to_srgb3(clamp(out_lin, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0)));
    float rim_alpha = lerp(0.14, 0.03, input.norm_y) + 0.11 * beat * cover_falloff;
    rgb = lerp(rgb, float3(1.0, 1.0, 1.0), clamp(rim * rim_alpha, 0.0, 0.35));
    float dither = (hash12(world_px) + hash12(world_px + float2(17.3, 9.1)) - 1.0) * (0.5 / 255.0);
    rgb = clamp(rgb + float3(dither, dither, dither), float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));

    float final_alpha = clamp(shape_alpha * input.tint_opacity.a, 0.0, 1.0);
    return float4(rgb * final_alpha, final_alpha);
}
