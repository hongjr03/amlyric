// Pass 2: Instanced glyph rendering with smooth feathered karaoke sweep.
// Outputs premultiplied alpha to DirectComposition.

cbuffer Screen : register(b0) {
    // xy = swapchain physical size, zw = unused
    float4 u_screen;
    // xy = visual top-left in desktop physical px, zw = unused
    float4 u_origin;
};

SamplerState atlas_samp : register(s0);
Texture2D<float4> atlas_tex : register(t0);

struct VsIn {
    uint vid : SV_VertexID;
    float4 rect_px : TEXCOORD0;      // x, y, w, h in desktop physical px
    float4 atlas_uv : TEXCOORD1;     // u0, v0, u1, v1
    float4 dim_color : TEXCOORD2;    // rgb, opacity
    float4 bright_color : TEXCOORD3; // rgb, is_color (0.0 or 1.0)
    float4 wipe : TEXCOORD4;         // wipe_x_px, feather_px, 0, 0
};

struct VsOut {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
    float4 dim_color : TEXCOORD1;
    float4 bright_color : TEXCOORD2;
    float2 wipe : TEXCOORD3;
    float frag_x : TEXCOORD4;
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
    float2 p = inst.rect_px.xy + corner * inst.rect_px.zw;
    float2 local_p = p - u_origin.xy;
    float2 ndc = float2(
        (local_p.x / max(u_screen.x, 1.0)) * 2.0 - 1.0,
        1.0 - (local_p.y / max(u_screen.y, 1.0)) * 2.0
    );
    VsOut output;
    output.pos = float4(ndc, 0.0, 1.0);
    output.uv = lerp(inst.atlas_uv.xy, inst.atlas_uv.zw, corner);
    output.dim_color = inst.dim_color;
    output.bright_color = inst.bright_color;
    output.wipe = inst.wipe.xy;
    output.frag_x = p.x;
    return output;
}

float4 fs(VsOut input) : SV_Target {
    float4 atlas_sample = atlas_tex.Sample(atlas_samp, input.uv);
    float opacity = input.dim_color.a;
    if (input.bright_color.a > 0.5) {
        float a = atlas_sample.a * opacity;
        return float4(atlas_sample.rgb * a, a);
    }
    float feather = max(input.wipe.y, 0.5);
    float t = 1.0 - smoothstep(input.wipe.x - feather, input.wipe.x + feather, input.frag_x);
    float3 rgb = lerp(input.dim_color.rgb, input.bright_color.rgb, t);
    float a = atlas_sample.a * opacity;
    return float4(rgb * a, a);
}
