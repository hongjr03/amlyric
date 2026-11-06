//! The current item's lyric asset as already fetched and cached by the client.
//!
//! The client fetches store lyrics on playback but only installs them into the
//! current item's `LyricsInfo` when one of its own views asks. When that has not
//! happened yet, the fetched response is still on disk under the client's own
//! `INetCache` bucket. Reading it keeps our source the client's asset: exact
//! catalog identity, no account, no network and no client UI interaction.
use crate::native::PACKAGE_FAMILY;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const MAX_BUCKETS: usize = 64;
const MAX_FILES: usize = 512;
// Observed responses are far smaller (largest 119 KiB, TTML body 110 KiB). The
// file bound only stops a malformed or foreign file from being read; the document
// bound matches what the native reader accepts, so this path is never narrower.
const MAX_FILE: u64 = 8 * 1024 * 1024;
const MAX_TTML: usize = 4 * 1024 * 1024;

/// When a track starts, the client writes its fetched asset a few seconds later.
/// Lookups are therefore retried a few times per track and then stop; a track with
/// no store lyrics never gets an asset and must not keep scanning the disk.
pub(crate) struct Lookup {
    key: String,
    started: Instant,
    since: Option<SystemTime>,
    attempts: usize,
    last: Option<Instant>,
    value: Option<String>,
    finished: bool,
}

// A new track's asset usually appears within seconds, so retries start dense.
// Afterwards the track is still watched slowly, because closing or opening a
// client window changes whether the client fetches at all. Every attempt after
// the first only reads responses written since the previous one.
const FAST: [u64; 5] = [0, 2, 5, 10, 20];
const SLOW: Duration = Duration::from_secs(5);
const SLOW_AFTER: Duration = Duration::from_secs(60);
const SLOW_LATE: Duration = Duration::from_secs(15);
const SLACK: Duration = Duration::from_secs(2);

impl Lookup {
    pub(crate) fn new() -> Self {
        Self {
            key: String::new(),
            started: Instant::now(),
            since: None,
            attempts: 0,
            last: None,
            value: None,
            finished: false,
        }
    }
    /// Returns the asset once available. `read` runs only while this track still
    /// has attempts left, so a genuinely lyric-less track costs five scans.
    pub(crate) fn poll(
        &mut self,
        key: &str,
        now: Instant,
        read: impl FnOnce(Option<SystemTime>) -> Option<String>,
    ) -> Option<String> {
        if self.key != key {
            self.key.clear();
            self.key.push_str(key);
            self.started = now;
            self.since = None;
            self.attempts = 0;
            self.last = None;
            self.value = None;
            self.finished = false;
        }
        if self.finished {
            return self.value.clone();
        }
        let due = match FAST.get(self.attempts) {
            Some(delay) => {
                now.saturating_duration_since(self.started) >= Duration::from_secs(*delay)
            }
            None => {
                let interval = if now.saturating_duration_since(self.started) < SLOW_AFTER {
                    SLOW
                } else {
                    SLOW_LATE
                };
                self.last
                    .is_none_or(|last| now.saturating_duration_since(last) >= interval)
            }
        };
        if !due {
            return None;
        }
        self.attempts += 1;
        self.last = Some(now);
        let since = self.since.take();
        self.since = Some(
            SystemTime::now()
                .checked_sub(SLACK)
                .unwrap_or(SystemTime::UNIX_EPOCH),
        );
        match read(since) {
            Some(raw) => {
                self.value = Some(raw.clone());
                self.finished = true;
                Some(raw)
            }
            None => None,
        }
    }
}

pub(crate) fn ttml(adam_id: &str, since: Option<SystemTime>) -> Option<String> {
    if !crate::native::package_caches_verified() {
        return None;
    }
    if adam_id.is_empty()
        || adam_id.len() > 32
        || !adam_id.bytes().all(|b| b.is_ascii_digit())
        || adam_id == "0"
    {
        return None;
    }
    find(&cache_root()?, adam_id, since)
}

fn cache_root() -> Option<PathBuf> {
    // SAFETY: Shell supplies an owned, null-terminated path that is copied before free.
    let base = unsafe { known_folder(&windows::Win32::UI::Shell::FOLDERID_LocalAppData) }?;
    let root = base
        .join("Packages")
        .join(PACKAGE_FAMILY)
        .join("AC")
        .join("INetCache");
    root.is_dir().then_some(root)
}

