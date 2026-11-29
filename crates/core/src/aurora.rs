//! Apple Music iOS-style beat-reactive fluid artwork background.
//!
//! Blurs the real album artwork once on track change (`128×128`), smoothly rotates
//! it in one serene direction with monotonic beat-driven surge, and couples cleanly
//! with a cover-side glow wave + glowing breathing cover tile in `bubble.wgsl`.
use crate::spectrum::Audio;
use std::{sync::Arc, time::Instant};

pub const BLUR_SIDE: usize = 128;
const BLUR_RADIUS: isize = 11;
const CROSSFADE_SECONDS: f32 = 0.85;
const ONSET_FLOOR: f32 = 0.015;
const ONSET_REST: f32 = 0.24;
const DRIVE_RELEASE: f32 = 5.0;
const BEAT_ATTACK: f32 = 14.0;
const BEAT_RELEASE: f32 = 2.4;
const ENERGY_ATTACK: f32 = 2.2;
const ENERGY_RELEASE: f32 = 1.0;

/// Shared 64-byte uniform contract consumed identically by `bubble.wgsl` and [`Aurora::render_field`].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuroraUniforms {
    /// `[flow, beat, energy, crossfade]`
    pub state: [f32; 4],
    /// `[cos, sin, zoom, unused]`
    pub vortex_a: [f32; 4],
    /// Reserved for ABI parity (`[0.0; 4]`)
    pub vortex_b: [f32; 4],
    /// `[dx, dy, cover_grow_pt, bloom]`
    pub drift: [f32; 4],
}

impl AuroraUniforms {
    pub fn to_bytes(&self) -> [u8; 64] {
        let mut out = [0u8; 64];
        let mut cursor = 0;
        for vec in [self.state, self.vortex_a, self.vortex_b, self.drift] {
            for value in vec {
                out[cursor..cursor + 4].copy_from_slice(&value.to_le_bytes());
                cursor += 4;
            }
        }
        out
    }
}

pub struct Aurora {
    flow: f32,
    beat_drive: f32,
    beat: f32,
    energy: f32,
    onset_avg: f32,
    onset_peak: f32,
    rest: f32,
    crossfade: f32,
    current_blur: Arc<[u8]>,
    previous_blur: Option<Arc<[u8]>>,
    frame_at: Instant,
}

impl Default for Aurora {
    fn default() -> Self {
        Self::new()
    }
}

impl Aurora {
    pub fn new() -> Self {
        Self {
            flow: 0.0,
            beat_drive: 0.0,
            beat: 0.0,
            energy: 0.0,
            onset_avg: 0.0,
            onset_peak: ONSET_FLOOR,
            rest: 0.0,
            crossfade: 1.0,
            current_blur: Arc::from(neutral_blur()),
            previous_blur: None,
            frame_at: Instant::now(),
        }
    }

    pub fn set_cover(&mut self, blur_rgba: Option<Arc<[u8]>>) {
        let next = match blur_rgba {
            Some(bytes) if bytes.len() == BLUR_SIDE * BLUR_SIDE * 4 => bytes,
            _ => Arc::from(neutral_blur()),
        };
        if self.current_blur.as_ref() == next.as_ref() {
            return;
        }
        self.previous_blur = Some(Arc::clone(&self.current_blur));
        self.current_blur = next;
        self.crossfade = 0.0;
    }

    pub fn current_blur(&self) -> &[u8] {
        &self.current_blur
    }

    pub fn previous_blur(&self) -> Option<&[u8]> {
        self.previous_blur.as_deref()
    }

