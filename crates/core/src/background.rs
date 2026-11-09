//! Cover-coloured flow driven by audio bands and lyric activity, plus the mesh
//! texture every bubble samples. The platform uploads and paints the bytes.
use crate::cover::NEUTRAL;
use std::time::Instant;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Flow {
    phase: f32,
    turn: f32,
    fast: f32,
    body: f32,
    bed: f32,
    variation: f32,
    impulse: f32,
    previous: f32,
    cooldown: f32,
    bands: [f32; 3],
    bass_hit: f32,
    previous_bass: f32,
}
/// Ceiling of the dark band that keeps white lyrics readable.
pub const BAND_TOP: f32 = 0.30;
/// Floor of that band, so a fully dark region is not pure black.
pub const BAND_FLOOR: f32 = 0.035;
/// Blob width multiplier. The field has to vary noticeably across one bubble,
/// not just across the whole 1200x1000 field, or the motion reads as flat.
const SPREAD_SCALE: f32 = 3.5;

/// How the platform samples the shared field: a slow zoom and drift applied to
/// every bubble's UV window. Derived from the same flow state as the mesh, so a
/// paused player freezes both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: [f32; 2],
    pub drift: [f32; 2],
}

fn approach(value: &mut f32, target: f32, dt: f32, rate: f32) {
    *value += (target - *value) * (1.0 - (-dt * rate).exp());
}
impl Flow {
    fn spectral(&mut self, dt: f32, bands: Option<[f32; 3]>, playing: bool) {
        if !playing {
            return;
        }
        let target = bands.unwrap_or([0.0; 3]);
        self.bass_hit *= (-dt * 3.0).exp();
        self.bass_hit = self
            .bass_hit
            .max(((target[0] - self.previous_bass) * 3.0).clamp(0.0, 1.0));
        self.previous_bass = target[0];
        for (value, target) in self.bands.iter_mut().zip(target) {
            let rate = if target > *value { 7.0 } else { 2.4 };
            approach(value, target, dt, rate);
        }
    }
    fn advance(&mut self, dt: f32, level: f32, playing: bool) {
        if !playing {
            return;
        }
        let dt = dt.clamp(0.001, 0.1);
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let change = level - self.previous;
        self.previous = level;
        self.cooldown = (self.cooldown - dt).max(0.0);
        let rate = if level > self.fast { 14.0 } else { 3.5 };
        approach(&mut self.fast, level, dt, rate);
        approach(&mut self.body, level, dt, 1.6);
        approach(&mut self.bed, level, dt, 0.35);
        approach(
            &mut self.variation,
            (change.abs() / dt * 0.12).min(1.0),
            dt,
            2.0,
        );
        self.impulse *= (-dt * 3.2).exp();
        if change > 0.055 && level > self.body + 0.04 && self.cooldown == 0.0 {
            self.impulse = (change * 2.0 + (self.fast - self.body).max(0.0)).min(1.0);
            self.cooldown = 0.18;
        }
        // Sustained level, event density and recent rises control separate axes.
        self.phase = (self.phase
            + dt * (0.28 + self.bed * 0.35 + self.variation * 0.25 + self.bands[1] * 0.5))
            % (std::f32::consts::TAU * 1000.0);
        self.turn =
            (self.turn + dt * (self.variation * 0.12 + self.impulse * 0.9)) % std::f32::consts::TAU;
    }
    fn center(&self, index: usize) -> [f32; 2] {
        let angle = [3.9, 5.5, 2.4, 0.8][index]
            + self.phase * (0.42 + index as f32 * 0.08)
            + self.turn * if index.is_multiple_of(2) { 0.7 } else { -0.55 };
        [
            0.5 + (0.34 + self.body * 0.025 + self.bands[0] * 0.055) * angle.cos(),
            0.5 + (0.32 + self.fast * 0.03 + self.bands[1] * 0.065) * angle.sin(),
        ]
    }

    /// Sampling transform for the field. Zoom stays above one so the window only
    /// ever shrinks inside the texture.
    pub fn view(&self) -> View {
        // Time-driven, not level-driven: a steady level must still move. The
        // artwork field is static per track, so this transform is the whole
        // animation; amplitudes are what makes it readable inside one bubble.
        let breathe = (self.phase * 0.5).sin();
        let zoom =
            1.06 + breathe * 0.05 + self.body * 0.04 + self.bands[0] * 0.08 + self.bass_hit * 0.10;
        View {
            zoom: [
                zoom + self.bands[2] * 0.03 + self.fast * 0.01,
                zoom - self.bands[1] * 0.02,
            ],
            drift: [
                (self.phase * 0.31).cos() * (0.020 + self.bed * 0.012),
                (self.phase * 0.23 + 1.7).sin() * (0.014 + self.variation * 0.010),
            ],
        }
    }
}

