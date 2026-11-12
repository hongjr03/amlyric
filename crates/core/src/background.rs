//! Cover-coloured background driven by the beat clock.
//!
//! The visual is a function of a **tempo-locked phase**, not of per-frame
//! springs. That is the structure beat-synced visuals use (VJ software, VJ-style
//! shaders): one dominant period, everything else is a shape on top of it. It is
//! also what keeps the motion calm — a fast layer can only exist at a harmonic
//! of the beat, and there is exactly one of those.
//!
//! ```text
//! analysis (crate::spectrum, crate::beat)      motion (this module)      render
//!   bands[3]  ─────────────────────────────┐
//!   width[3]  ─────────────────────────────┤   one-pole followers   ┌────────────────┐
//!   centroid  ─────────────────────────────┤──▶ Look  ──────────────▶│ CPU mesh       │
//!   novelty   ─────────────────────────────┤   (zoom, drift, spin,  │ (macOS, tests) │
//!   tempo φ   ─────────────────────────────┘    warp, scale, detail,└────────────────┘
//!                                               beat, swell, hue)   ┌────────────────┐
//!                                                                   │ WGSL pass      │
//!                                                                   │ (Windows)      │
//!                                                                   └────────────────┘
//! ```
//!
//! Both renderers read the same [`Look`], so the two platforms stay in step the
//! way `MeshRenderer.textureRect` mirrors `sample_window`.
use crate::cover::NEUTRAL;
use crate::spectrum::Analysis;
use std::time::Instant;

/// The packed audio contract: thirteen scalars, all 0…1 except `period`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Audio {
    pub bands: [f32; 3],
    pub width: [f32; 3],
    /// Onset strength, the envelope the tempo is measured from.
    pub flux: f32,
    /// Log-frequency centroid, 0 = dark, 1 = bright.
    pub centroid: f32,
    /// Harmony movement, 0…1.
    pub novelty: f32,
    /// Seconds per beat.
    pub period: f32,
    /// Position inside the beat, 0…1.
    pub phase: f32,
    /// How periodic the envelope is, 0…1.
    pub confidence: f32,
    /// Analysis frame counter, so the motion can tell a new frame from a repeat.
    pub frame: f32,
}
/// Floats in the packed form; the C ABI and the Swift side both use this.
pub const AUDIO_FLOATS: usize = 13;
impl Audio {
    pub fn to_floats(self) -> [f32; AUDIO_FLOATS] {
        [
            self.bands[0],
            self.bands[1],
            self.bands[2],
            self.width[0],
            self.width[1],
            self.width[2],
            self.flux,
            self.centroid,
            self.novelty,
            self.period,
            self.phase,
            self.confidence,
            self.frame,
        ]
    }
    pub fn from_floats(values: &[f32]) -> Option<Self> {
        let values: [f32; AUDIO_FLOATS] = values.get(..AUDIO_FLOATS)?.try_into().ok()?;
        if !values.iter().all(|value| value.is_finite()) {
            return None;
        }
        Some(Self {
            bands: [values[0], values[1], values[2]],
            width: [values[3], values[4], values[5]],
            flux: values[6],
            centroid: values[7],
            novelty: values[8],
            period: values[9],
            phase: values[10],
            confidence: values[11],
            frame: values[12],
        })
    }
}
impl From<Analysis> for Audio {
    fn from(analysis: Analysis) -> Self {
        Self {
            bands: analysis.visual(),
            width: analysis.width(),
            flux: analysis.flux,
            centroid: analysis.centroid,
            novelty: analysis.novelty,
            period: analysis.beat.period,
            phase: analysis.beat.phase,
            confidence: analysis.beat.confidence,
            frame: analysis.frame as f32,
        }
    }
}

/// The sampling transform a bubble applies to the field: a slow zoom and drift
/// of the UV window. Kept as its own type because both platforms sample with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: [f32; 2],
    pub drift: [f32; 2],
}
impl Look {
    pub fn view(&self) -> View {
        View {
            zoom: self.zoom,
            drift: self.drift,
        }
    }
}

