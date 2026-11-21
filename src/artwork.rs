//! Current native artwork acquisition and blur preparation off the UI thread.
mod cache;
use crate::playback::NativeArtwork;
use amlyric_core::{aurora, cover::Cover as CoverData};
use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

#[derive(Clone)]
pub struct Cover {
    /// 128×128 unmultiplied sRGB RGBA bytes for the cover bubble texture.
    pub rgba_128: Vec<u8>,
    /// 128×128 blurred RGBA bytes for the fluid artwork background.
    pub blur_128: Arc<[u8]>,
    /// Canonical 64×64 pixels for voice tone derivation.
    pub source: CoverData,
}

static JOBS: AtomicUsize = AtomicUsize::new(0);

pub struct Artwork {
    key: Option<(String, NativeArtwork)>,
    pending: Option<mpsc::Receiver<Option<Cover>>>,
    pub cover: Option<Cover>,
    retry_at: std::time::Instant,
    on_loaded: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Artwork {
    pub fn new(on_loaded: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            key: None,
            pending: None,
            cover: None,
            retry_at: std::time::Instant::now(),
            on_loaded,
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
            let wake = self.on_loaded.clone();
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
                if let Some(wake) = wake {
                    wake();
                }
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
    let rgba_128 = full.into_raw();
    let blur_128 = Arc::from(aurora::blur_cover(&rgba_128, 128, 128));
    let source = CoverData::new(64, 64, small.into_raw());
    Some(Cover {
        rgba_128,
        blur_128,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsolete_artwork_job_cannot_restore_a_cover_after_identity_loss() {
        let resource = NativeArtwork {
            library_id: 42,
            artwork_id: "874F2145-5D3F-47ED-81AC-797D092DC321".into(),
        };
        let mut artwork = Artwork::new(None);
        let (tx, rx) = mpsc::channel();
        artwork.key = Some(("native:123:1".into(), resource));
        artwork.pending = Some(rx);
        artwork.cover = Some(Cover {
            rgba_128: vec![255; 128 * 128 * 4],
            blur_128: Arc::from(vec![0u8; aurora::BLUR_SIDE * aurora::BLUR_SIDE * 4]),
            source: CoverData::filled(2, 2, [255, 0, 0]),
        });
        assert!(artwork.update("", None));
        assert!(artwork.cover.is_none());
        assert!(
            tx.send(Some(Cover {
                rgba_128: vec![0; 128 * 128 * 4],
                blur_128: Arc::from(vec![0u8; aurora::BLUR_SIDE * aurora::BLUR_SIDE * 4]),
                source: CoverData::filled(2, 2, [0, 0, 255]),
            }))
            .is_err()
        );
        assert!(!artwork.update("", None));
        assert!(artwork.cover.is_none());
    }
}
