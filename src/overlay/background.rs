//! egui upload and paint for the shared cover-coloured flow.
use super::layout::RADIUS;
use amlyric_core::background as core;
use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, Vec2};
use std::time::Instant;

/// Everything the mesh needs about one bubble surface.
#[derive(Clone, Copy)]
pub struct Surface {
    pub opacity: f32,
    pub subordinate: bool,
    pub tint: [f32; 3],
    pub mesh: f32,
}

/// Blurred artwork for the current track, used instead of the palette mesh.
pub struct ArtworkField<'a> {
    pub track: &'a str,
    pub image: &'a ColorImage,
}

pub struct Inputs<'a> {
    pub palette: [[f32; 3]; 4],
    pub level: f32,
    pub audio: Option<core::Audio>,
    pub playing: bool,
    pub artwork: Option<ArtworkField<'a>>,
    /// The GPU field, when the platform has one. Without it the palette flow is
    /// rendered on the CPU at `core::MESH` resolution (macOS, headless tests).
    pub gpu: Option<&'a super::render::Field>,
}

#[derive(Default)]
pub struct Background {
    state: core::Background,
    /// Blurred artwork for the current track, uploaded once.
    field: Option<TextureHandle>,
    /// CPU palette flow, rebuilt every frame; used where there is no GPU field.
    wash: Option<TextureHandle>,
    /// GPU palette flow, rendered into its own texture every frame.
    gpu_wash: Option<egui::TextureId>,
    /// Track the uploaded artwork field belongs to.
    field_track: Option<String>,
}
impl Background {
    pub fn update(&mut self, painter: &Painter, inputs: Inputs<'_>) {
        self.state.advance(
            Instant::now(),
            inputs.palette,
            inputs.level,
            inputs.audio,
            inputs.playing,
        );
        // The palette flow is rebuilt every frame: it is what moves. The artwork
        // is uploaded once per track and only supplies texture and colour.
        match inputs.gpu {
            Some(field) => {
                field.render(&self.state.look(), self.state.palette());
                self.gpu_wash = Some(field.id());
                self.wash = None;
            }
            None => {
                let [columns, rows] = core::MESH;
                let wash = ColorImage::from_rgba_unmultiplied(
                    [columns, rows],
                    &core::mesh(self.state.palette(), &self.state.look(), columns, rows),
                );
                upload(painter, &mut self.wash, "palette-flow", wash);
                self.gpu_wash = None;
            }
        }
        match inputs.artwork {
            Some(artwork) => {
                if self.field_track.as_deref() != Some(artwork.track) {
                    upload(
                        painter,
                        &mut self.field,
                        "artwork-field",
                        artwork.image.clone(),
                    );
                    self.field_track = Some(artwork.track.to_owned());
                }
            }
            None => {
                self.field = None;
                self.field_track = None;
            }
        }
    }
    /// Current sampling transform, shared by every bubble.
    pub fn view(&self) -> core::View {
        self.state.look().view()
    }
    pub fn paint_surface(
        &self,
        painter: &Painter,
        rect: Rect,
        field: Rect,
        style: Surface,
        view: core::View,
    ) {
        let wash = self
            .gpu_wash
            .or_else(|| self.wash.as_ref().map(|texture| texture.id()));
        if self.field.is_none() && wash.is_none() {
            return;
        }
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
        // Slow zoom and drift of the sampled window: the field itself is static
        // per track, so this is what the eye reads as motion.
        let uv = sample_window(uv, view);
        // The artwork supplies texture; the palette flow is layered over it so a
        // static cover still moves.
        let mut painter = painter.clone();
        let wash_opacity = if self.field.is_some() { 0.45 } else { 1.0 };
        if let Some(field) = &self.field {
            let mut layer = painter.clone();
            layer.multiply_opacity(style.opacity);
            layer.add(
                egui::epaint::RectShape::filled(
                    rect,
                    egui::CornerRadius::same(RADIUS as u8),
                    Color32::WHITE,
                )
                .with_texture(field.id(), uv),
            );
        }
        if let Some(wash_texture) = wash {
            painter.multiply_opacity(style.opacity * wash_opacity);
            painter.add(
                egui::epaint::RectShape::filled(
                    rect,
                    egui::CornerRadius::same(RADIUS as u8),
                    Color32::WHITE,
                )
                .with_texture(wash_texture, uv),
            );
        }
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

fn upload(painter: &Painter, slot: &mut Option<TextureHandle>, name: &str, image: ColorImage) {
    match slot {
        Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
        None => {
            *slot = Some(
                painter
                    .ctx()
                    .load_texture(name, image, egui::TextureOptions::LINEAR),
            );
        }
    }
}

/// Apply the flow's zoom and drift to one bubble's UV window, keeping the window
/// inside the texture so nothing smears off an edge.
fn sample_window(uv: Rect, view: core::View) -> Rect {
    let half = Vec2::new(
        uv.width() / (2.0 * view.zoom[0].max(0.01)),
        uv.height() / (2.0 * view.zoom[1].max(0.01)),
    );
    let inside = |value: f32, half: f32| {
        if half >= 0.5 {
            0.5
        } else {
            value.clamp(half, 1.0 - half)
        }
    };
    Rect::from_center_size(
        Pos2::new(
            inside(uv.center().x + view.drift[0], half.x),
            inside(uv.center().y + view.drift[1], half.y),
        ),
        half * 2.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_sampled_window_zooms_drifts_and_stays_inside_the_texture() {
        let uv = Rect::from_min_max(Pos2::new(0.4, 0.4), Pos2::new(0.6, 0.5));
        let still = core::View {
            zoom: [1.0, 1.0],
            drift: [0.0, 0.0],
        };
        let same = sample_window(uv, still);
        assert!((same.min - uv.min).length() < 1e-6 && (same.max - uv.max).length() < 1e-6);
        let zoomed = sample_window(
            uv,
            core::View {
                zoom: [2.0, 2.0],
                drift: [0.0, 0.0],
            },
        );
        assert!((zoomed.width() - uv.width() / 2.0).abs() < 1e-6);
        assert!((zoomed.center() - uv.center()).length() < 1e-6);
        // Drift cannot push the window past the edge of the texture.
        let pushed = sample_window(
            uv,
            core::View {
                zoom: [1.02, 1.02],
                drift: [5.0, -5.0],
            },
        );
        assert!(pushed.left() >= -1e-6 && pushed.right() <= 1.0 + 1e-6);
        assert!(pushed.top() >= -1e-6 && pushed.bottom() <= 1.0 + 1e-6);
    }
}
