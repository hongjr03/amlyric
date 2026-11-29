//! Native identity and current TTML. No persisted or independently fetched assets.
use crate::{Snapshot, lyrics::Lyrics};
use std::sync::Arc;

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
impl Resolver {
    pub fn new() -> Self {
        Self {
            track_key: String::new(),
            phase: Phase::NoPlayer,
        }
    }
    pub fn clear(&mut self) {
        self.track_key.clear();
        self.phase = Phase::NoPlayer;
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
    pub fn observe(&mut self, snap: &Snapshot) {
        let queue = snap.queue_id.as_deref().unwrap_or("");
        self.track_key = if let Some(id) = &snap.song_id {
            format!("native:{id}:{queue}")
        } else {
            format!("native-local:{queue}")
        };
        self.phase = snap
            .native_lyrics
            .clone()
            .map(Phase::Ready)
            .unwrap_or(Phase::NoLyrics);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn snap() -> Snapshot {
        Snapshot {
            duration_ms: 200_000,
            raw_ms: 0,
            sampled_at: std::time::Instant::now(),
            playing: true,
            song_id: Some("123".into()),
            queue_id: Some("8".into()),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            native_lyrics: None,
            lyric_source: None,
            native_artwork: None,
        }
    }
    #[test]
    fn identity_uses_native_ids_and_queue_not_metadata() {
        let mut r = Resolver::new();
        let mut s = snap();
        r.observe(&s);
        let key = r.track_key().to_owned();
        s.duration_ms += 1000;
        s.raw_ms = 9000;
        r.observe(&s);
        assert_eq!(r.track_key(), key);
        s.queue_id = Some("9".into());
        r.observe(&s);
        assert_ne!(r.track_key(), key);
        let key = r.track_key().to_owned();
        s.song_id = Some("456".into());
        r.observe(&s);
        assert_ne!(r.track_key(), key);
        s.song_id = None;
        r.observe(&s);
        assert_eq!(r.track_key(), "native-local:9");
    }
    #[test]
    fn native_replacement_and_removal_are_reflected_without_cached_fallback() {
        let mut r = Resolver::new();
        let mut s = snap();
        let word = Arc::new(crate::lyrics::parse(r#"<tt><body><p begin="1" end="3"><span begin="1" end="2">current</span></p></body></tt>"#).unwrap());
        s.native_lyrics = Some(word.clone());
        r.observe(&s);
        assert!(matches!(r.phase(), Phase::Ready(asset) if Arc::ptr_eq(asset, &word)));
        let line = Arc::new(
            crate::lyrics::parse(r#"<tt><body><p begin="1" end="3">updated</p></body></tt>"#)
                .unwrap(),
        );
        s.native_lyrics = Some(line.clone());
        r.observe(&s);
        assert!(matches!(r.phase(), Phase::Ready(asset) if Arc::ptr_eq(asset, &line)));
        s.native_lyrics = None;
        r.observe(&s);
        assert!(matches!(r.phase(), Phase::NoLyrics));
        r.clear();
        assert_eq!(r.track_key(), "");
        assert!(matches!(r.phase(), Phase::NoPlayer));
    }
}
