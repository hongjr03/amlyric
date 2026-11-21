//! Canonical 64×64 album cover pixels shared by both platforms for voice tone derivation.
use std::sync::Arc;

pub const SIDE: u32 = 64;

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

    /// Uniform fixture cover for tests and diagnostics.
    pub fn filled(width: u32, height: u32, [r, g, b]: [u8; 3]) -> Self {
        let mut rgba = vec![0; (width * height * 4) as usize];
        for pixel in rgba.as_chunks_mut::<4>().0 {
            *pixel = [r, g, b, 255];
        }
        Self::new(width, height, rgba)
    }
}