    pub fn advance(&mut self, now: Instant, level: f32, audio: Option<Audio>, playing: bool) {
        let dt = now
            .saturating_duration_since(self.frame_at)
            .as_secs_f32()
            .min(0.1);
        self.frame_at = now;

        if self.crossfade < 1.0 {
            self.crossfade = (self.crossfade + dt / CROSSFADE_SECONDS).min(1.0);
            if self.crossfade >= 1.0 {
                self.previous_blur = None;
            }
        }

        if !playing {
            follow(&mut self.beat_drive, 0.0, dt, DRIVE_RELEASE);
            follow(&mut self.beat, 0.0, dt, BEAT_RELEASE * 1.5);
            follow(&mut self.energy, 0.0, dt, 2.5);
            follow(&mut self.onset_avg, 0.0, dt, 2.0);
            self.onset_peak = (self.onset_peak * (-dt * 0.25).exp()).max(ONSET_FLOOR);
            self.rest = 0.0;
            return;
        }

        let audio = audio.unwrap_or_default();
        let band_energy =
            (audio.bands[0] * 0.50 + audio.bands[1] * 0.35 + audio.bands[2] * 0.15).clamp(0.0, 1.0);
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let target_energy = band_energy.max(level * 0.65);
        let energy_rate = if target_energy > self.energy {
            ENERGY_ATTACK
        } else {
            ENERGY_RELEASE
        };
        follow(&mut self.energy, target_energy, dt, energy_rate);

        // Weight raw onset by low-end presence so steady mids/highs never strobe.
        let bass_weight = (0.35 + 0.65 * audio.bands[0]).clamp(0.0, 1.0);
        let raw_onset = (audio.kick * 0.78 + audio.flux * 0.22).clamp(0.0, 1.0) * bass_weight;
        follow(&mut self.onset_avg, raw_onset, dt, 1.8);
        self.onset_peak = (self.onset_peak * (-dt / 5.0).exp())
            .max(raw_onset)
            .max(ONSET_FLOOR);
        let excess = (raw_onset - self.onset_avg * 1.12 - ONSET_FLOOR).max(0.0);
        let strength = (excess / (self.onset_peak * 0.40).max(0.03)).clamp(0.0, 1.0);

        self.rest = (self.rest - dt).max(0.0);
        if self.rest == 0.0 && strength > 0.06 {
            self.beat_drive = self.beat_drive.max(strength.powf(1.1));
            self.rest = ONSET_REST;
        } else {
            follow(&mut self.beat_drive, 0.0, dt, DRIVE_RELEASE);
        }
        let beat_rate = if self.beat_drive > self.beat {
            BEAT_ATTACK
        } else {
            BEAT_RELEASE
        };
        follow(&mut self.beat, self.beat_drive, dt, beat_rate);

        // Strictly monotonic forward surge on beats — never snaps back or strobes.
        self.flow += dt * (0.30 + self.energy * 0.35 + self.beat * 2.40);
    }

    pub fn is_animating(&self) -> bool {
        self.crossfade < 1.0 || self.beat > 0.002 || self.beat_drive > 0.002 || self.energy > 0.002
    }

    pub fn uniforms(&self) -> AuroraUniforms {
        uniforms_for(self.flow, self.beat, self.energy, self.crossfade)
    }

    /// CPU evaluation matching `bubble.wgsl` pixel-for-pixel (for macOS / headless use).
    pub fn render_field(&self, columns: usize, rows: usize) -> Vec<u8> {
        let u = self.uniforms();
        render_field_with(
            &u,
            &self.current_blur,
            self.previous_blur.as_deref(),
            columns,
            rows,
        )
    }

    /// CPU 2D Gaussian rounded-box cover backlight matching `bubble.wgsl`.
    /// Outputs `side × side` top-row-first premultiplied RGBA bytes (`rgb <= a`).
    pub fn render_cover_glow(&self, side: usize, has_cover: bool) -> Vec<u8> {
        render_cover_glow_impl(
            &self.current_blur,
            self.previous_blur.as_deref(),
            smoothstep(0.0, 1.0, self.crossfade),
            side,
            has_cover,
            self.beat,
            self.energy,
        )
    }
}

