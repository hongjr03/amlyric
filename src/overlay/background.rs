//! Cover-colored flow driven by process-loopback bands and session meter history.
use super::artwork;
use egui::{Color32, Painter, Pos2, Rect};
use std::time::Instant;

pub const RADIUS: f32 = 14.0;

#[derive(Default, Clone, Debug, PartialEq)]
struct Flow {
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
fn approach(value: &mut f32, target: f32, dt: f32, rate: f32) {
    *value += (target - *value) * (1.0 - (-dt * rate).exp());
}
impl Flow {
    fn spectral(&mut self, dt: f32, bands: Option<crate::audio::Bands>, playing: bool) {
        if !playing {
            return;
        }
        let target = bands.map(|b| b.visual()).unwrap_or([0.0; 3]);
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
}

/// Everything the mesh needs about one bubble surface.
#[derive(Clone, Copy)]
pub struct Surface {
    pub opacity: f32,
    pub subordinate: bool,
    pub tint: [f32; 3],
    pub mesh: f32,
}

pub struct Background {
    palette: [[f32; 3]; 4],
    flow: Flow,
    texture: Option<egui::TextureHandle>,
    frame_at: Instant,
}
impl Default for Background {
    fn default() -> Self {
        Self {
            palette: artwork::NEUTRAL,
            flow: Flow::default(),
            texture: None,
            frame_at: Instant::now(),
        }
    }
}
impl Background {
    pub fn update(
        &mut self,
        painter: &Painter,
        palette: [[f32; 3]; 4],
        level: f32,
        bands: Option<crate::audio::Bands>,
        playing: bool,
    ) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.frame_at)
            .as_secs_f32()
            .min(0.1);
        self.frame_at = now;
        for (current, target) in self.palette.iter_mut().zip(palette) {
            for c in 0..3 {
                approach(&mut current[c], target[c], dt, 2.0);
            }
        }
        self.flow.spectral(dt, bands, playing);
        self.flow.advance(dt, level, playing);
        let flow = &self.flow;
        let centers = std::array::from_fn::<_, 4, _>(|i| flow.center(i));
        let columns = 64;
        let rows = 24;
        let mut image = egui::ColorImage::filled([columns, rows], Color32::BLACK);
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
                    let weight = (-(a * a * 1.2 + b * b * 0.65) * spread).exp();
                    total += weight;
                    for (c, value) in rgb.iter_mut().enumerate() {
                        *value += self.palette[i][c] * weight;
                    }
                }
                image.pixels[y * columns + x] =
                    artwork::color(rgb.map(|v| (v / total).clamp(0.035, 0.30)));
            }
        }
        match &mut self.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture = Some(painter.ctx().load_texture(
                    "mesh-background",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
    }
    pub fn paint_surface(&self, painter: &Painter, rect: Rect, field: Rect, style: Surface) {
        let Some(texture) = &self.texture else {
            return;
        };
        // A mesh scale other than 1 samples the same field at a different
        // frequency, so near-monochrome voices differ by texture rather than hue.
        let scale = style.mesh.max(0.5);
        let center = rect.center();
        let uv_point = |p: Pos2| {
            Pos2::new(
                center.x + (p.x - center.x) * scale,
                center.y + (p.y - center.y) * scale,
            )
        };
        let (min, max) = (uv_point(rect.min), uv_point(rect.max));
        let uv = Rect::from_min_max(
            Pos2::new(
                (min.x - field.left()) / field.width().max(1.0),
                (min.y - field.top()) / field.height().max(1.0),
            ),
            Pos2::new(
                (max.x - field.left()) / field.width().max(1.0),
                (max.y - field.top()) / field.height().max(1.0),
            ),
        );
        let mut painter = painter.clone();
        painter.multiply_opacity(style.opacity);
        painter.add(
            egui::epaint::RectShape::filled(
                rect,
                egui::CornerRadius::same(RADIUS as u8),
                Color32::WHITE,
            )
            .with_texture(texture.id(), uv),
        );
        if style.subordinate {
            painter.rect_filled(
                rect,
                egui::CornerRadius::same(RADIUS as u8),
                Color32::from_black_alpha(22),
            );
        }
        if style.tint != [1.0; 3] {
            // A quiet wash in the voice's own cover tone; the mesh stays visible.
            painter.rect_filled(
                rect,
                egui::CornerRadius::same(RADIUS as u8),
                Color32::from_rgba_unmultiplied(
                    (style.tint[0] * 255.0) as u8,
                    (style.tint[1] * 255.0) as u8,
                    (style.tint[2] * 255.0) as u8,
                    92,
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_loudness_in_different_bands_changes_the_flow_geometry() {
        let mut bass = Flow::default();
        let mut treble = Flow::default();
        for _ in 0..100 {
            bass.spectral(
                0.03,
                Some(crate::audio::Bands {
                    rms: [0.1, 0.0, 0.0],
                }),
                true,
            );
            treble.spectral(
                0.03,
                Some(crate::audio::Bands {
                    rms: [0.0, 0.0, 0.1],
                }),
                true,
            );
            bass.advance(0.03, 0.4, true);
            treble.advance(0.03, 0.4, true);
        }
        let displacement = (0..4)
            .map(|i| {
                let a = bass.center(i);
                let b = treble.center(i);
                (a[0] - b[0]).abs() + (a[1] - b[1]).abs()
            })
            .sum::<f32>();
        assert!(displacement > 0.05);
        assert!(bass.bands[0] > 0.5 && treble.bands[2] > 0.5);
        let paused = bass.clone();
        bass.spectral(0.1, Some(crate::audio::Bands::default()), false);
        bass.advance(0.1, 0.0, false);
        assert_eq!(bass, paused);
        for _ in 0..150 {
            bass.spectral(0.03, None, true);
        }
        assert!(bass.bands.iter().all(|level| *level < 0.001));
    }
    #[test]
    fn equal_peak_and_average_with_different_rhythms_produce_different_flow() {
        let mut sustained = Flow::default();
        let mut pulses = Flow::default();
        // Both have a maximum of .8 and average .4 over each eight-sample block.
        for i in 0..400 {
            sustained.advance(0.05, if i % 8 < 4 { 0.8 } else { 0.0 }, true);
            pulses.advance(0.05, if i % 2 == 0 { 0.8 } else { 0.0 }, true);
        }
        sustained.advance(0.05, 0.4, true);
        pulses.advance(0.05, 0.4, true);
        let a = sustained.center(0);
        let b = pulses.center(0);
        assert!((a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 0.03);
    }
    #[test]
    fn a_constant_level_settles_and_pause_freezes_the_entire_flow() {
        let mut flow = Flow::default();
        for _ in 0..200 {
            flow.advance(0.05, 0.7, true);
        }
        assert!(flow.impulse < 0.001 && flow.variation < 0.001);
        let paused = flow.clone();
        for _ in 0..100 {
            flow.advance(0.05, 0.0, false);
        }
        assert_eq!(flow, paused);
        flow.advance(0.05, f32::NAN, true);
        assert!(flow.center(0).iter().all(|value| value.is_finite()));
    }
}
