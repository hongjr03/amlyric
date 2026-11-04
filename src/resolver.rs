//! Pure track identity and lyric state; IO lives in engine.

use std::sync::Arc;

use crate::smtc::Snap;
use crate::ttml::Lyrics;

#[derive(Clone, PartialEq, Eq)]
pub struct Track {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub song_id: Option<String>,
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

impl Track {
    pub fn cache_key(&self, storefront: &str) -> String {
        format!("{}\u{1}{}", storefront.to_ascii_lowercase(), self.key)
    }
    pub fn from_snap(s: &Snap) -> Self {
        let key = if let Some(id) = &s.song_id {
            format!("native:{id}:{}", s.queue_id.as_deref().unwrap_or(""))
        } else if s.source == crate::smtc::Source::Native {
            format!(
                "native-local:{}:{}",
                s.queue_id.as_deref().unwrap_or(""),
                norm(&s.title)
            )
        } else {
            format!(
                "smtc:{}\u{1}{}\u{1}{}\u{1}{}",
                norm(&s.title),
                norm(&s.artist),
                norm(&s.album),
                (s.duration_ms + 500) / 1000
            )
        };
        Self {
            key,
            title: s.title.clone(),
            artist: s.artist.clone(),
            album: s.album.clone(),
            duration_ms: s.duration_ms,
            song_id: s.song_id.clone(),
        }
    }
}

#[derive(Clone)]
pub enum Phase {
    NoPlayer,
    SourceUnavailable,
    Resolving,
    Fetching,
    Ready(Arc<Lyrics>),
    NoLyrics,
    NoMatch,
    SessionExpired,
    Error,
}

pub enum Change {
    None,
    Track { track: Track },
}

pub struct Resolver {
    track: Option<Track>,
    phase: Phase,
    generation: u64,
}

impl Resolver {
    pub fn new() -> Self {
        Self {
            track: None,
            phase: Phase::NoPlayer,
            generation: 0,
        }
    }

    pub fn clear(&mut self) {
        if self.track.take().is_some() {
            self.generation += 1;
        }
        self.phase = Phase::NoPlayer;
    }

    pub fn restart(&mut self) -> Option<(u64, Track)> {
        let track = self.track.clone()?;
        self.generation += 1;
        Some((self.generation, track))
    }

    pub fn track(&self) -> Option<&Track> {
        self.track.as_ref()
    }
    pub fn track_key(&self) -> &str {
        self.track.as_ref().map(|t| t.key.as_str()).unwrap_or("")
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
    }

    /// 同一个 Track 的进度更新不触发任何动作。
    pub fn on_snapshot(&mut self, snap: &Snap) -> Change {
        let track = Track::from_snap(snap);
        let changed = self.track.as_ref().is_none_or(|t| {
            if snap.source == crate::smtc::Source::Native {
                t.key != track.key
            } else {
                t.song_id.is_some()
                    || !t.key.starts_with("smtc:")
                    || norm(&t.title) != norm(&track.title)
                    || norm(&t.artist) != norm(&track.artist)
                    || norm(&t.album) != norm(&track.album)
                    || (t.duration_ms - track.duration_ms).abs() > 500
            }
        });
        if !changed {
            return Change::None;
        }
        self.track = Some(track.clone());
        self.generation += 1;
        self.phase = Phase::Resolving;
        Change::Track { track }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn identity_uses_native_id_queue_and_storefront() {
        let mut a = snap("same", 0);
        a.source = crate::smtc::Source::Native;
        a.song_id = Some("123".into());
        a.queue_id = Some("8".into());
        let mut r = Resolver::new();
        r.on_snapshot(&a);
        let old = r.generation();
        let mut b = a.clone();
        b.song_id = Some("456".into());
        assert!(matches!(r.on_snapshot(&b), Change::Track { .. }));
        assert!(r.generation() > old);
        b.queue_id = Some("9".into());
        assert!(matches!(r.on_snapshot(&b), Change::Track { .. }));
        let track = Track::from_snap(&b);
        assert_ne!(track.cache_key("cn"), track.cache_key("us"));
        let generation = r.generation();
        r.clear();
        assert!(r.generation() > generation);
        assert!(r.track().is_none());
    }
    #[test]
    fn album_changes_and_duration_jitter_at_second_boundary() {
        let mut a = snap("x", 0);
        a.duration_ms = 200499;
        let mut r = Resolver::new();
        r.on_snapshot(&a);
        let key = r.track_key().to_string();
        a.duration_ms += 3;
        assert!(matches!(r.on_snapshot(&a), Change::None));
        assert_eq!(r.track_key(), key);
        a.album = "different".into();
        assert!(matches!(r.on_snapshot(&a), Change::Track { .. }));
    }

    fn snap(title: &str, pos: i64) -> Snap {
        Snap {
            title: title.into(),
            artist: "A".into(),
            album: "B".into(),
            duration_ms: 200_000,
            raw_ms: pos,
            sampled_at: Instant::now(),
            playing: true,
            source: crate::smtc::Source::SmtcFallback,
            song_id: None,
            queue_id: None,
            position_updated_at: None,
            timeline_revision: None,
            native_lyrics: None,
        }
    }

    #[test]
    fn progress_updates_do_not_change_track() {
        let mut r = Resolver::new();
        assert!(matches!(r.on_snapshot(&snap("x", 0)), Change::Track { .. }));
        assert!(matches!(r.on_snapshot(&snap("x", 5000)), Change::None));
    }

    #[test]
    fn same_title_different_duration_is_new_track() {
        let mut r = Resolver::new();
        r.on_snapshot(&snap("x", 0));
        let mut s = snap("x", 0);
        s.duration_ms += 1000;
        assert!(matches!(r.on_snapshot(&s), Change::Track { .. }));
    }

    #[test]
    fn tiny_duration_jitter_is_not_a_new_track() {
        let mut r = Resolver::new();
        r.on_snapshot(&snap("x", 0));
        let mut s = snap("x", 0);
        s.duration_ms += 3;
        assert!(matches!(r.on_snapshot(&s), Change::None));
    }

    #[test]
    fn key_ignores_whitespace_and_case() {
        let a = Track::from_snap(&snap("Hello World", 0));
        let mut s = snap("hello world", 0);
        s.title = " hello  world ".into();
        let b = Track::from_snap(&s);
        assert_eq!(a.key, b.key);
    }
}