fn uniforms_for(flow: f32, beat: f32, energy: f32, crossfade: f32) -> AuroraUniforms {
    let f = if flow.is_finite() { flow } else { 0.0 };
    let b = if beat.is_finite() {
        beat.clamp(0.0, 2.0)
    } else {
        0.0
    };
    let e = if energy.is_finite() {
        energy.clamp(0.0, 2.0)
    } else {
        0.0
    };
    let x = if crossfade.is_finite() {
        crossfade.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let (s, c) = (f * 0.45).sin_cos();
    let zoom = 1.85 / (1.0 + 0.045 * b + 0.025 * e);
    AuroraUniforms {
        state: [f, b, e, x],
        vortex_a: [c, s, zoom, 0.0],
        vortex_b: [0.0; 4],
        drift: [
            0.06 * (f * 0.35).sin(),
            0.05 * (f * 0.31 + 0.8).cos(),
            0.0,
            0.22 * b + 0.08 * e,
        ],
    }
}

fn validated_blur(blur_rgba: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if blur_rgba.len() == BLUR_SIDE * BLUR_SIDE * 4 {
        std::borrow::Cow::Borrowed(blur_rgba)
    } else {
        std::borrow::Cow::Owned(neutral_blur())
    }
}

fn render_field_with(
    u: &AuroraUniforms,
    curr: &[u8],
    prev: Option<&[u8]>,
    columns: usize,
    rows: usize,
) -> Vec<u8> {
    let columns = columns.max(2);
    let rows = rows.max(2);
    let fade = smoothstep(0.0, 1.0, u.state[3]);
    let mut out = vec![0u8; columns * rows * 4];
    for y in 0..rows {
        let v_coord = y as f32 / (rows - 1) as f32;
        for x in 0..columns {
            let u_coord = x as f32 / (columns - 1) as f32;
            let rgb = evaluate_uv([u_coord, v_coord], u, curr, prev, fade);
            let offset = (y * columns + x) * 4;
            out[offset] = (rgb[0] * 255.0 + 0.5) as u8;
            out[offset + 1] = (rgb[1] * 255.0 + 0.5) as u8;
            out[offset + 2] = (rgb[2] * 255.0 + 0.5) as u8;
            out[offset + 3] = 255;
        }
    }
    out
}

/// Stateless fluid aurora field evaluation (safe on platforms without `Instant::now`, e.g. WASM).
pub fn render_field_at(
    blur_rgba: &[u8],
    columns: usize,
    rows: usize,
    flow: f32,
    beat: f32,
    energy: f32,
) -> Vec<u8> {
    let curr = validated_blur(blur_rgba);
    let u = uniforms_for(flow, beat, energy, 1.0);
    render_field_with(&u, &curr, None, columns, rows)
}

/// Stateless 2D Gaussian rounded-box cover backlight (premultiplied RGBA, safe without `Instant::now`).
pub fn render_cover_glow_at(
    blur_rgba: &[u8],
    side: usize,
    has_cover: bool,
    beat: f32,
    energy: f32,
) -> Vec<u8> {
    let curr = validated_blur(blur_rgba);
    let b = if beat.is_finite() {
        beat.clamp(0.0, 2.0)
    } else {
        0.0
    };
    let e = if energy.is_finite() {
        energy.clamp(0.0, 2.0)
    } else {
        0.0
    };
    render_cover_glow_impl(&curr, None, 1.0, side, has_cover, b, e)
}

fn render_cover_glow_impl(
    curr: &[u8],
    prev: Option<&[u8]>,
    fade: f32,
    side: usize,
    has_cover: bool,
    beat: f32,
    energy: f32,
) -> Vec<u8> {
    let side = side.max(2);
    let half = [32.0_f32, 32.0_f32];
    let radius = 14.0_f32;
    let span = 64.0_f32 + 26.0_f32 * 2.0;

    let sigma_inner = 3.2 + 0.6 * energy + 1.2 * beat;
    let sigma_outer = 6.8 + 1.1 * energy + 1.9 * beat;
    let inner_w = 0.16 + 0.06 * energy + 0.18 * beat;
    let outer_w = 0.16 + 0.08 * energy + 0.16 * beat;
    let no_cover_scale = if has_cover { 1.0 } else { 0.45 };

    let mut out = vec![0u8; side * side * 4];
    for y in 0..side {
        let py = ((y as f32 + 0.5) / side as f32 - 0.5) * span;
        for x in 0..side {
            let px = ((x as f32 + 0.5) / side as f32 - 0.5) * span;
            let d_cover = sd_rounded_box([px, py], half, radius);
            if d_cover < -4.0 {
                continue;
            }
            let inner = (rounded_box_blur([px, py], half, radius, sigma_inner) * 2.0).min(1.0);
            let outer = (rounded_box_blur([px, py], half, radius, sigma_outer) * 2.0).min(1.0);
            let quad_fade = 1.0 - smoothstep(18.0, 25.5, d_cover.max(0.0));
            let halo_a = ((1.0 - (1.0 - inner * inner_w) * (1.0 - outer * outer_w))
                * quad_fade
                * no_cover_scale)
                .clamp(0.0, 0.65);
            if halo_a <= 0.001 {
                continue;
            }

            let halo_uv = [
                (0.5 + (px / 64.0) * 0.55).clamp(0.06, 0.94),
                (0.5 + (py / 64.0) * 0.55).clamp(0.06, 0.94),
            ];
            let halo_lin = sample_crossfaded_linear(curr, prev, halo_uv, fade);
            let halo_vivid = boost_vibrance(halo_lin, 0.95);
            let halo_peak = halo_vivid[0]
                .max(halo_vivid[1])
                .max(halo_vivid[2])
                .max(1e-4);
            let hot = inner * (0.14 + 0.16 * beat);
            let gain = (0.72 + 0.22 * beat) / halo_peak;

            let a_u8 = (halo_a * 255.0 + 0.5) as u8;
            let off = (y * side + x) * 4;
            for c in 0..3 {
                let lit = (halo_vivid[c] * gain * (1.0 - hot) + hot).clamp(0.0, 1.0);
                let srgb = linear_to_srgb(lit).clamp(0.0, 1.0);
                out[off + c] = ((srgb * halo_a * 255.0 + 0.5) as u8).min(a_u8);
            }
            out[off + 3] = a_u8;
        }
    }
    out
}

fn sample_crossfaded_linear(curr: &[u8], prev: Option<&[u8]>, uv: [f32; 2], fade: f32) -> [f32; 3] {
    let mut lin = sample_srgb(curr, uv).map(srgb_to_linear);
    if let Some(prev) = prev
        && fade < 1.0
    {
        let prev_lin = sample_srgb(prev, uv).map(srgb_to_linear);
        for c in 0..3 {
            lin[c] = prev_lin[c] + (lin[c] - prev_lin[c]) * fade;
        }
    }
    lin
}

fn boost_vibrance(lin: [f32; 3], amount: f32) -> [f32; 3] {
    let luma = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
    let max_c = lin[0].max(lin[1]).max(lin[2]);
    let min_c = lin[0].min(lin[1]).min(lin[2]);
    let vibrance = 1.0 + amount * (1.0 - (max_c - min_c));
    [
        (luma + (lin[0] - luma) * vibrance).max(0.0),
        (luma + (lin[1] - luma) * vibrance).max(0.0),
        (luma + (lin[2] - luma) * vibrance).max(0.0),
    ]
}

fn sd_rounded_box(p: [f32; 2], b: [f32; 2], r: f32) -> f32 {
    let rr = r.min(b[0]).min(b[1]);
    let qx = p[0].abs() - b[0] + rr;
    let qy = p[1].abs() - b[1] + rr;
    let out_len = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt();
    out_len + qx.max(qy).min(0.0) - rr
}

fn erf_approx(x: f32) -> f32 {
    let s = if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    };
    let a = x.abs();
    let t = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    let t2 = t * t;
    s - s / (t2 * t2)
}

