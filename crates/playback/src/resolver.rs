//! Generic track identity and lyric provider resolution pipeline.
use crate::{
    LyricSource, PlayerSnapshot,
    lyrics::Lyrics,
    provider::{LyricQuery, LyricsProvider, ResolvedLyrics},
};
use std::{sync::Arc, time::Instant};

#[derive(Clone)]
pub enum Phase {
    NoPlayer,
    SourceUnavailable,
    Ready(Arc<Lyrics>),
    NoLyrics,
}

pub struct Resolver {
    track_key: String,
    phase: Phase,
}

impl Default for Resolver {
    fn default() -> Self {
        Self::new()
    }
}

impl Resolver {
    pub fn new() -> Self {
        Self {
            track_key: String::new(),
            phase: Phase::NoPlayer,
        }
    }

    pub fn clear(&mut self, providers: &mut [Box<dyn LyricsProvider>]) {
        self.track_key.clear();
        self.phase = Phase::NoPlayer;
        for provider in providers {
            provider.reset();
        }
    }

    pub fn unavailable(&mut self) {
        self.phase = Phase::SourceUnavailable;
    }

    pub fn track_key(&self) -> &str {
        &self.track_key
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn observe(
        &mut self,
        snap: &PlayerSnapshot,
        providers: &mut [Box<dyn LyricsProvider>],
        now: Instant,
    ) -> Option<ResolvedLyrics> {
        if self.track_key != snap.track_key {
            self.track_key = snap.track_key.clone();
            for provider in providers.iter_mut() {
                provider.reset();
            }
        }
        if let Some(lyrics) = snap.embedded_lyrics.clone() {
            let resolved = ResolvedLyrics {
                lyrics: Arc::clone(&lyrics),
                source: LyricSource::Native,
                provider_id: snap.player_id.clone(),
            };
            self.phase = Phase::Ready(lyrics);
            return Some(resolved);
        }
        let query = LyricQuery {
            player_id: &snap.player_id,
            track_key: &snap.track_key,
            song_id: snap.song_id.as_deref(),
            title: &snap.title,
            artist: &snap.artist,
            album: &snap.album,
            duration_ms: snap.duration_ms,
        };
        for provider in providers {
            if let Some(resolved) = provider.poll(&query, now) {
                self.phase = Phase::Ready(Arc::clone(&resolved.lyrics));
                return Some(resolved);
            }
        }
        self.phase = Phase::NoLyrics;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StaticProvider {
        id: &'static str,
        lyrics: Option<Arc<Lyrics>>,
        source: LyricSource,
        resets: usize,
    }

    impl LyricsProvider for StaticProvider {
        fn id(&self) -> &'static str {
            self.id
        }
        fn poll(&mut self, _query: &LyricQuery<'_>, _now: Instant) -> Option<ResolvedLyrics> {
            self.lyrics.clone().map(|lyrics| ResolvedLyrics {
                lyrics,
                source: self.source.clone(),
                provider_id: self.id.into(),
            })
        }
        fn reset(&mut self) {
            self.resets += 1;
        }
    }

    fn snap(track_key: &str) -> PlayerSnapshot {
        PlayerSnapshot {
            player_id: "test_player".into(),
            player_name: "Test Player".into(),
            track_key: track_key.into(),
            duration_ms: 200_000,
            raw_ms: 0,
            sampled_at: Instant::now(),
            playing: true,
            song_id: Some("123".into()),
            queue_id: Some("8".into()),
            title: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            embedded_lyrics: None,
            artwork: None,
        }
    }

    #[test]
    fn embedded_lyrics_take_precedence_and_external_providers_fallback_in_order() {
        let mut r = Resolver::new();
        let now = Instant::now();
        let embedded = Arc::new(
            crate::lyrics::parse(
                r#"<tt><body><p begin="1" end="3"><span begin="1" end="2">embedded</span></p></body></tt>"#,
            )
            .unwrap(),
        );
        let fallback = Arc::new(
            crate::lyrics::parse(r#"<tt><body><p begin="1" end="3">fallback</p></body></tt>"#)
                .unwrap(),
        );
        let mut providers: Vec<Box<dyn LyricsProvider>> = vec![
            Box::new(StaticProvider {
                id: "empty",
                lyrics: None,
                source: LyricSource::LocalFile,
                resets: 0,
            }),
            Box::new(StaticProvider {
                id: "fallback",
                lyrics: Some(fallback.clone()),
                source: LyricSource::Custom("fallback".into()),
                resets: 0,
            }),
        ];

        // 1. Embedded wins over external providers.
        let mut s = snap("t1");
        s.embedded_lyrics = Some(embedded.clone());
        let res = r.observe(&s, &mut providers, now).unwrap();
        assert_eq!(res.source, LyricSource::Native);
        assert!(matches!(r.phase(), Phase::Ready(asset) if Arc::ptr_eq(asset, &embedded)));

        // 2. Without embedded, first non-None external provider wins.
        s.embedded_lyrics = None;
        let res = r.observe(&s, &mut providers, now).unwrap();
        assert_eq!(res.provider_id, "fallback");
        assert!(matches!(r.phase(), Phase::Ready(asset) if Arc::ptr_eq(asset, &fallback)));

        // 3. Clearing resets resolver cleanly.
        r.clear(&mut providers);
        assert_eq!(r.track_key(), "");
        assert!(matches!(r.phase(), Phase::NoPlayer));
    }

    #[test]
    fn switching_tracks_updates_key_and_drops_previous_lyrics() {
        let mut r = Resolver::new();
        let now = Instant::now();
        let first = Arc::new(
            crate::lyrics::parse(r#"<tt><body><p begin="1" end="3">first</p></body></tt>"#)
                .unwrap(),
        );
        let mut providers: Vec<Box<dyn LyricsProvider>> = Vec::new();
        let mut s1 = snap("track:1");
        s1.embedded_lyrics = Some(first);
        r.observe(&s1, &mut providers, now);
        assert!(matches!(r.phase(), Phase::Ready(_)));
        assert_eq!(r.track_key(), "track:1");

        let s2 = snap("track:2");
        assert!(r.observe(&s2, &mut providers, now).is_none());
        assert_eq!(r.track_key(), "track:2");
        assert!(matches!(r.phase(), Phase::NoLyrics));
    }
}