/// What the renderers read. Only `beat`, `phase` and the followers move quickly;
/// everything else changes at beat or bar rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub zoom: [f32; 2],
    pub drift: [f32; 2],
    /// Slow orbit of the colour composition, radians.
    pub spin: f32,
    /// Domain-warp amplitude.
    pub warp: f32,
    /// Noise frequency, in features across the field.
    pub scale: f32,
    /// Grain amount, 0…1.
    pub detail: f32,
    /// Decaying envelope on the grid, 0…1.
    pub beat: f32,
    /// Smooth bell over one beat cycle, 0…1.
    pub swell: f32,
    /// Palette rotation, 0…1, committed on bar lines.
    pub hue: f32,
    /// Timbre tint, 0…1.
    pub bright: f32,
    /// Brightness lift on the beat: the one term that reads as a hit without
    /// moving anything.
    pub glow: f32,
    pub bands: [f32; 3],
    pub width: [f32; 3],
}
impl Default for Look {
    fn default() -> Self {
        Self {
            zoom: [1.08, 1.08],
            drift: [0.0, 0.0],
            spin: 0.0,
            warp: 0.015,
            scale: 12.0,
            detail: 0.1,
            beat: 0.0,
            swell: 0.0,
            hue: 0.0,
            bright: 0.5,
            glow: 0.0,
            bands: [0.0; 3],
            width: [0.0; 3],
        }
    }
}
/// Ceiling of the dark band that keeps white lyrics readable.
pub const BAND_TOP: f32 = 0.30;
/// Floor of that band, so a fully dark region is not pure black.
pub const BAND_FLOOR: f32 = 0.035;
/// Blob width multiplier: the field has to vary across one bubble, not just
/// across the whole 1200x1000 field, or the motion reads as flat.
const SPREAD_SCALE: f32 = 3.5;
/// Shared field resolution. A 200x64 bubble covers roughly 21x7 texels of this.
pub const MESH: [usize; 2] = [128, 107];
/// Follower rates: a meter-style attack and a slower release, in 1/s.
const ATTACK: f32 = 12.0;
const RELEASE: f32 = 2.5;
/// The beat envelope decays over this fraction of a beat.
const BEAT_DECAY: f32 = 0.28;
/// Orbits complete every N beats; slower than the eye tracks, so it reads as
/// drift rather than rotation.
const ORBIT_BEATS: f32 = 32.0;
/// Harmony changes are committed on bar lines, not mid-phrase.
const BEATS_PER_BAR: u32 = 4;

/// Apply a follower step toward `target`, fast on the way up and slow on the way
/// down — the envelope follower every audio meter uses.
fn follow(value: &mut f32, target: f32, dt: f32, rate: f32) {
    *value += (target - *value) * (1.0 - (-dt * rate).exp());
}

