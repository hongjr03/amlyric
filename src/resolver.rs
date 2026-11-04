//! Native track identity and lyric state; IO lives in engine.

use std::sync::Arc;

use crate::playback::Snap;
use crate::ttml::Lyrics;

#[derive(Clone, PartialEq, Eq)]
pub struct Track {
    pub key: String,
    pub song_id: Option<String>,
}

impl Track {
    pub fn from_snap(s: &Snap) -> Self {
        let queue = s.queue_id.as_deref().unwrap_or("");
        let key = if let Some(id) = &s.song_id {
            format!("native:{id}:{queue}")
        } else {
            let title: String = s
                .title
                .chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(|c| c.to_lowercase())
                .collect();
            format!("native-local:{queue}:{title}")
        };
        Self {
            key,
            song_id: s.song_id.clone(),
        }
    }
}

#[derive(Clone)]
pub enum Phase {
    NoPlayer,
    SourceUnavailable,
    Fetching,
    Ready(Arc<Lyrics>),
    NoLyrics,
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

    pub fn restart(&mut self) -> Option<Track> {
        let track = self.track.clone()?;
        self.generation += 1;
        Some(track)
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

    pub fn on_snapshot(&mut self, snap: &Snap) -> Change {
        let track = Track::from_snap(snap);
        if self
            .track
            .as_ref()
            .is_some_and(|current| current.key == track.key)
        {
            return Change::None;
        }
        self.track = Some(track.clone());
        self.generation += 1;
        self.phase = Phase::NoLyrics;
        Change::Track { track }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn snap() -> Snap {
        Snap {
            title: "same".into(),
            artist: "A".into(),
            album: "B".into(),
            duration_ms: 200_000,
            raw_ms: 0,
            sampled_at: Instant::now(),
            playing: true,
            song_id: Some("123".into()),
            queue_id: Some("8".into()),
            native_lyrics: None,
        }
    }

    #[test]
    fn song_id_and_queue_changes_invalidate_pending_work() {
        let mut s = snap();
        let mut r = Resolver::new();
        r.on_snapshot(&s);
        let generation = r.generation();
        s.song_id = Some("456".into());
        assert!(matches!(r.on_snapshot(&s), Change::Track { .. }));
        s.queue_id = Some("9".into());
        assert!(matches!(r.on_snapshot(&s), Change::Track { .. }));
        assert_eq!(r.generation(), generation + 2);
    }

    #[test]
    fn metadata_and_progress_do_not_replace_native_identity() {
        let mut s = snap();
        let mut r = Resolver::new();
        r.on_snapshot(&s);
        let generation = r.generation();
        s.title = "updated metadata".into();
        s.album = "updated album".into();
        s.duration_ms += 1000;
        s.raw_ms = 5000;
        assert!(matches!(r.on_snapshot(&s), Change::None));
        assert_eq!(r.generation(), generation);
    }

    #[test]
    fn local_items_remain_separate_without_catalog_ids() {
        let mut s = snap();
        s.song_id = None;
        let mut r = Resolver::new();
        r.on_snapshot(&s);
        s.queue_id = Some("9".into());
        assert!(matches!(r.on_snapshot(&s), Change::Track { .. }));
        assert!(r.track_key().starts_with("native-local:"));
    }

    #[test]
    fn clearing_or_reloading_the_session_invalidates_pending_work() {
        let mut r = Resolver::new();
        r.on_snapshot(&snap());
        let generation = r.generation();
        assert!(r.restart().is_some());
        assert_eq!(r.generation(), generation + 1);
        r.clear();
        assert_eq!(r.generation(), generation + 2);
        assert_eq!(r.track_key(), "");
        assert!(r.restart().is_none());
    }
}
