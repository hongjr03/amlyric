//! Cover pixels and the four spatial swatches every platform reads.
//!
//! The platform downsamples the client's artwork to [`SIDE`]×[`SIDE`] RGBA once
//! per track. Palette, voice tones and the mesh all consume the same bytes, so
//! one cover produces one set of colours on Windows and macOS alike.
use std::sync::Arc;

pub const SIDE: u32 = 64;

pub const NEUTRAL: [[f32; 3]; 4] = [
    [0.14, 0.18, 0.21],
    [0.19, 0.20, 0.22],
    [0.13, 0.17, 0.19],
    [0.20, 0.17, 0.18],
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    pub width: u32,
    pub height: u32,
    /// Unmultiplied sRGB, row-major.
    pub rgba: Arc<[u8]>,
}
impl Cover {
    pub fn new(width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> Self {
        let rgba = rgba.into();
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        Self {
            width,
            height,
            rgba,
        }
    }
    /// Uniform fixture cover; also handy for tests and diagnostics.
    pub fn filled(width: u32, height: u32, [r, g, b]: [u8; 3]) -> Self {
        let mut rgba = vec![0; (width * height * 4) as usize];
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[r, g, b, 255]);
        }
        Self::new(width, height, rgba)
    }
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[offset],
            self.rgba[offset + 1],
            self.rgba[offset + 2],
            self.rgba[offset + 3],
        ]
    }
}

/// Position-aware averages keep the cover's composition and monochrome covers.
/// A little chroma weighting avoids white typography dominating a coloured cover.
pub fn palette(cover: &Cover) -> [[f32; 3]; 4] {
    let mut result = NEUTRAL;
    for (quadrant, output) in result.iter_mut().enumerate() {
        let mut sum = [0.0; 3];
        let mut weight = 0.0;
        for y in 0..cover.height {
            for x in 0..cover.width {
                if usize::from(x >= cover.width / 2) + 2 * usize::from(y >= cover.height / 2)
                    != quadrant
                {
                    continue;
                }
                let [r, g, b, a] = cover.pixel(x, y);
                let rgb = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
                let chroma = rgb.iter().copied().fold(0.0, f32::max)
                    - rgb.iter().copied().fold(1.0, f32::min);
                let w = (0.4 + chroma) * a as f32 / 255.0;
                for c in 0..3 {
                    sum[c] += rgb[c] * w;
                }
                weight += w;
            }
        }
        if weight > 0.0 {
            let mean = sum.map(|value| value / weight);
            let luma = 0.2126 * mean[0] + 0.7152 * mean[1] + 0.0722 * mean[2];
            // Bound every channel, including on white covers: text always sits on
            // a dark, nearly opaque surface rather than an uncontrolled desktop.
            *output = mean.map(|c| (0.065 + 0.27 * (luma + (c - luma) * 0.85)).clamp(0.045, 0.30));
        }
    }
    result
}

#[cfg(test)]
mod tests;
