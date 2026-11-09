//! Current native artwork acquisition and spatial palette extraction, off the UI thread.
mod cache;
use crate::playback::NativeArtwork;
pub use amlyric_core::cover::NEUTRAL;
use amlyric_core::cover::{Cover as CoverData, palette};
use egui::ColorImage;
use std::{
    io::Cursor,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

#[derive(Clone)]
pub struct Cover {
    /// 128x128 texture for the cover bubble.
    pub image: ColorImage,
    /// Canonical pixels for palette, voice tones and the mesh.
    pub source: CoverData,
    pub palette: [[f32; 3]; 4],
    /// Blurred, cover-fitted artwork used as the shared background field.
    pub field: Option<ColorImage>,
}

/// Field texture size: the 1200x1000 field's aspect, so a bubble samples the
/// artwork without stretching it.
pub const FIELD_SIZE: [usize; 2] = [160, 128];
/// Convert any egui image, for the synthetic visual fixtures.
pub fn source_of(image: &ColorImage) -> CoverData {
    CoverData::new(
        image.size[0] as u32,
        image.size[1] as u32,
        image
            .pixels
            .iter()
            .flat_map(|pixel| pixel.to_srgba_unmultiplied())
            .collect::<Vec<u8>>(),
    )
}

static JOBS: AtomicUsize = AtomicUsize::new(0);

pub struct Artwork {
    key: Option<(String, NativeArtwork)>,
    pending: Option<mpsc::Receiver<Option<Cover>>>,
    pub cover: Option<Cover>,
    retry_at: std::time::Instant,
}
impl Artwork {
    pub fn new() -> Self {
        Self {
            key: None,
            pending: None,
            cover: None,
            retry_at: std::time::Instant::now(),
        }
    }
    pub fn update(&mut self, track: &str, resource: Option<&NativeArtwork>) -> bool {
        let key = resource.map(|key| (track.to_owned(), key.clone()));
        let mut changed = key != self.key;
        if changed {
            self.key = key.clone();
            self.cover = None;
            self.pending = None;
            self.retry_at = std::time::Instant::now();
        }
        if let Some(receiver) = &self.pending {
            match receiver.try_recv() {
                Ok(cover) => {
                    changed = true;
                    self.cover = cover;
                    self.pending = None;
                    self.retry_at = std::time::Instant::now()
                        + std::time::Duration::from_secs(if self.cover.is_some() { 60 } else { 3 });
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && self.cover.is_none()
            && std::time::Instant::now() >= self.retry_at
            && let Some((_, resource)) = key
            && JOBS
                .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |n| {
                    (n < 2).then_some(n + 1)
                })
                .is_ok()
        {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                struct Slot;
                impl Drop for Slot {
                    fn drop(&mut self) {
                        JOBS.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                let _slot = Slot;
                let _ = tx.send(load(&resource));
            });
        }
        changed
    }
}

fn load(resource: &NativeArtwork) -> Option<Cover> {
    decode(&cache::load(resource)?)
}

fn decode(bytes: &[u8]) -> Option<Cover> {
    if bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let full = image::imageops::resize(&decoded, 128, 128, image::imageops::FilterType::Triangle);
    let small = image::imageops::resize(&decoded, 64, 64, image::imageops::FilterType::Triangle);
    let image = ColorImage::from_rgba_unmultiplied([128, 128], full.as_raw());
    let source = CoverData::new(64, 64, small.into_raw());
    let palette = palette(&source);
    let field = amlyric_core::background::artwork_field(
        full.as_raw(),
        128,
        128,
        FIELD_SIZE[0],
        FIELD_SIZE[1],
    );
    Some(Cover {
        image,
        source,
        palette,
        field: Some(ColorImage::from_rgba_unmultiplied(FIELD_SIZE, &field)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;
    #[test]
    #[ignore = "reads the current client's native resources and local library"]
    fn current_native_assets() {
        let executable = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("amlyric.exe");
        let mut client = crate::playback::native::Client::start_executable(executable).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        let snap = loop {
            match client.sample() {
                crate::playback::native::Observation::Snapshot(snap) => break snap,
                crate::playback::native::Observation::Transition
                    if std::time::Instant::now() < deadline => {}
                _ => panic!("no current native song ID"),
            }
        };
        drop(client);
        let id = snap.song_id.unwrap();
        let lyrics = snap.native_lyrics;
        fn backgrounds(line: &crate::lyrics::Line) -> usize {
            usize::from(line.is_background) + line.background.iter().map(backgrounds).sum::<usize>()
        }
        let resource = snap.native_artwork.expect("current native Artwork URI");
        let cover = load(&resource).expect("verified local cover decode");
        println!(
            "{}",
            serde_json::json!({"song_id":id,"cover_size":cover.image.size,"palette":cover.palette,
                "native_lines":lyrics.as_ref().map(|l|l.lines.len()),
                "native_agents":lyrics.as_ref().map(|l|l.agents.len()),
                "native_background_parts":lyrics.as_ref().map(|l|l.lines.iter().map(backgrounds).sum::<usize>())})
        );
    }
    #[test]
    #[ignore = "reads a previously observed native artwork URI from the local cache"]
    fn cached_native_artwork_probe() {
        let uri = std::env::var("AMLYRIC_TEST_ARTWORK_URI")
            .expect("set an exact URI previously copied from native Artwork");
        let key = NativeArtwork::parse(&uri).expect("supported native URI");
        let cover = load(&key).expect("verified cached artwork decode");
        println!(
            "{}",
            serde_json::json!({"library_id":key.library_id,"artwork_id":key.artwork_id,"cover_size":cover.image.size})
        );
    }
    #[test]
    fn obsolete_artwork_job_cannot_restore_a_cover_after_identity_loss() {
        let resource = NativeArtwork {
            library_id: 42,
            artwork_id: "874F2145-5D3F-47ED-81AC-797D092DC321".into(),
        };
        let mut artwork = Artwork::new();
        let (tx, rx) = std::sync::mpsc::channel();
        artwork.key = Some(("native:123:1".into(), resource));
        artwork.pending = Some(rx);
        artwork.cover = Some(Cover {
            image: ColorImage::filled([2, 2], Color32::RED),
            source: CoverData::filled(2, 2, [255, 0, 0]),
            palette: NEUTRAL,
            field: None,
        });
        assert!(artwork.update("", None));
        assert!(artwork.cover.is_none());
        assert!(
            tx.send(Some(Cover {
                image: ColorImage::filled([2, 2], Color32::BLUE),
                source: CoverData::filled(2, 2, [0, 0, 255]),
                palette: NEUTRAL,
                field: None,
            }))
            .is_err()
        );
        assert!(!artwork.update("", None));
        assert!(artwork.cover.is_none());
    }
}
