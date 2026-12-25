//! Provider traits for decoupling playback sources and lyric resolvers.
use crate::model::{LyricSource, PlayerSnapshot};
use std::{sync::Arc, time::Instant};

/// One polling observation emitted by a [`PlayerProvider`].
pub enum PlayerEvent {
    Snapshot(Box<PlayerSnapshot>),
    NoItem,
    Transition,
    Unavailable(String),
}

/// Source of track identity, playback state, timeline, and optional embedded lyrics/artwork.
pub trait PlayerProvider: Send {
    /// Stable machine identifier (e.g. `"apple_music"`).
    fn id(&self) -> &'static str;
    /// Human-readable name used for status messages (e.g. `"Apple Music"`).
    fn display_name(&self) -> &'static str;
    /// Polls the player for its latest playback snapshot.
    fn poll(&mut self) -> PlayerEvent;
}

/// Track context passed to external [`LyricsProvider`] implementations.
pub struct LyricQuery<'a> {
    pub player_id: &'a str,
    pub track_key: &'a str,
    pub song_id: Option<&'a str>,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub duration_ms: i64,
}

/// Resolved lyric document together with provenance metadata.
#[derive(Clone)]
pub struct ResolvedLyrics {
    pub lyrics: Arc<amlyric_core::Lyrics>,
    pub source: LyricSource,
    pub provider_id: String,
}

/// Source of external lyric documents for tracks without embedded lyrics.
pub trait LyricsProvider: Send {
    /// Stable machine identifier (e.g. `"apple_music_cache"`).
    fn id(&self) -> &'static str;
    /// Attempts to resolve lyrics for `query`. Implementations should throttle retries internally.
    fn poll(&mut self, query: &LyricQuery<'_>, now: Instant) -> Option<ResolvedLyrics>;
    /// Clears cached per-track lookup state when playback stops or changes players.
    fn reset(&mut self) {}
}
