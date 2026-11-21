//! Apple Music iOS-style beat-reactive fluid artwork background.
//!
//! Instead of extracting four quadrant averages and drawing synthetic blobs + noise,
//! the real album artwork is softly blurred once on track change (`128×128`), swirled
//! through dual counter-rotating vortices and three layered passes, pushed forward
//! monotonically on drum hits, and perceptually vibrance-boosted while keeping white
//! lyric text effortlessly legible.
use crate::spectrum::Audio;
use std::{sync::Arc, time::Instant};

pub const BLUR_SIDE: usize = 128;
const BLUR_RADIUS: isize = 16;
const CROSSFADE_SECONDS: f32 = 0.85;
const ONSET_FLOOR: f32 = 0.03;
const ONSET_REST: f32 = 0.28;
const DRIVE_RELEASE: f32 = 5.5;
const BEAT_ATTACK: f32 = 14.0;
const BEAT_RELEASE: f32 = 2.4;
const ENERGY_ATTACK: f32 = 1.8;
const ENERGY_RELEASE: f32 = 0.9;

/// Shared 64-byte uniform contract consumed identically by `bubble.wgsl` and [`Aurora::render_field`].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuroraUniforms {
    /// `[flow, pulse, energy, crossfade]`
    pub state: [f32; 4],
    /// `[ax, ay, radius_a, angle_a]`
    pub vortex_a: [f32; 4],
    /// `[bx, by, radius_b, angle_b]`
    pub vortex_b: [f32; 4],
    /// `[dx, dy, breathe_inv_scale, bloom]`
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
        let excess = (raw_onset - self.onset_avg * 1.32 - ONSET_FLOOR).max(0.0);
        let strength = (excess / (self.onset_peak * 0.55).max(ONSET_FLOOR)).clamp(0.0, 1.0);

        self.rest = (self.rest - dt).max(0.0);
        if self.rest == 0.0 && strength > 0.08 {
            self.beat_drive = self.beat_drive.max(strength.powf(1.15));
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
        self.flow += dt * (0.11 + self.energy * 0.16 + self.beat * 0.85);
    }

    pub fn is_animating(&self) -> bool {
        self.crossfade < 1.0 || self.beat > 0.002 || self.beat_drive > 0.002 || self.energy > 0.002
    }

    pub fn uniforms(&self) -> AuroraUniforms {
        let f = self.flow;
        let b = self.beat;
        let e = self.energy;
        AuroraUniforms {
            state: [f, b, e, self.crossfade],
            vortex_a: [
                0.5 + 0.20 * (f * 0.38).cos(),
                0.5 + 0.20 * (f * 0.34).sin(),
                0.76,
                1.05 + 0.20 * e,
            ],
            vortex_b: [
                0.5 - 0.20 * (f * 0.27 + 1.2).cos(),
                0.5 - 0.20 * (f * 0.43 + 0.7).sin(),
                0.70,
                -(0.88 + 0.18 * e),
            ],
            drift: [
                0.04 * (f * 0.48).sin(),
                0.04 * (f * 0.39 + 0.8).cos(),
                1.0 / (1.0 + 0.018 * b + 0.015 * e),
                0.045 * b + 0.025 * e,
            ],
        }
    }

    /// CPU evaluation matching `bubble.wgsl` pixel-for-pixel (for macOS / headless use).
    pub fn render_field(&self, columns: usize, rows: usize) -> Vec<u8> {
        let columns = columns.max(2);
        let rows = rows.max(2);
        let u = self.uniforms();
        let fade = smoothstep(0.0, 1.0, u.state[3]);
        let mut out = vec![0u8; columns * rows * 4];
        for y in 0..rows {
            let v_coord = y as f32 / (rows - 1) as f32;
            for x in 0..columns {
                let u_coord = x as f32 / (columns - 1) as f32;
                let rgb = evaluate_uv(
                    [u_coord, v_coord],
                    &u,
                    &self.current_blur,
                    self.previous_blur.as_deref(),
                    fade,
                );
                let offset = (y * columns + x) * 4;
                out[offset] = (rgb[0] * 255.0 + 0.5) as u8;
                out[offset + 1] = (rgb[1] * 255.0 + 0.5) as u8;
                out[offset + 2] = (rgb[2] * 255.0 + 0.5) as u8;
                out[offset + 3] = 255;
            }
        }
        out
    }
}

