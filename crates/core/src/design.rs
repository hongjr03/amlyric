//! Shared design tokens and proportional geometry rules.
//!
//! Corner radii follow Apple HIG continuous-corner proportions (~22% of the
//! shorter side) with bounded caps for lyric bubbles, sublinear scaling for
//! album artwork, and concentric nesting for inner strokes and nested cards.

// Spatial tokens (logical points).
pub const COVER_SIZE: f32 = 64.0;
pub const COVER_GLOW_PAD: f32 = 26.0;
pub const PAD_X: f32 = 14.0;
pub const PAD_Y: f32 = 8.0;
pub const RELATED_GAP: f32 = 4.0;
pub const GROUP_GAP: f32 = 10.0;
pub const EDGE_MARGIN: f32 = 14.0;
pub const META_MAX_WIDTH: f32 = 180.0;

// Typography tokens (logical points).
pub const LINE_HEIGHT_RATIO: f32 = 1.4;
pub const TYPE_LEAD: f32 = 29.0;
pub const TYPE_BACKING: f32 = 18.0;
pub const TYPE_STATUS: f32 = 16.0;
pub const TYPE_TRANSLATION: f32 = 14.0;
pub const TYPE_BACKING_TRANSLATION: f32 = 12.0;
pub const TYPE_META_TITLE: f32 = 14.0;
pub const TYPE_META_ARTIST: f32 = 13.0;
pub const TYPE_META_ALBUM: f32 = 12.5;

// Corner radius tokens.
pub const CORNER_RATIO: f32 = 0.22;
pub const RADIUS_MIN: f32 = 6.0;
pub const BUBBLE_RADIUS_MAX: f32 = 16.0;
pub const ARTWORK_RADIUS_MAX: f32 = 28.0;
/// Canonical radius at `COVER_SIZE = 64.0` (`(64 * 0.22).round() == 14`).
pub const COVER_RADIUS: f32 = 14.0;

/// Proportional corner radius for lyric, status, and metadata bubbles.
///
/// Scales at `CORNER_RATIO` of the shorter side, clamped to
/// `[RADIUS_MIN, BUBBLE_RADIUS_MAX]` and never exceeding half the shorter side.
pub fn surface_radius(width: f32, height: f32) -> f32 {
    let min_side = width.min(height).max(0.0);
    (min_side * CORNER_RATIO)
        .round()
        .clamp(RADIUS_MIN, BUBBLE_RADIUS_MAX)
        .min(min_side * 0.5)
}

/// Sublinear corner radius for square album artwork across desktop and web.
///
/// Matches the Apple Music cover feel: `64 -> 14`, `88 -> 16`, `176 -> 21`,
/// `280 -> 28`.
pub fn artwork_radius(side: f32) -> f32 {
    let side = side.max(0.0);
    let raw = (side * CORNER_RATIO).min(COVER_RADIUS + (side - COVER_SIZE).max(0.0) * 0.065);
    raw.round()
        .clamp(RADIUS_MIN, ARTWORK_RADIUS_MAX)
        .min(side * 0.5)
}

/// Concentric radius for a container nested inside an outer rounded container.
pub fn concentric_radius(outer_radius: f32, inset: f32) -> f32 {
    (outer_radius - inset).max(RADIUS_MIN)
}

/// Concentric radius for a hairline inner stroke inset from a rounded edge.
pub fn inner_stroke_radius(outer_radius: f32, stroke_inset: f32) -> f32 {
    (outer_radius - stroke_inset).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_radius_scales_proportionally_with_bounds() {
        assert_eq!(surface_radius(300.0, 64.0), 14.0);
        assert_eq!(surface_radius(300.0, 98.0), 16.0);
        assert_eq!(surface_radius(220.0, 42.0), 9.0);
        assert_eq!(surface_radius(180.0, 36.0), 8.0);
        assert_eq!(surface_radius(10.0, 10.0), 5.0);
        assert_eq!(surface_radius(0.0, 20.0), 0.0);
    }

    #[test]
    fn artwork_radius_uses_sublinear_scale() {
        assert_eq!(artwork_radius(64.0), 14.0);
        assert_eq!(artwork_radius(88.0), 16.0);
        assert_eq!(artwork_radius(176.0), 21.0);
        assert_eq!(artwork_radius(280.0), 28.0);
        assert_eq!(artwork_radius(400.0), 28.0);
        assert_eq!(artwork_radius(8.0), 4.0);
    }

    #[test]
    fn concentric_helpers_respect_minimums() {
        assert_eq!(concentric_radius(28.0, 16.0), 12.0);
        assert_eq!(concentric_radius(14.0, 12.0), RADIUS_MIN);
        assert_eq!(inner_stroke_radius(14.0, 0.5), 13.5);
        assert_eq!(inner_stroke_radius(1.0, 0.5), 1.0);
    }
}