fn rounded_box_blur(p: [f32; 2], half: [f32; 2], radius: f32, sigma: f32) -> f32 {
    let r = radius.min(half[0]).min(half[1]);
    let inv_s2 = 1.0 / (sigma * std::f32::consts::SQRT_2).max(1e-4);
    let y_low = (-half[1]).max(p[1] - 3.2 * sigma);
    let y_high = half[1].min(p[1] + 3.2 * sigma);
    if y_high <= y_low {
        return 0.0;
    }
    let step = (y_high - y_low) * 0.125;
    let inner_x = half[0] - r;
    let inner_y = half[1] - r;
    let mut sum = 0.0_f32;
    for i in 0..8 {
        let y0 = y_low + i as f32 * step;
        let y1 = y0 + step;
        let ym = 0.5 * (y0 + y1);
        let dy = (ym.abs() - inner_y).max(0.0);
        let w = inner_x + (r * r - dy * dy).max(0.0).sqrt();
        let gx = 0.5 * (erf_approx((p[0] + w) * inv_s2) - erf_approx((p[0] - w) * inv_s2));
        let gy = 0.5 * (erf_approx((y1 - p[1]) * inv_s2) - erf_approx((y0 - p[1]) * inv_s2));
        sum += gx * gy;
    }
    sum.clamp(0.0, 1.0)
}