/// Smoothed palette + flow state. Time is supplied by the caller so tests can
/// advance it deterministically.
pub struct Background {
    palette: [[f32; 3]; 4],
    flow: Flow,
    frame_at: Instant,
}
impl Default for Background {
    fn default() -> Self {
        Self {
            palette: NEUTRAL,
            flow: Flow::default(),
            frame_at: Instant::now(),
        }
    }
}
impl Background {
    pub fn advance(
        &mut self,
        now: Instant,
        target: [[f32; 3]; 4],
        level: f32,
        bands: Option<[f32; 3]>,
        playing: bool,
    ) {
        let dt = now
            .saturating_duration_since(self.frame_at)
            .as_secs_f32()
            .min(0.1);
        self.frame_at = now;
        for (current, target) in self.palette.iter_mut().zip(target) {
            for c in 0..3 {
                approach(&mut current[c], target[c], dt, 2.0);
            }
        }
        self.flow.spectral(dt, bands, playing);
        self.flow.advance(dt, level, playing);
    }
    pub fn palette(&self) -> [[f32; 3]; 4] {
        self.palette
    }
    pub fn flow(&self) -> &Flow {
        &self.flow
    }
}

/// One 1200×1000 field sampled by every bubble. Four rotated anisotropic
/// Gaussians are weighted-averaged (not added) and clamped into the same dark
/// band that keeps white lyrics readable.
pub fn mesh(palette: [[f32; 3]; 4], flow: &Flow, columns: usize, rows: usize) -> Vec<u8> {
    // Scale the palette into the band as a whole. Clamping each channel instead
    // would saturate every bright swatch and flatten the gradient away.
    let palette = band(palette);
    let centers = std::array::from_fn::<_, 4, _>(|i| flow.center(i));
    let mut out = vec![0u8; columns * rows * 4];
    for y in 0..rows {
        for x in 0..columns {
            let u = x as f32 / (columns - 1) as f32;
            let v = y as f32 / (rows - 1) as f32;
            let warped_u = u
                + (0.018 + flow.variation * 0.02 + flow.bands[2] * 0.045)
                    * (v * std::f32::consts::TAU + flow.phase * 0.8 + flow.turn).sin();
            let warped_v = v
                + (0.035 + flow.impulse * 0.03 + flow.bass_hit * 0.07)
                    * (u * std::f32::consts::TAU * 1.3 - flow.phase * 0.65).sin();
            let mut rgb = [0.0; 3];
            let mut total = 0.0;
            for (i, center) in centers.iter().enumerate() {
                let dx = warped_u - center[0];
                let dy = warped_v - center[1];
                let angle = flow.turn * 0.3 + i as f32 * 0.7;
                let a = dx * angle.cos() - dy * angle.sin();
                let b = dx * angle.sin() + dy * angle.cos();
                let spread = 6.0 + 1.4 * (flow.phase * 0.35 + i as f32).sin() + flow.body * 1.2
                    - flow.impulse * 1.0
                    - flow.bands[0] * 1.2
                    - flow.bass_hit * 1.8;
                let weight = (-(a * a * 1.2 + b * b * 0.65) * spread * SPREAD_SCALE).exp();
                total += weight;
                for (c, value) in rgb.iter_mut().enumerate() {
                    *value += palette[i][c] * weight;
                }
            }
            let offset = (y * columns + x) * 4;
            for (c, value) in (rgb.map(|v| (v / total).clamp(BAND_FLOOR, BAND_TOP)))
                .into_iter()
                .enumerate()
            {
                out[offset + c] = (value * 255.0) as u8;
            }
            out[offset + 3] = 255;
        }
    }
    out
}

/// Scale a palette into the dark band without changing its channel ratios.
fn band(palette: [[f32; 3]; 4]) -> [[f32; 3]; 4] {
    let ceiling = palette
        .iter()
        .flat_map(|color| color.iter())
        .fold(0.0f32, |a, b| a.max(*b));
    if ceiling <= 0.0 {
        return palette;
    }
    let scale = BAND_TOP / ceiling;
    palette.map(|color| color.map(|value| value * scale))
}

