//! egui adapter for the shared bubble layout: shaping, timed highlighting and paint.
use crate::lyrics::Line;
use egui::{Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Vec2};
use std::sync::Arc;

pub use amlyric_core::layout::{
    COVER, Direction, GROUP_GAP, HORIZONTAL, Placement, Plan, RADIUS, RELATED_GAP, Role, Scene,
    Surface, TextContent, TextEngine, TextMetrics, Tones, VERTICAL,
};

pub fn shape(
    painter: &Painter,
    text: &str,
    size: f32,
    width: f32,
    hant: bool,
    bold: bool,
    right: bool,
) -> Arc<Galley> {
    let family = match (bold, hant) {
        (true, true) => "amlyric-display-hant",
        (true, false) => "amlyric-display",
        (false, true) => "amlyric-regular-hant",
        (false, false) => "amlyric-regular",
    };
    let mut job = egui::text::LayoutJob::simple(
        text.into(),
        FontId::new(size, FontFamily::Name(family.into())),
        Color32::PLACEHOLDER,
        width,
    );
    job.sections[0].format.line_height = Some(size * 1.4);
    job.halign = if right {
        egui::Align::RIGHT
    } else {
        egui::Align::LEFT
    };
    painter.layout_job(job)
}

fn text_bounds(galley: &Galley) -> Rect {
    galley.rect.union(galley.mesh_bounds)
}

/// Real egui shaping for the shared geometry. Ink bounds are reported as-is so
/// bubbles keep their existing size and optical centring.
pub struct EguiText<'a> {
    painter: &'a Painter,
}
impl<'a> EguiText<'a> {
    pub fn new(painter: &'a Painter) -> Self {
        Self { painter }
    }
}
impl TextEngine for EguiText<'_> {
    fn measure(&self, content: &TextContent) -> TextMetrics {
        let galley = shape(
            self.painter,
            &content.text,
            content.size,
            content.max_width,
            content.hant,
            content.bold,
            content.right,
        );
        let bounds = text_bounds(&galley);
        TextMetrics {
            width: bounds.width(),
            height: bounds.height(),
            lines: galley.rows.len(),
        }
    }
}

/// Byte ranges are those of the original TTML text, including wrapped whitespace.
pub fn highlight_rects(line: &Line, galley: &Galley, ms: i64) -> Vec<Rect> {
    let (start, end, progress) = line.highlight_at(ms);
    let start = line.text[..start].chars().count();
    let end = line.text[..end].chars().count();
    let mut base = 0;
    let mut spans = Vec::new();
    for row in &galley.rows {
        let x = |i: usize| row.glyphs.get(i).map(|g| g.pos.x).unwrap_or(row.size.x);
        let a = start.saturating_sub(base).min(row.glyphs.len());
        let b = end.saturating_sub(base).min(row.glyphs.len());
        spans.push((row.rect(), x(a), x(b)));
        base += row.glyphs.len() + usize::from(row.ends_with_newline);
    }
    let mut remaining = spans.iter().map(|(_, a, b)| (b - a).max(0.0)).sum::<f32>() * progress;
    spans
        .into_iter()
        .filter_map(|(rect, a, b)| {
            let filled = remaining.min((b - a).max(0.0));
            remaining -= filled;
            let width = a + filled;
            (width > 0.0).then(|| Rect::from_min_size(rect.min, Vec2::new(width, rect.height())))
        })
        .collect()
}

fn warm_white(tint: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (250.0 * 0.80 + tint[0] * 255.0 * 0.20) as u8,
        (246.0 * 0.80 + tint[1] * 255.0 * 0.20) as u8,
        (238.0 * 0.80 + tint[2] * 255.0 * 0.20) as u8,
    )
}

pub fn draw(painter: &Painter, scene: &Scene, ms: i64) {
    for surface in &scene.surfaces {
        let Some(content) = &surface.content else {
            continue;
        };
        let galley = shape(
            painter,
            &content.text,
            content.size,
            content.max_width,
            content.hant,
            content.bold,
            content.right,
        );
        let colors = match surface.role {
            Role::Lead => [Color32::from_rgb(190, 204, 197), warm_white(surface.tint)],
            Role::Backing => [
                Color32::from_rgb(174, 191, 178),
                Color32::from_rgb(227, 236, 228),
            ],
            Role::Translation => [Color32::from_rgb(199, 210, 201), Color32::WHITE],
        };
        draw_text(
            painter,
            &galley,
            surface,
            surface.line.as_deref(),
            ms,
            content.right,
            colors,
        );
    }
}

fn draw_text(
    painter: &Painter,
    galley: &Arc<Galley>,
    surface: &Surface,
    line: Option<&Line>,
    ms: i64,
    right: bool,
    colors: [Color32; 2],
) {
    let [dim, bright] = colors;
    let mut painter = painter.clone();
    painter.multiply_opacity(surface.opacity);
    let bounds = text_bounds(galley);
    let x = if right {
        surface.rect.right() - HORIZONTAL - bounds.width()
    } else {
        surface.rect.left() + HORIZONTAL
    };
    let origin = Pos2::new(
        x - bounds.left(),
        surface.rect.center().y - bounds.height() * 0.5 - bounds.top(),
    );
    painter.galley(origin, galley.clone(), dim);
    if let Some(line) = line {
        for rect in highlight_rects(line, galley, ms) {
            painter
                .with_clip_rect(
                    rect.translate(origin.to_vec2())
                        .intersect(painter.clip_rect()),
                )
                .galley(origin, galley.clone(), bright);
        }
    }
}

#[cfg(test)]
mod tests;
