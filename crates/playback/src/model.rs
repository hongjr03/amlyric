//! The native Player fields shared by acquisition, lyric state and rendering.
use std::{sync::Arc, time::Instant};

#[derive(Clone)]
pub struct Snapshot {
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
    pub native_lyrics: Option<Arc<crate::lyrics::Lyrics>>,
    /// Where the displayed lyric document came from, for honest diagnostics.
    pub lyric_source: Option<LyricSource>,
    pub native_artwork: Option<NativeArtwork>,
}

/// The current item has no lyrics of its own until a client view asks for them.
/// The client still fetches the store asset on playback, so an installed copy and
/// an already fetched copy are the same official document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricSource {
    /// The current item's own TTML, including genuine word timing.
    Native,
    /// The identical asset the client fetched but has not installed yet.
    ClientCache,
}

/// An exact resource key copied from the current item's existing Artwork URI.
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
}
