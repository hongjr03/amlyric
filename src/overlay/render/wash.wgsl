// The shared background field, rendered once per frame into an offscreen
// texture. Every bubble then samples its own window of it, exactly like the CPU
// renderer's bytes — same `placement`, same palette, same grain rules.
//
// Writing this as a plain full-field render (rather than one pass per bubble)
// keeps the "shared field" semantics and lets the texture be 512 texels wide
// instead of the CPU renderer's 128, so the grain is smooth instead of speckled.

struct Wash {
    // Palette after band clamping and harmony rotation, one swatch per blob.
    palette: array<vec4<f32>, 4>,
    // Blob placement: xy centre, z spread (already scaled), w rotation.
    blobs: array<vec4<f32>, 4>,
    // x warp, y grain scale, z grain amount, w beat glow.
    motion: vec4<f32>,
    // x spin, y timbre tint, z band floor, w band top.
    shape: vec4<f32>,
    // x field width, y field height, zw unused.
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> wash: Wash;

const TAU: f32 = 6.2831855;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle covers the whole field without a vertex buffer.
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );
    return vec4<f32>(corners[index], 0.0, 1.0);
}

fn hash(cell: vec2<i32>) -> f32 {
    var h = bitcast<u32>(cell.x) * 0x9E3779B1u + bitcast<u32>(cell.y) * 0x85EBCA77u;
    h = h ^ (h >> 15u);
    h = h * 0x2545F491u;
    h = h ^ (h >> 13u);
    return f32(h & 0xFFFFu) / 65535.0;
}

fn ease(t: vec2<f32>) -> vec2<f32> {
    return t * t * (3.0 - 2.0 * t);
}

fn noise(p: vec2<f32>) -> f32 {
    let base = floor(p);
    let f = ease(p - base);
    let cell = vec2<i32>(base);
    let top = mix(hash(cell), hash(cell + vec2<i32>(1, 0)), f.x);
    let bottom = mix(hash(cell + vec2<i32>(0, 1)), hash(cell + vec2<i32>(1, 1)), f.x);
    return mix(top, bottom, f.y);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / wash.size.xy;
    let spin = wash.shape.x;
    let warp = wash.motion.x;

    // Separable domain warp, the same one the CPU field uses.
    let warped = uv
        + vec2<f32>(
            warp * sin(uv.y * TAU + spin * 1.7),
            warp * sin(uv.x * TAU * 1.3 - spin),
        );

    // Four rotated anisotropic Gaussians, weighted-averaged (not added).
    var rgb = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        let blob = wash.blobs[i];
        let delta = warped - blob.xy;
        let c = cos(blob.w);
        let s = sin(blob.w);
        let a = delta.x * c - delta.y * s;
        let b = delta.x * s + delta.y * c;
        let weight = exp(-(a * a * 1.2 + b * b * 0.65) * blob.z);
        total = total + weight;
        rgb = rgb + wash.palette[i].rgb * weight;
    }
    rgb = rgb / max(total, 1e-6);

    // Grain: two soft octaves, stretched horizontally, scrolling with the orbit.
    let scroll = spin * 0.6;
    let scale = wash.motion.y;
    let p = vec2<f32>(warped.x * scale * 0.6 + scroll, warped.y * scale + scroll * 0.6);
    let grain = noise(p) * 0.85 + noise(p * 2.1) * 0.15;
    let light = (1.0 + wash.motion.z * (grain - 0.5) * 2.0) * (1.0 + wash.motion.w);

    // Timbre tint, then the light, then the readability band.
    let tint = wash.shape.y;
    rgb = rgb * vec3<f32>(1.0 + tint, 1.0, 1.0 - tint);
    rgb = rgb * light;
    rgb = clamp(rgb, vec3<f32>(wash.shape.z), vec3<f32>(wash.shape.w));
    return vec4<f32>(rgb, 1.0);
}