pub struct Background {
    palette: [[f32; 3]; 4],
    look: Look,
    /// One-pole followers over the analysis.
    bands: [f32; 3],
    width: [f32; 3],
    centroid: f32,
    level: f32,
    /// Harmony event envelope and the novelty accumulated inside the bar.
    novelty: f32,
    bar_novelty: f32,
    /// Beat clock.
    phase: f32,
    period: f32,
    confidence: f32,
    beat_count: u32,
    frame: f32,
    orbit: f32,
    /// Palette rotation, committed on bar lines only.
    hue: f32,
    frame_at: Instant,
}
impl Default for Background {
    fn default() -> Self {
        Self {
            palette: NEUTRAL,
            look: Look::default(),
            bands: [0.0; 3],
            width: [0.0; 3],
            centroid: 0.5,
            level: 0.0,
            novelty: 0.0,
            bar_novelty: 0.0,
            phase: 0.0,
            period: 0.5,
            confidence: 0.0,
            beat_count: 0,
            frame: -1.0,
            orbit: 0.0,
            hue: 0.0,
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
        audio: Option<Audio>,
        playing: bool,
    ) {
        let dt = now
            .saturating_duration_since(self.frame_at)
            .as_secs_f32()
            .min(0.1);
        self.frame_at = now;
        for (current, target) in self.palette.iter_mut().zip(target) {
            for c in 0..3 {
                follow(&mut current[c], target[c], dt, 2.0);
            }
        }
        if !playing {
            return;
        }
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let audio = audio.unwrap_or_default();
        self.follow(&audio, dt, level);
        self.clock(&audio, dt);
        self.look = self.compose();
    }

    /// Envelope followers. Rates are the published meter idiom: fast up, slow
    /// down, so a hit is visible and a decay is not a flicker.
    fn follow(&mut self, audio: &Audio, dt: f32, level: f32) {
        for i in 0..3 {
            let band = audio.bands[i].clamp(0.0, 1.0);
            let rate = if band > self.bands[i] {
                ATTACK
            } else {
                RELEASE
            };
            follow(&mut self.bands[i], band, dt, rate);
            follow(
                &mut self.width[i],
                audio.width[i].clamp(0.0, 1.0),
                dt,
                RELEASE,
            );
        }
        let centroid = audio.centroid.clamp(0.0, 1.0);
        follow(&mut self.centroid, centroid, dt, 3.0);
        follow(&mut self.level, level, dt, RELEASE);
        self.novelty = (self.novelty * (-dt * 1.2).exp()).max(audio.novelty.clamp(0.0, 1.0));
        // Accrued inside the bar and committed on its first beat.
        self.bar_novelty += audio.novelty.clamp(0.0, 1.0) * dt;
    }

    /// Tempo-locked phase. The analyser owns the PLL; this only extrapolates
    /// between frames and counts bars.
    fn clock(&mut self, audio: &Audio, dt: f32) {
        if audio.frame != self.frame {
            self.frame = audio.frame;
            if audio.period.is_finite() && audio.period > 0.05 {
                // 60–180 BPM, the same range the estimator searches.
                self.period = audio.period.clamp(1.0 / 3.0, 1.0);
            }
            self.confidence = audio.confidence.clamp(0.0, 1.0);
            // Pull toward the measured phase instead of snapping to it.
            let error = shortest(audio.phase.clamp(0.0, 1.0) - self.phase);
            self.phase = (self.phase + 0.5 * error).rem_euclid(1.0);
        } else {
            follow(&mut self.confidence, 0.0, dt, 0.5);
        }
        let before = self.phase;
        self.phase = (self.phase + dt / self.period).rem_euclid(1.0);
        if self.phase < before {
            self.beat_count = self.beat_count.wrapping_add(1);
            if self.beat_count.is_multiple_of(BEATS_PER_BAR) {
                // A bar line is where the harmony may change colour.
                self.hue = (self.hue + self.bar_novelty.min(0.25)) % 1.0;
                self.bar_novelty = 0.0;
            }
        }
        self.orbit = (self.orbit + dt * std::f32::consts::TAU / (self.period * ORBIT_BEATS))
            .rem_euclid(std::f32::consts::TAU);
    }

    fn compose(&self) -> Look {
        let bands = self.bands;
        let centroid = self.centroid;
        // Locked onsets decay from the grid; unlocked audio only breathes.
        let lock = 0.35 + 0.65 * self.confidence;
        let beat = (-self.phase / BEAT_DECAY).exp() * lock;
        let swell = 0.5 - 0.5 * (std::f32::consts::TAU * self.phase).cos();
        let zoom = 1.08 + swell * 0.05 + beat * 0.04 + bands[0] * 0.08 + self.level * 0.05;
        Look {
            zoom: [
                zoom + bands[2] * 0.03,
                zoom - bands[1] * 0.03 - self.width[2] * 0.02,
            ],
            drift: [
                self.orbit.cos() * (0.035 + self.width[1] * 0.020),
                (self.orbit * 0.8 + 1.1).sin() * (0.030 + self.level * 0.015),
            ],
            spin: self.orbit * 0.35,
            warp: 0.015 + bands[2] * 0.020 + beat * 0.030,
            // The field is only 128 texels wide: a 200 px bubble sees ~21 of
            // them, so a feature has to be 4–8 texels (≈40–75 screen px) to read
            // as texture. Anything finer degenerates into per-texel speckle,
            // which is what made the background look dense.
            scale: 26.0 + centroid * 10.0 + bands[2] * 6.0,
            detail: 0.07 + bands[2] * 0.05 + beat * 0.06,
            beat,
            swell,
            hue: self.hue,
            bright: centroid,
            glow: 0.16 * beat,
            bands,
            width: self.width,
        }
    }

    pub fn palette(&self) -> [[f32; 3]; 4] {
        self.palette
    }
    /// The renderer contract: uniforms for the WGSL pass, parameters for the CPU
    /// mesh. Both platforms read the same values.
    pub fn look(&self) -> Look {
        self.look
    }
}

/// Signed distance between two phases, in beats, −0.5…0.5.
fn shortest(delta: f32) -> f32 {
    delta - (delta + 0.5).floor()
}

/// Where the four colour blobs sit, in field space: `[x, y, spread, rotation]`
/// per blob, with the spread already multiplied by [`SPREAD_SCALE`].
///
/// Both renderers read this, so the CPU field and the WGSL field cannot drift
/// apart — the same reason `MeshRenderer.textureRect` mirrors `sample_window`.
pub fn placement(look: &Look) -> [[f32; 4]; 4] {
    std::array::from_fn(|i| {
        let angle = [3.9, 5.5, 2.4, 0.8][i] + look.spin * (1.0 + i as f32 * 0.05);
        let radius = 0.30 + look.bands[0] * 0.10 + look.width[1] * 0.16;
        let spread = (5.0 + look.bands[0] * 1.6 + look.width[1] * 1.1 + look.beat * 0.8
            - look.bands[2] * 0.5)
            .max(2.0)
            * SPREAD_SCALE;
        [
            0.5 + radius * angle.cos(),
            0.5 + radius * angle.sin() * (0.92 - look.width[2] * 0.08),
            spread,
            look.spin * 0.6 + i as f32 * 0.7,
        ]
    })
}

/// The palette clamped into the dark band and rotated by the harmony hue. Also
/// shared by both renderers.
pub fn shaded_palette(palette: [[f32; 3]; 4], look: &Look) -> [[f32; 3]; 4] {
    rotate(band(palette), look.hue)
}

/// One 1200×1000 field: four rotated anisotropic Gaussians, weighted-averaged
/// (not added), then a grain layer and a domain warp, clamped into the dark band
/// that keeps white lyrics readable. This is the CPU renderer; the WGSL pass on
/// Windows reads the same [`Look`], [`placement`] and [`shaded_palette`].
pub fn mesh(palette: [[f32; 3]; 4], look: &Look, columns: usize, rows: usize) -> Vec<u8> {
    // Scale the palette into the band as a whole. Clamping each channel instead
    // would saturate every bright swatch and flatten the gradient away.
    let palette = shaded_palette(palette, look);
    let blobs = placement(look);
    // The warp is separable: u is displaced by a function of v and the other way
    // round, so two short tables replace two sine calls per pixel.
    let warp_u: Vec<f32> = (0..rows)
        .map(|y| {
            let v = y as f32 / (rows - 1) as f32;
            look.warp * (v * std::f32::consts::TAU + look.spin * 1.7).sin()
        })
        .collect();
    let warp_v: Vec<f32> = (0..columns)
        .map(|x| {
            let u = x as f32 / (columns - 1) as f32;
            look.warp * (u * std::f32::consts::TAU * 1.3 - look.spin).sin()
        })
        .collect();
    // Grain scrolls with the orbit: slow, so it reads as texture rather than as
    // motion of its own.
    let scroll = look.spin * 0.6;
    let tilt = (look.bright - 0.5) * 0.12;
    let tint = [1.0 + tilt, 1.0, 1.0 - tilt];

    let mut out = vec![0u8; columns * rows * 4];
    for (y, warp_y) in warp_u.iter().enumerate() {
        for (x, warp_x) in warp_v.iter().enumerate() {
            let warped_u = x as f32 / (columns - 1) as f32 + warp_y;
            let warped_v = y as f32 / (rows - 1) as f32 + warp_x;
            let mut rgb = [0.0; 3];
            let mut total = 0.0;
            for (i, blob) in blobs.iter().enumerate() {
                let dx = warped_u - blob[0];
                let dy = warped_v - blob[1];
                let (sin, cos) = blob[3].sin_cos();
                let a = dx * cos - dy * sin;
                let b = dx * sin + dy * cos;
                let weight = (-(a * a * 1.2 + b * b * 0.65) * blob[2]).exp();
                total += weight;
                for (c, value) in rgb.iter_mut().enumerate() {
                    *value += palette[i][c] * weight;
                }
            }
            let total = total.max(1e-6);
            // One soft octave plus a faint second, stretched horizontally so it
            // reads as slow drift rather than as dots.
            let gx = warped_u * look.scale * 0.6 + scroll;
            let gy = warped_v * look.scale + scroll * 0.6;
            let grain = noise(gx, gy) * 0.85 + noise(gx * 2.1, gy * 2.1) * 0.15;
            let light = (1.0 + look.detail * (grain - 0.5) * 2.0) * (1.0 + look.glow);

            let offset = (y * columns + x) * 4;
            for (c, value) in rgb.iter().enumerate() {
                let base = (value / total) * tint[c];
                out[offset + c] = (base * light)
                    .clamp(BAND_FLOOR, BAND_TOP)
                    .mul_add(255.0, 0.5) as u8;
            }
            out[offset + 3] = 255;
        }
    }
    out
}

/// Bilinear value noise in 0…1. Integer hashing instead of trigonometry keeps a
/// 13.7k-pixel field affordable on the CPU every frame.
fn noise(x: f32, y: f32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(x - x0), smooth(y - y0));
    let (xi, yi) = (x0 as i32, y0 as i32);
    let top = hash(xi, yi) + (hash(xi + 1, yi) - hash(xi, yi)) * fx;
    let bottom = hash(xi, yi + 1) + (hash(xi + 1, yi + 1) - hash(xi, yi + 1)) * fx;
    top + (bottom - top) * fy
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2545_F491);
    h ^= h >> 13;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Rotate which swatch belongs to which blob, so a harmony change recolours the
/// field without changing its shape.
fn rotate(palette: [[f32; 3]; 4], hue: f32) -> [[f32; 3]; 4] {
    let turn = hue.rem_euclid(1.0) * 4.0;
    let first = (turn.floor() as usize) % 4;
    let t = turn.fract();
    std::array::from_fn(|i| {
        let a = palette[(i + first) % 4];
        let b = palette[(i + first + 1) % 4];
        std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
    })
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