unsafe fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let value = PathBuf::from(path.to_string().ok()?);
        CoTaskMemFree(Some(path.as_ptr().cast()));
        Some(value)
    }
}

fn find(root: &Path, adam_id: &str, since: Option<SystemTime>) -> Option<String> {
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    for (bucket, entry) in std::fs::read_dir(root).ok()?.flatten().enumerate() {
        if bucket >= MAX_BUCKETS {
            break;
        }
        let Ok(entries) = std::fs::read_dir(entry.path()) else {
            continue;
        };
        for (index, item) in entries.flatten().enumerate() {
            if index >= MAX_FILES {
                break;
            }
            // Ordinary WinINet cache entries, not the client's own resource store.
            let name = item.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("syllable-lyrics") || !name.ends_with(".json") {
                continue;
            }
            let Ok(meta) = item.metadata() else {
                continue;
            };
            if !meta.is_file() || meta.len() > MAX_FILE {
                continue;
            }
            let written = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if since.is_some_and(|since| written <= since) {
                continue;
            }
            files.push((written, item.path()));
        }
    }
    // Timestamps choose between copies of the same exact resource, never identity.
    files.sort_by_key(|(written, _)| std::cmp::Reverse(*written));
    files.iter().find_map(|(_, path)| read(path, adam_id))
}