fn evaluate_uv(
    uv: [f32; 2],
    u: &AuroraUniforms,
    curr: &[u8],
    prev: Option<&[u8]>,
    fade: f32,
) -> [f32; 3] {
    let sample_uv = single_rotate(
        uv,
        [u.vortex_a[0], u.vortex_a[1]],
        u.vortex_a[2],
        [u.drift[0], u.drift[1]],
    );
    let lin = sample_crossfaded_linear(curr, prev, sample_uv, fade);
    let vivid = boost_vibrance(lin, 1.25);
    let v_luma = (0.2126 * vivid[0] + 0.7152 * vivid[1] + 0.0722 * vivid[2]).max(1e-4);
    let target_luma = 0.032 + 0.088 * (1.0 - (-v_luma * 2.5).exp());
    let scale = target_luma / v_luma;
    let bloom = u.drift[3];
    vivid.map(|v| {
        let colored = (v * scale).min(0.28);
        let out = colored * (1.0 + bloom * 1.15);
        linear_to_srgb(out.clamp(0.0, 1.0))
    })
}

fn single_rotate(uv: [f32; 2], cs: [f32; 2], zoom: f32, offset: [f32; 2]) -> [f32; 2] {
    let dx = (uv[0] - 0.5) * zoom;
    let dy = (uv[1] - 0.5) * zoom;
    let (c, s) = (cs[0], cs[1]);
    let rx = dx * c - dy * s + 0.5 + offset[0];
    let ry = dx * s + dy * c + 0.5 + offset[1];
    [
        1.0 - (rx.rem_euclid(2.0) - 1.0).abs(),
        1.0 - (ry.rem_euclid(2.0) - 1.0).abs(),
    ]
}

