//! egui upload and paint for the shared cover-coloured flow.
use super::layout::RADIUS;
use amlyric_core::background as core;
use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle};
use std::time::Instant;

/// Everything the mesh needs about one bubble surface.
#[derive(Clone, Copy)]
pub struct Surface {
    pub opacity: f32,
    pub subordinate: bool,
    pub tint: [f32; 3],
    pub mesh: f32,
}

pub struct Background {
    state: core::Background,
    texture: Option<TextureHandle>,
}
impl Default for Background {
    fn default() -> Self {
        Self {
            state: core::Background::default(),
            texture: None,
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
        self.state.advance(
            Instant::now(),
            palette,
            level,
            bands.map(|bands| bands.visual()),
            playing,
        );
        let image = ColorImage::from_rgba_unmultiplied(
            [64, 24],
            &core::mesh(self.state.palette(), self.state.flow(), 64, 24),
        );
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