fn evaluate_uv(
    uv: [f32; 2],
    u: &AuroraUniforms,
    curr: &[u8],
    prev: Option<&[u8]>,
    fade: f32,
) -> [f32; 3] {
    let uv_b = [
        (uv[0] - 0.5) * u.drift[2] + 0.5 + u.drift[0],
        (uv[1] - 0.5) * u.drift[2] + 0.5 + u.drift[1],
    ];
    let w = swirl(
        swirl(
            uv_b,
            [u.vortex_a[0], u.vortex_a[1]],
            u.vortex_a[2],
            u.vortex_a[3],
        ),
        [u.vortex_b[0], u.vortex_b[1]],
        u.vortex_b[2],
        u.vortex_b[3],
    );
    let flow = u.state[0];
    let uv1 = rotate_scale(w, flow * 0.19, 0.86, [u.drift[0] * 0.6, u.drift[1] * 0.6]);
    let uv2 = rotate_scale(
        w,
        -flow * 0.13 + 1.05,
        0.74,
        [-u.drift[1] * 0.8, u.drift[0] * 0.8],
    );
    let uv3 = rotate_scale(
        w,
        flow * 0.08 - 2.1,
        0.65,
        [u.drift[1] * 0.5, -u.drift[0] * 0.5],
    );

    let sample_layers = |tex: &[u8]| {
        let c1 = sample_srgb(tex, uv1);
        let c2 = sample_srgb(tex, uv2);
        let c3 = sample_srgb(tex, uv3);
        let mixed = [
            c1[0] * 0.45 + c2[0] * 0.35 + c3[0] * 0.20,
            c1[1] * 0.45 + c2[1] * 0.35 + c3[1] * 0.20,
            c1[2] * 0.45 + c2[2] * 0.35 + c3[2] * 0.20,
        ];
        mixed.map(srgb_to_linear)
    };

    let mut lin = sample_layers(curr);
    if let Some(prev) = prev
        && fade < 1.0
    {
        let prev_lin = sample_layers(prev);
        for c in 0..3 {
            lin[c] = prev_lin[c] + (lin[c] - prev_lin[c]) * fade;
        }
    }

    let luma = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
    let max_c = lin[0].max(lin[1]).max(lin[2]);
    let min_c = lin[0].min(lin[1]).min(lin[2]);
    let sat = max_c - min_c;
    let vibrance = 1.0 + 0.85 * (1.0 - sat);
    let vivid = [
        (luma + (lin[0] - luma) * vibrance).max(0.0),
        (luma + (lin[1] - luma) * vibrance).max(0.0),
        (luma + (lin[2] - luma) * vibrance).max(0.0),
    ];
    let v_luma = (0.2126 * vivid[0] + 0.7152 * vivid[1] + 0.0722 * vivid[2]).max(1e-4);
    let target_luma = 0.016 + 0.052 * (1.0 - (-v_luma * 3.0).exp());
    let scale = target_luma / v_luma;
    let bloom = u.drift[3];
    vivid.map(|v| {
        let colored = (v * scale).min(0.16);
        let out = colored * (1.0 + bloom * 0.95);
        linear_to_srgb(out.clamp(0.0, 1.0))
    })
}

fn swirl(p: [f32; 2], c: [f32; 2], radius: f32, angle: f32) -> [f32; 2] {
    let dx = p[0] - c[0];
    let dy = p[1] - c[1];
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < radius {
        let k = 1.0 - dist / radius;
        let (s, co) = (angle * k * k).sin_cos();
        [c[0] + dx * co - dy * s, c[1] + dx * s + dy * co]
    } else {
        p
    }
}

fn rotate_scale(p: [f32; 2], angle: f32, scale: f32, offset: [f32; 2]) -> [f32; 2] {
    let dx = p[0] - 0.5;
    let dy = p[1] - 0.5;
    let (s, c) = angle.sin_cos();
    let rx = (dx * c - dy * s) * scale + 0.5 + offset[0];
    let ry = (dx * s + dy * c) * scale + 0.5 + offset[1];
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
    }
}