fn sample_srgb(tex: &[u8], uv: [f32; 2]) -> [f32; 3] {
    let side = BLUR_SIDE as f32;
    let x = (uv[0] * side - 0.5).clamp(0.0, side - 1.0);
    let y = (uv[1] * side - 0.5).clamp(0.0, side - 1.0);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(BLUR_SIDE - 1);
    let y1 = (y0 + 1).min(BLUR_SIDE - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let at = |ix: usize, iy: usize| {
        let off = (iy * BLUR_SIDE + ix) * 4;
        [
            tex[off] as f32 / 255.0,
            tex[off + 1] as f32 / 255.0,
            tex[off + 2] as f32 / 255.0,
        ]
    };
    let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    std::array::from_fn(|c| {
        let top = p00[c] + (p10[c] - p00[c]) * fx;
        let bottom = p01[c] + (p11[c] - p01[c]) * fx;
        top + (bottom - top) * fy
    })
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn follow(value: &mut f32, target: f32, dt: f32, rate: f32) {
    *value += (target - *value) * (1.0 - (-dt * rate).exp());
}

/// Bilinear cover-fit to `128×128` followed by a 3-pass O(N) box blur (`radius = 12`).
pub fn blur_cover(source: &[u8], width: u32, height: u32) -> Vec<u8> {
    if width == 0 || height == 0 || source.len() < (width as usize * height as usize * 4) {
        return neutral_blur();
    }
    let scale = (BLUR_SIDE as f32 / width as f32).max(BLUR_SIDE as f32 / height as f32);
    let off_x = (width as f32 - BLUR_SIDE as f32 / scale) * 0.5;
    let off_y = (height as f32 - BLUR_SIDE as f32 / scale) * 0.5;

    let mut buf = vec![[0.0_f32; 3]; BLUR_SIDE * BLUR_SIDE];
    for row in 0..BLUR_SIDE {
        for col in 0..BLUR_SIDE {
            let x = (off_x + (col as f32 + 0.5) / scale - 0.5).clamp(0.0, (width - 1) as f32);
            let y = (off_y + (row as f32 + 0.5) / scale - 0.5).clamp(0.0, (height - 1) as f32);
            let (x0, y0) = (x.floor() as u32, y.floor() as u32);
            let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let at = |px: u32, py: u32| {
                let off = ((py * width + px) * 4) as usize;
                [
                    source[off] as f32 / 255.0,
                    source[off + 1] as f32 / 255.0,
                    source[off + 2] as f32 / 255.0,
                ]
            };
            let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
            buf[row * BLUR_SIDE + col] = std::array::from_fn(|c| {
                let top = p00[c] + (p10[c] - p00[c]) * fx;
                let bottom = p01[c] + (p11[c] - p01[c]) * fx;
                top + (bottom - top) * fy
            });
        }
    }

    // Lift near-black cover regions into a deep theme floor so dark photos/borders
    // become clean cover-tinted glass instead of dirty black blotches.
    let mut sum = [0.0_f32; 3];
    let mut total_w = 0.0_f32;
    for px in &buf {
        let luma = 0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2];
        let sat = px[0].max(px[1]).max(px[2]) - px[0].min(px[1]).min(px[2]);
        let w = smoothstep(0.06, 0.25, luma) * (0.25 + sat * 2.5);
        sum[0] += px[0] * w;
        sum[1] += px[1] * w;
        sum[2] += px[2] * w;
        total_w += w;
    }
    let theme = if total_w > 1e-3 {
        [sum[0] / total_w, sum[1] / total_w, sum[2] / total_w]
    } else {
        [0.24, 0.28, 0.36]
    };
    let floor = [
        (theme[0] * 0.52).max(0.14),
        (theme[1] * 0.52).max(0.14),
        (theme[2] * 0.52).max(0.16),
    ];
    for px in &mut buf {
        let luma = 0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2];
        let keep = smoothstep(0.04, 0.30, luma);
        for c in 0..3 {
            px[c] = floor[c] + (px[c] - floor[c]) * keep;
        }
    }

    let mut scratch = vec![[0.0_f32; 3]; BLUR_SIDE];
    let mut line = vec![[0.0_f32; 3]; BLUR_SIDE];
    for _ in 0..3 {
        for row in 0..BLUR_SIDE {
            let slice = &mut buf[row * BLUR_SIDE..(row + 1) * BLUR_SIDE];
            blur_1d(slice, &mut scratch, BLUR_RADIUS);
            slice.copy_from_slice(&scratch);
        }
        for col in 0..BLUR_SIDE {
            for row in 0..BLUR_SIDE {
                line[row] = buf[row * BLUR_SIDE + col];
            }
            blur_1d(&line, &mut scratch, BLUR_RADIUS);
            for row in 0..BLUR_SIDE {
                buf[row * BLUR_SIDE + col] = scratch[row];
            }
        }
    }

    let mut out = vec![0u8; BLUR_SIDE * BLUR_SIDE * 4];
    for (i, rgb) in buf.iter().enumerate() {
        let off = i * 4;
        out[off] = (rgb[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        out[off + 1] = (rgb[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        out[off + 2] = (rgb[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        out[off + 3] = 255;
    }
    out
}

fn blur_1d(src: &[[f32; 3]], dst: &mut [[f32; 3]], radius: isize) {
    let n = src.len() as isize;
    let window = (radius * 2 + 1) as f32;
    let mut sum = [0.0_f32; 3];
    for k in -radius..=radius {
        let px = src[k.clamp(0, n - 1) as usize];
        sum[0] += px[0];
        sum[1] += px[1];
        sum[2] += px[2];
    }
    for i in 0..n {
        dst[i as usize] = [sum[0] / window, sum[1] / window, sum[2] / window];
        let add = src[(i + radius + 1).clamp(0, n - 1) as usize];
        let sub = src[(i - radius).clamp(0, n - 1) as usize];
        sum[0] += add[0] - sub[0];
        sum[1] += add[1] - sub[1];
        sum[2] += add[2] - sub[2];
    }
}

/// Deep slate-indigo ambient gradient used when no cover is loaded.
pub fn neutral_blur() -> Vec<u8> {
    let mut out = vec![0u8; BLUR_SIDE * BLUR_SIDE * 4];
    for y in 0..BLUR_SIDE {
        let fy = y as f32 / (BLUR_SIDE - 1) as f32;
        for x in 0..BLUR_SIDE {
            let fx = x as f32 / (BLUR_SIDE - 1) as f32;
            let glow = (-((fx - 0.65).powi(2) + (fy - 0.35).powi(2)) * 2.5).exp();
            let r = 0.08 + 0.08 * glow + 0.03 * (1.0 - fy);
            let g = 0.11 + 0.10 * glow + 0.02 * fx;
            let b = 0.18 + 0.17 * glow + 0.05 * (1.0 - fx);
            let off = (y * BLUR_SIDE + x) * 4;
            out[off] = (r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[off + 1] = (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[off + 2] = (b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out[off + 3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drum_onset_raises_pulse_and_advances_flow_monotonically() {
        let mut aurora = Aurora::new();
        let mut now = Instant::now();
        let quiet = Audio::default();
        aurora.advance(now, 0.0, Some(quiet), true);
        let flow0 = aurora.uniforms().state[0];

        let beat = Audio {
            bands: [0.85, 0.5, 0.2],
            flux: 0.7,
            kick: 0.9,
        };
        now += std::time::Duration::from_millis(16);
        aurora.advance(now, 0.8, Some(beat), true);
        let first_frame = aurora.uniforms().state[1];
        assert!(
            first_frame > 0.05 && first_frame < 0.6,
            "attack should rise smoothly without 1-frame snap: {first_frame}"
        );
        for _ in 0..4 {
            now += std::time::Duration::from_millis(16);
            aurora.advance(now, 0.7, Some(beat), true);
        }
        let u = aurora.uniforms();
        assert!(
            u.state[1] > 0.35,
            "expected smooth beat lift: {}",
            u.state[1]
        );
        assert!(u.state[0] > flow0, "flow must advance monotonically");
        assert!(aurora.is_animating());

        // Continuous steady density should settle rather than strobing repeatedly.
        let steady = Audio {
            bands: [0.55, 0.5, 0.4],
            flux: 0.45,
            kick: 0.45,
        };
        for _ in 0..120 {
            now += std::time::Duration::from_millis(16);
            aurora.advance(now, 0.5, Some(steady), true);
        }
        assert!(
            aurora.uniforms().state[1] < 0.05,
            "steady music must not strobe: {}",
            aurora.uniforms().state[1]
        );

        // Verify visible spatial variation and temporal motion within one bubble crop.
        let mut raw = vec![0u8; BLUR_SIDE * BLUR_SIDE * 4];
        for y in 0..BLUR_SIDE {
            for x in 0..BLUR_SIDE {
                let off = (y * BLUR_SIDE + x) * 4;
                let left = x < BLUR_SIDE / 2;
                let top = y < BLUR_SIDE / 2;
                let (r, g, b) = match (left, top) {
                    (true, true) => (240, 40, 90),
                    (false, true) => (35, 190, 245),
                    (true, false) => (245, 175, 45),
                    (false, false) => (85, 55, 220),
                };
                raw[off..off + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        aurora.set_cover(Some(Arc::from(blur_cover(
            &raw,
            BLUR_SIDE as u32,
            BLUR_SIDE as u32,
        ))));
        for _ in 0..60 {
            now += std::time::Duration::from_millis(16);
            aurora.advance(now, 0.5, Some(steady), true);
        }
        let sample_slice = |state: &Aurora| -> Vec<[u8; 3]> {
            let u = state.uniforms();
            let fade = smoothstep(0.0, 1.0, u.state[3]);
            let mut pts = Vec::new();
            for iy in 0..3 {
                let v = 0.50 + 0.03 * iy as f32;
                for ix in 0..8 {
                    let uc = 0.16 + 0.045 * ix as f32;
                    let rgb = evaluate_uv(
                        [uc, v],
                        &u,
                        state.current_blur(),
                        state.previous_blur(),
                        fade,
                    );
                    pts.push(rgb.map(|c| (c * 255.0 + 0.5) as u8));
                }
            }
            pts
        };
        let slice_a = sample_slice(&aurora);
        let spatial_span = (0..3)
            .map(|c| {
                let min_v = slice_a.iter().map(|p| p[c]).min().unwrap();
                let max_v = slice_a.iter().map(|p| p[c]).max().unwrap();
                max_v - min_v
            })
            .max()
            .unwrap();
        assert!(
            spatial_span >= 18,
            "bubble spatial contrast too flat: {spatial_span}"
        );

        for _ in 0..90 {
            now += std::time::Duration::from_millis(16);
            aurora.advance(now, 0.7, Some(beat), true);
        }
        let slice_b = sample_slice(&aurora);
        let temporal_diff = slice_a
            .iter()
            .zip(slice_b.iter())
            .flat_map(|(a, b)| (0..3).map(move |c| a[c].abs_diff(b[c])))
            .max()
            .unwrap();
        assert!(
            temporal_diff >= 10,
            "bubble motion too faint over 1.5s: {temporal_diff}"
        );

        // A half-black / half-colored cover must never yield pitch-black dirty patches.
        let mut half_dark = vec![0u8; BLUR_SIDE * BLUR_SIDE * 4];
        for y in 0..BLUR_SIDE {
            for x in 0..BLUR_SIDE {
                let off = (y * BLUR_SIDE + x) * 4;
                if x < BLUR_SIDE / 2 {
                    half_dark[off..off + 4].copy_from_slice(&[0, 0, 0, 255]);
                } else {
                    half_dark[off..off + 4].copy_from_slice(&[70, 150, 240, 255]);
                }
            }
        }
        aurora.set_cover(Some(Arc::from(blur_cover(
            &half_dark,
            BLUR_SIDE as u32,
            BLUR_SIDE as u32,
        ))));
        for _ in 0..60 {
            now += std::time::Duration::from_millis(16);
            aurora.advance(now, 0.3, Some(steady), true);
        }
        let min_peak = sample_slice(&aurora)
            .into_iter()
            .map(|p| p[0].max(p[1]).max(p[2]))
            .min()
            .unwrap();
        assert!(
            min_peak >= 38,
            "dark cover regions should lift cleanly instead of turning pitch black: {min_peak}"
        );
    }

    #[test]
    fn stateless_renderers_match_aurora_at_same_state() {
        let mut raw = vec![0u8; BLUR_SIDE * BLUR_SIDE * 4];
        for (i, px) in raw.chunks_exact_mut(4).enumerate() {
            let x = i % BLUR_SIDE;
            let y = i / BLUR_SIDE;
            px.copy_from_slice(&[(x * 2) as u8, (y * 2) as u8, 190, 255]);
        }
        let blur = blur_cover(&raw, BLUR_SIDE as u32, BLUR_SIDE as u32);
        let mut aurora = Aurora::new();
        aurora.set_cover(Some(Arc::from(blur.clone())));
        let mut now = Instant::now();
        for _ in 0..10 {
            now += std::time::Duration::from_millis(100);
            aurora.advance(now, 0.0, None, false);
        }
        let u = aurora.uniforms();
        assert_eq!(
            render_field_at(&blur, 48, 24, u.state[0], u.state[1], u.state[2]),
            aurora.render_field(48, 24)
        );
        assert_eq!(
            render_cover_glow_at(&blur, 64, true, u.state[1], u.state[2]),
            aurora.render_cover_glow(64, true)
        );
        assert_eq!(
            render_field_at(&[1, 2, 3], 8, 8, 1.0, 0.0, 0.0).len(),
            8 * 8 * 4
        );
    }
}