/// Blurred, cover-fitted artwork as the shared field texture.
///
/// `source` is row-major unmultiplied sRGB at `width`x`height`. The artwork is
/// cropped to fill `columns`x`rows` (never stretched), box-blurred so it reads
/// as light rather than a picture, and scaled into the dark band.
pub fn artwork_field(
    source: &[u8],
    width: u32,
    height: u32,
    columns: usize,
    rows: usize,
) -> Vec<u8> {
    assert!(width > 0 && height > 0 && columns > 1 && rows > 1);
    assert!(source.len() >= (width as usize * height as usize * 4));
    let scale = (columns as f32 / width as f32).max(rows as f32 / height as f32);
    let offset = [
        (width as f32 - columns as f32 / scale) * 0.5,
        (height as f32 - rows as f32 / scale) * 0.5,
    ];
    let mut pixels = vec![[0.0f32; 3]; columns * rows];
    for row in 0..rows {
        for column in 0..columns {
            let x = offset[0] + (column as f32 + 0.5) / scale - 0.5;
            let y = offset[1] + (row as f32 + 0.5) / scale - 0.5;
            pixels[row * columns + column] = bilinear(source, width, height, x, y);
        }
    }
    let radius = 8i32;
    for _ in 0..2 {
        blur_pass(&mut pixels, columns, rows, radius, true);
        blur_pass(&mut pixels, columns, rows, radius, false);
    }
    // Blurring desaturates and a single bright highlight would drag everything
    // else down, so lift the chroma and normalise by a high percentile instead
    // of the maximum.
    for pixel in &mut pixels {
        let luma = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
        for channel in pixel.iter_mut() {
            *channel = (luma + (*channel - luma) * 1.35).clamp(0.0, 1.0);
        }
    }
    let mut peaks: Vec<f32> = pixels
        .iter()
        .map(|pixel| pixel[0].max(pixel[1]).max(pixel[2]))
        .collect();
    peaks.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let ceiling = peaks[peaks.len() * 9 / 10].max(1e-3);
    let gain = BAND_TOP / ceiling;
    let mut out = vec![0u8; columns * rows * 4];
    for (index, pixel) in pixels.iter().enumerate() {
        let offset = index * 4;
        for (channel, value) in pixel.iter().enumerate() {
            out[offset + channel] = (value * gain)
                .clamp(BAND_FLOOR, BAND_TOP)
                .mul_add(255.0, 0.5) as u8;
        }
        out[offset + 3] = 255;
    }
    out
}

fn bilinear(source: &[u8], width: u32, height: u32, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0.0, (width - 1) as f32);
    let y = y.clamp(0.0, (height - 1) as f32);
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |x: u32, y: u32| {
        let offset = ((y * width + x) * 4) as usize;
        [
            source[offset] as f32 / 255.0,
            source[offset + 1] as f32 / 255.0,
            source[offset + 2] as f32 / 255.0,
        ]
    };
    let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    std::array::from_fn(|c| {
        let top = p00[c] + (p10[c] - p00[c]) * fx;
        let bottom = p01[c] + (p11[c] - p01[c]) * fx;
        top + (bottom - top) * fy
    })
}

/// One separable box-blur pass over the red, green or blue channel.
fn blur_pass(pixels: &mut [[f32; 3]], columns: usize, rows: usize, radius: i32, horizontal: bool) {
    let (outer, inner) = if horizontal {
        (rows, columns)
    } else {
        (columns, rows)
    };
    let mut line = vec![[0.0f32; 3]; inner];
    let window = (radius * 2 + 1) as f32;
    for index in 0..outer {
        for (position, slot) in line.iter_mut().enumerate() {
            let mut sum = [0.0f32; 3];
            for step in -radius..=radius {
                let at = (position as i32 + step).clamp(0, inner as i32 - 1) as usize;
                let pixel = if horizontal {
                    pixels[index * columns + at]
                } else {
                    pixels[at * columns + index]
                };
                for (channel, value) in pixel.iter().enumerate() {
                    sum[channel] += value;
                }
            }
            *slot = sum.map(|value| value / window);
        }
        for (position, value) in line.iter().enumerate() {
            if horizontal {
                pixels[index * columns + position] = *value;
            } else {
                pixels[position * columns + index] = *value;
            }
        }
    }
}

#[cfg(test)]
mod tests;
