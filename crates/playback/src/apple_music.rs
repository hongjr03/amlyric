//! Apple Music Windows adapters implementing [`PlayerProvider`] and [`LyricsProvider`].
use crate::{
    cache::{self, Lookup},
    model::{ArtworkRef, LyricSource, PlayerSnapshot},
    native::{Client, Observation},
    provider::{LyricQuery, LyricsProvider, PlayerEvent, PlayerProvider, ResolvedLyrics},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub const PLAYER_ID: &str = "apple_music";
pub const PLAYER_NAME: &str = "Apple Music";
pub const CACHE_PROVIDER_ID: &str = "apple_music_cache";

/// Read-only Windows Apple Music player adapter backed by the isolated `--native-worker`.
pub struct AppleMusicPlayerProvider {
    client: Option<Client>,
    retry_at: Instant,
    last_reason: Option<String>,
}

impl Default for AppleMusicPlayerProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl AppleMusicPlayerProvider {
    pub fn new() -> Self {
        Self {
            client: None,
            retry_at: Instant::now(),
            last_reason: None,
        }
    }
}

impl PlayerProvider for AppleMusicPlayerProvider {
    fn id(&self) -> &'static str {
        PLAYER_ID
    }

    fn display_name(&self) -> &'static str {
        PLAYER_NAME
    }

    fn poll(&mut self) -> PlayerEvent {
        let now = Instant::now();
        if self.client.is_none() && now >= self.retry_at {
            match Client::start() {
                Ok(client) => self.client = Some(client),
                Err(reason) => {
                    self.retry_at = now + Duration::from_secs(2);
                    if self.last_reason.as_ref() != Some(&reason) {
                        eprintln!("[amlyric] 原生读取不可用 ({reason})");
                        self.last_reason = Some(reason.clone());
                    }
                    return PlayerEvent::Unavailable(reason);
                }
            }
        }
        let Some(client) = self.client.as_mut() else {
            let reason = self
                .last_reason
                .clone()
                .unwrap_or_else(|| "worker_unavailable".into());
            return PlayerEvent::Unavailable(reason);
        };
        match client.sample() {
            Observation::Snapshot(s) => {
                self.last_reason = None;
                let queue = s.queue_id.as_deref().unwrap_or("");
                let track_key = if let Some(id) = &s.song_id {
                    format!("native:{id}:{queue}")
                } else {
                    format!("native-local:{queue}")
                };
                PlayerEvent::Snapshot(Box::new(PlayerSnapshot {
                    player_id: PLAYER_ID.into(),
                    player_name: PLAYER_NAME.into(),
                    track_key,
                    duration_ms: s.duration_ms,
                    raw_ms: s.raw_ms,
                    sampled_at: s.sampled_at,
                    playing: s.playing,
                    song_id: s.song_id,
                    queue_id: s.queue_id,
                    title: s.title,
                    artist: s.artist,
                    album: s.album,
                    embedded_lyrics: s.embedded_lyrics,
                    artwork: s.native_artwork.map(ArtworkRef::AppleMusicNative),
                }))
            }
            Observation::NoItem => {
                self.last_reason = None;
                PlayerEvent::NoItem
            }
            Observation::Transition => PlayerEvent::Transition,
            Observation::Unavailable(reason) => {
                if self.last_reason.as_ref() != Some(&reason) {
                    eprintln!("[amlyric] 原生读取不可用 ({reason})");
                    self.last_reason = Some(reason.clone());
                }
                if matches!(
                    reason.as_str(),
                    "worker_timeout_or_protocol" | "worker_exited"
                ) {
                    self.client = None;
                    self.retry_at = Instant::now() + Duration::from_secs(2);
                }
                PlayerEvent::Unavailable(reason)
            }
        }
    }
}

/// Reads TTML lyric assets already fetched by the local Apple Music client into its cache.
pub struct AppleMusicCacheLyricsProvider {
    lookup: Lookup,
    last_parsed: Option<(String, String, Arc<crate::lyrics::Lyrics>)>,
}

impl Default for AppleMusicCacheLyricsProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl AppleMusicCacheLyricsProvider {
    pub fn new() -> Self {
        Self {
            lookup: Lookup::new(),
            last_parsed: None,
        }
    }
}

impl LyricsProvider for AppleMusicCacheLyricsProvider {
    fn id(&self) -> &'static str {
        CACHE_PROVIDER_ID
    }

    fn poll(&mut self, query: &LyricQuery<'_>, now: Instant) -> Option<ResolvedLyrics> {
        if query.player_id != PLAYER_ID {
            return None;
        }
        let song_id = query.song_id?;
        let raw = self
            .lookup
            .poll(query.track_key, now, |since| cache::ttml(song_id, since))?;
        let lyrics = if let Some((old_key, old_raw, parsed)) = &self.last_parsed
            && old_key == query.track_key
            && old_raw == &raw
        {
            Arc::clone(parsed)
        } else {
            let parsed = Arc::new(crate::lyrics::parse(&raw)?);
            self.last_parsed = Some((query.track_key.to_owned(), raw, Arc::clone(&parsed)));
            parsed
        };
        Some(ResolvedLyrics {
            lyrics,
            source: LyricSource::ClientCache,
            provider_id: CACHE_PROVIDER_ID.into(),
        })
    }

    fn reset(&mut self) {
        self.lookup = Lookup::new();
        self.last_parsed = None;
    }
}
