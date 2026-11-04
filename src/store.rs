//! Versioned lyric assets and storefront-scoped metadata bindings.
use crate::ttml::Lyrics;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let path = base.join("amlyric");
    let _ = fs::create_dir_all(&path);
    path
}
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn valid_key(storefront: &str, id: &str) -> bool {
    storefront.len() == 2
        && storefront.bytes().all(|b| b.is_ascii_lowercase())
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
}
fn lyric_path(sf: &str, id: &str) -> Option<PathBuf> {
    valid_key(sf, id).then(|| {
        data_dir()
            .join("lyrics/v2")
            .join(sf)
            .join(format!("{id}.json"))
    })
}

#[derive(Serialize, Deserialize)]
pub struct CachedLyrics {
    schema: u32,
    storefront: String,
    song_id: String,
    /// Last successful server quality check. Native snapshots do not advance it.
    pub checked_at: u64,
    pub lyrics: Lyrics,
}
pub const QUALITY_RECHECK_SECS: u64 = 24 * 3600;
fn decode_lyrics(sf: &str, id: &str, raw: &str) -> Option<CachedLyrics> {
    let cached: CachedLyrics = serde_json::from_str(raw).ok()?;
    (cached.schema == 2
        && cached.storefront == sf
        && cached.song_id == id
        && cached.lyrics.is_valid())
    .then_some(cached)
}
pub fn load_lyrics(sf: &str, id: &str) -> Option<CachedLyrics> {
    decode_lyrics(sf, id, &fs::read_to_string(lyric_path(sf, id)?).ok()?)
}
pub fn save_lyrics(sf: &str, id: &str, lyrics: &Lyrics, checked_at: u64) {
    let Some(path) = lyric_path(sf, id) else {
        return;
    };
    let existing = load_lyrics(sf, id);
    let lyrics = existing
        .as_ref()
        .filter(|c| c.lyrics.quality() > lyrics.quality())
        .map(|c| &c.lyrics)
        .unwrap_or(lyrics);
    let cached = CachedLyrics {
        schema: 2,
        storefront: sf.into(),
        song_id: id.into(),
        checked_at: checked_at.max(existing.as_ref().map(|c| c.checked_at).unwrap_or(0)),
        lyrics: lyrics.clone(),
    };
    if let Ok(raw) = serde_json::to_vec(&cached) {
        atomic_write(&path, &raw);
    }
}
fn atomic_write(path: &std::path::Path, raw: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let temp = path.with_extension("tmp");
    if fs::write(&temp, raw).is_ok() {
        let _ = fs::rename(temp, path);
    }
}
fn index_path() -> PathBuf {
    data_dir().join("index-v2.json")
}
pub fn load_index() -> HashMap<String, String> {
    fs::read_to_string(index_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub fn index_put(key: &str, song_id: &str) {
    if song_id.is_empty() || !song_id.bytes().all(|b| b.is_ascii_digit()) {
        return;
    }
    let mut index = load_index();
    index.insert(key.into(), song_id.into());
    if let Ok(raw) = serde_json::to_vec_pretty(&index) {
        atomic_write(&index_path(), &raw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cached() -> CachedLyrics {
        CachedLyrics{schema:2,storefront:"cn".into(),song_id:"123".into(),checked_at:0,lyrics:crate::ttml::parse(r#"<tt><body><p begin="1" end="3"><span begin="1" end="2">你</span></p></body></tt>"#).unwrap()}
    }
    #[test]
    fn cache_schema_region_and_song_are_checked() {
        let cache = cached();
        let raw = serde_json::to_string(&cache).unwrap();
        assert!(decode_lyrics("cn", "123", &raw).is_some());
        assert!(decode_lyrics("us", "123", &raw).is_none());
        assert!(decode_lyrics("cn", "456", &raw).is_none());
        let mut old = cache;
        old.schema = 1;
        assert!(decode_lyrics("cn", "123", &serde_json::to_string(&old).unwrap()).is_none());
    }
    #[test]
    fn malformed_cached_utf8_range_cannot_reach_the_renderer() {
        let mut cache = cached();
        cache.lyrics.lines[0].syllables[0].start_byte = 1;
        assert!(decode_lyrics("cn", "123", &serde_json::to_string(&cache).unwrap()).is_none());
        assert!(!valid_key("cn", "../../other"));
    }
}