fn read(path: &Path, adam_id: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_FILE {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let node = value.get("data")?.as_array()?.first()?;
    if node.get("type")?.as_str()? != "syllable-lyrics" {
        return None;
    }
    let attributes = node.get("attributes")?;
    // `catalogId` is the store song id; the payload `id` is only a fallback when
    // the response omits it. Either way the match must be exact.
    let catalog = attributes
        .get("playParams")
        .and_then(|params| params.get("catalogId"))
        .and_then(|id| id.as_str());
    let matched = match catalog {
        Some(catalog) => catalog == adam_id,
        None => node.get("id").and_then(|id| id.as_str()) == Some(adam_id),
    };
    if !matched {
        return None;
    }
    let raw = attributes.get("ttmlLocalizations")?.as_str()?;
    (raw.starts_with('<') && raw.len() <= MAX_TTML).then(|| raw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fixture(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("amlyric-lyric-cache-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bucket")).unwrap();
        root
    }
    fn write(root: &Path, file: &str, id: &str, catalog: &str, kind: &str, ttml: &str) {
        let value = serde_json::json!({"data":[{
            "id":id,"type":kind,
            "attributes":{"playParams":{"id":format!("AP_{id}"),"catalogId":catalog},
                          "ttmlLocalizations":ttml}}]});
        std::fs::write(
            root.join("bucket").join(file),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
    }
    const DOC: &str = r#"<tt><body><p begin="1" end="2">cached</p></body></tt>"#;

    #[test]
    fn only_the_exact_catalog_identity_is_accepted() {
        let root = fixture("identity");
        write(
            &root,
            "syllable-lyrics[x].json",
            "123",
            "123",
            "syllable-lyrics",
            DOC,
        );
        assert_eq!(find(&root, "123", None).as_deref(), Some(DOC));
        assert!(find(&root, "124", None).is_none());
        write(
            &root,
            "syllable-lyrics[y].json",
            "9",
            "125",
            "syllable-lyrics",
            DOC,
        );
        assert_eq!(find(&root, "125", None).as_deref(), Some(DOC));
        assert!(find(&root, "9", None).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_catalog_id_falls_back_to_the_payload_id() {
        let root = fixture("no-catalog");
        let value = serde_json::json!({"data":[{
            "id":"5","type":"syllable-lyrics",
            "attributes":{"ttmlLocalizations":DOC}}]});
        std::fs::write(
            root.join("bucket/syllable-lyrics[1].json"),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
        assert_eq!(find(&root, "5", None).as_deref(), Some(DOC));
        assert!(find(&root, "6", None).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_other_types_and_non_ttml_payloads_are_rejected() {
        let root = fixture("reject");
        write(&root, "syllable-lyrics[1].json", "7", "7", "song", DOC);
        write(
            &root,
            "syllable-lyrics[2].json",
            "7",
            "7",
            "syllable-lyrics",
            "not xml",
        );
        std::fs::write(root.join("bucket/syllable-lyrics[3].json"), b"{broken").unwrap();
        std::fs::write(
            root.join("bucket/syllable-lyrics[4].json"),
            vec![b' '; 64 * 1024],
        )
        .unwrap();
        let huge = format!(
            "{{\"data\":[{{\"id\":\"7\",\"type\":\"syllable-lyrics\",\"attributes\":{{\"ttmlLocalizations\":\"<tt>{}</tt>\"}}}}]}}",
            "x".repeat(MAX_TTML)
        );
        std::fs::write(root.join("bucket/syllable-lyrics[5].json"), huge).unwrap();
        std::fs::write(root.join("bucket/song.json"), b"{}").unwrap();
        assert!(find(&root, "7", None).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_newest_copy_of_one_resource_wins() {
        let root = fixture("newest");
        write(
            &root,
            "syllable-lyrics[1].json",
            "9",
            "9",
            "syllable-lyrics",
            "<tt>old</tt>",
        );
        std::thread::sleep(Duration::from_millis(20));
        write(
            &root,
            "syllable-lyrics[2].json",
            "9",
            "9",
            "syllable-lyrics",
            "<tt>new</tt>",
        );
        assert_eq!(find(&root, "9", None).as_deref(), Some("<tt>new</tt>"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lookups_are_bounded_per_track_and_reset_on_a_new_track() {
        let start = Instant::now();
        let mut lookup = Lookup::new();
        let mut reads = 0;
        for at in [0u64, 1, 3, 6, 10, 16, 21, 26, 50, 400, 420] {
            let found = lookup.poll("track", start + Duration::from_secs(at), |_| {
                reads += 1;
                None
            });
            assert!(found.is_none(), "{at}");
        }
        // Dense start, then one cheap check every 15s for the rest of the track.
        assert_eq!(reads, 9);
        let found = lookup.poll("next", start + Duration::from_secs(421), |_| {
            reads += 1;
            None
        });
        assert!(found.is_none());
        assert_eq!(reads, 10);
    }

    #[test]
    fn a_late_asset_is_used_once_and_then_remembered() {
        let start = Instant::now();
        let mut lookup = Lookup::new();
        assert!(lookup.poll("track", start, |_| None).is_none());
        let mut attempt = 0;
        let mut at = 0;
        let mut found = None;
        while at < 40 && found.is_none() {
            at += 1;
            found = lookup.poll("track", start + Duration::from_secs(at), |_| {
                attempt += 1;
                (attempt >= 3).then(|| "<tt>late</tt>".to_string())
            });
        }
        assert_eq!(found.as_deref(), Some("<tt>late</tt>"));
        let mut reads = 0;
        assert_eq!(
            lookup.poll("track", start + Duration::from_secs(41), |_| {
                reads += 1;
                None
            }),
            Some("<tt>late</tt>".to_string())
        );
        assert_eq!(reads, 0);
    }

    #[test]
    #[ignore = "reads one already fetched store lyric response from the client cache"]
    fn cached_asset_probe() {
        let id = std::env::var("AMLYRIC_TEST_ADAM_ID").expect("AMLYRIC_TEST_ADAM_ID");
        let found = ttml(&id, None);
        let summary = found
            .as_deref()
            .and_then(crate::lyrics::parse)
            .map(|lyrics| {
                serde_json::json!({"adam_id":id,"present":true,"paragraphs":lyrics.lines.len(),
            "timed_units":lyrics.lines.iter().map(|l| l.syllables.len()).sum::<usize>(),
            "quality":lyrics.quality(),"lang":lyrics.lang})
            });
        println!(
            "{}",
            summary.unwrap_or(serde_json::json!({"adam_id":id,"present":false}))
        );
    }

    #[test]
    fn later_attempts_only_consider_responses_written_since_the_last_one() {
        let root = fixture("since");
        write(
            &root,
            "syllable-lyrics[1].json",
            "9",
            "9",
            "syllable-lyrics",
            DOC,
        );
        let written = std::fs::metadata(root.join("bucket/syllable-lyrics[1].json"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(find(&root, "9", None).as_deref(), Some(DOC));
        assert!(find(&root, "9", Some(written + Duration::from_secs(1))).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn identifiers_outside_the_native_shape_never_touch_the_disk() {
        for id in ["", "0", "12a", "-1", &"9".repeat(33)] {
            assert!(ttml(id, None).is_none(), "{id}");
        }
    }
}
