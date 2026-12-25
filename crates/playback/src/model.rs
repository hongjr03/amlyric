//! Player and lyric models shared across acquisition, resolution, and rendering.
use std::{path::PathBuf, sync::Arc, time::Instant};

/// Raw observation emitted by a [`crate::PlayerProvider`] before external lyric resolution.
#[derive(Clone)]
pub struct PlayerSnapshot {
    pub player_id: String,
    pub player_name: String,
    /// Player-scoped unique track identity used to detect track changes without relying on metadata.
    pub track_key: String,
    pub duration_ms: i64,
    /// Existing client position cache; no verified field-update timestamp.
    pub raw_ms: i64,
    /// Receipt time on the local monotonic clock.
    pub sampled_at: Instant,
    pub playing: bool,
    pub song_id: Option<String>,
    pub queue_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Lyrics embedded directly inside the player observation (highest priority).
    pub embedded_lyrics: Option<Arc<crate::lyrics::Lyrics>>,
    pub artwork: Option<ArtworkRef>,
}

/// Published playback snapshot after lyric resolution.
#[derive(Clone)]
pub struct Snapshot {
    pub player_id: String,
    pub player_name: String,
    pub duration_ms: i64,
    /// Existing client position cache; no verified field-update timestamp.
    pub raw_ms: i64,
    /// Receipt time on the local monotonic clock.
    pub sampled_at: Instant,
    pub playing: bool,
    pub song_id: Option<String>,
    pub queue_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub lyrics: Option<Arc<crate::lyrics::Lyrics>>,
    /// Where the displayed lyric document came from, for honest diagnostics.
    pub lyric_source: Option<LyricSource>,
    /// Stable ID of the provider that supplied `lyrics`, if any.
    pub lyric_provider: Option<String>,
    pub artwork: Option<ArtworkRef>,
}

/// Provenance of the active lyric document.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricSource {
    /// Embedded directly inside the current player's track observation.
    Native,
    /// The identical asset the client fetched into its own local cache.
    ClientCache,
    /// A local lyric file matched alongside the media.
    LocalFile,
    /// A custom registered lyric provider.
    Custom(String),
}

/// Generic reference to album artwork across different players.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtworkRef {
    AppleMusicNative(NativeArtwork),
    FilePath(PathBuf),
    InlineBytes {
        sha256: [u8; 32],
        #[serde(skip)]
        bytes: Arc<[u8]>,
    },
}

impl PartialEq for ArtworkRef {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::AppleMusicNative(a), Self::AppleMusicNative(b)) => a == b,
            (Self::FilePath(a), Self::FilePath(b)) => a == b,
            (Self::InlineBytes { sha256: a, .. }, Self::InlineBytes { sha256: b, .. }) => a == b,
            _ => false,
        }
    }
}

impl Eq for ArtworkRef {}

impl ArtworkRef {
    pub fn as_apple_music_native(&self) -> Option<&NativeArtwork> {
        match self {
            Self::AppleMusicNative(native) => Some(native),
            _ => None,
        }
    }
}

/// An exact resource key copied from Apple Music's existing Artwork URI.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeArtwork {
    pub library_id: u64,
    pub artwork_id: String,
}

impl NativeArtwork {
    pub fn parse(uri: &str) -> Option<Self> {
        let rest = uri.strip_prefix("amp-artwork-id://")?;
        let (host, path) = rest.split_once('/')?;
        let library = host.strip_suffix(".dbid")?;
        if library.is_empty() || !library.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let library_id = library.parse::<u64>().ok().filter(|id| *id != 0)?;
        let artwork_id = path.strip_suffix("_1.1")?;
        if artwork_id.len() != 36
            || !artwork_id.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
        {
            return None;
        }
        Some(Self {
            library_id,
            artwork_id: artwork_id.to_ascii_uppercase(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_key_accepts_only_verified_uri_shape() {
        let uri =
            "amp-artwork-id://2472523948121972822.dbid/874f2145-5d3f-47ed-81ac-797d092dc321_1.1";
        let key = NativeArtwork::parse(uri).unwrap();
        assert_eq!(key.artwork_id, "874F2145-5D3F-47ED-81AC-797D092DC321");
        for bad in [
            uri.replace(".dbid", ".pid"),
            uri.replace("2472523948121972822", "18446744073709551616"),
            uri.replace("_1.1", "_2.1"),
            format!("{uri}?x=1"),
            format!("{uri}#x"),
            uri.replace("874f2145", "../x2145"),
            uri.replace("amp-artwork-id", "https"),
        ] {
            assert!(NativeArtwork::parse(&bad).is_none());
        }
    }

    #[test]
    fn inline_artwork_eq_compares_digest() {
        let a = ArtworkRef::InlineBytes {
            sha256: [1; 32],
            bytes: Arc::from([1u8, 2, 3]),
        };
        let b = ArtworkRef::InlineBytes {
            sha256: [1; 32],
            bytes: Arc::from([4u8, 5, 6]),
        };
        let c = ArtworkRef::InlineBytes {
            sha256: [2; 32],
            bytes: Arc::from([1u8, 2, 3]),
        };
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
