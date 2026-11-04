//! The native Player fields shared by acquisition, lyric state and rendering.
use std::{sync::Arc, time::Instant};

#[derive(Clone)]
pub struct Snap {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    /// Existing client position cache; no verified field-update timestamp.
    pub raw_ms: i64,
    /// Receipt time on the local monotonic clock.
    pub sampled_at: Instant,
    pub playing: bool,
    pub song_id: Option<String>,
    pub queue_id: Option<String>,
    pub native_lyrics: Option<Arc<crate::ttml::Lyrics>>,
}
