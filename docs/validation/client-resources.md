# Client resources without an extra account

Follow-up: [Store artwork regression](artwork-store.md) adds verified dbid=1/2 package Store/Radio routing. Its evidence and current test counts supersede this initial implementation's cache-coverage limits below.

The extra amlyric login is removed. The executable has no account/session module, catalog/token/lyric HTTP client, CDN downloader, `login`/`logout`/`probe` command or storefront selection. `wry`, `tao`, WebView2 integration and the DPAPI feature were removed. Bundled SQLite is used only to read the client's artwork index. The old API lyric cache and downloaded-artwork cache are ignored; no new lyric/image copy or credential file is written.

Lyrics follow the current native TTML exactly at the asset level: real Word timing remains Word, Line remains Line, and a current replacement or removal is reflected. There is no independent fetched/cache asset selected for its higher quality. The existing TTML parser and presentation rules remain responsible for rendering that asset; this is not a claim of pixel or clock equivalence with the client's own lyrics panel.

## Verification

Required checks passed:

```text
cargo fmt --check
cargo test --locked --all-targets       57 unit passed, 4 ignored; 4 process integration passed
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
```

The lower unit count compared with the prior 66 reflects removed account/network/cache-pipeline tests. New coverage exercises current native replacement/removal, strict Artwork URI parsing, optional artwork failure, system-module/getter gates, missing cached strings, artwork changes during TTML copying, unique library identity, UUID/hash binding, conflicts, unknown headers, detached obsolete jobs, rejected obsolete commands and disabled-native behavior with old session/cache files present.

The real local resource check also passed:

```text
cargo test --locked --bin amlyric overlay::artwork::tests::current_native_assets -- --ignored --exact --nocapture
```

Saved evidence: [client-resources.json](client-resources.json). In a fresh application-data directory and empty PATH, the built exe reached Ready with native identity `1507812035` / queue `23818`, 54 Line paragraphs and an exact native artwork key. No application files or session were created. A separate ignored live test then read and decoded the hash-verified local image to the overlay's 128×128 working texture. This does not assert every playback route has a cached image. Network traffic was not monitored; the no-HTTP conclusion comes from removing all production HTTP call sites and dependencies used for those paths, not from clearing PATH.

The previous production overlay was closed normally before rebuilding. The new executable was launched, closed with WM_CLOSE (exit 0), and launched again; the second remains running. Foreground focus and the saved configuration hash were preserved. The previous `session.bin` was deleted without opening or logging its content. Old noncredential lyric/image cache files were left unused. No Apple Music playback controls, target writes or remote calls were sent.

## Artwork bounds and limitations

Artwork comes from the current item's existing Artwork URI; it reuses the native worker's discovered model, without a new process-wide scan per image. Both the Apple model binary and system URI binary are gated by their verified hashes; cached RawUri/AbsoluteUri HSTRING copying also validates the URI implementation's known getter pointers. Unknown system layout, absent URI/string, unexpected URI shape and concurrent link changes are artwork misses, while otherwise valid lyrics/time continue.

The supported resource shape is `amp-artwork-id://<u64>.dbid/<uuid>_1.1`. On a background thread, Windows `FOLDERID_Music` locates `Apple Music`; at most 256 directory entries and 32 `.musiclibrary` candidates are considered. Only the observed `hfma`/160-byte/`1.7.0.155` header is accepted, with `+0x30` matching the native library ID. Duplicate matches are refused. File reads and database/image paths stay within canonical selected roots. SQLite opens read-only with query-only, trusted-schema disabled, 50ms busy timeout, a 150ms query progress deadline and row/value limits. Image files are bounded to 4MiB, checked against the index SHA-256 and decoded with existing allocation/dimension limits. Library headers are checked again after copying. These checks are not atomic filesystem/native transactions or complete ABA prevention.

At most two image jobs run concurrently; key changes detach old receivers. Missing images retry after three seconds. No network or guessed storefront fallback exists. Custom library locations outside the Music folder, Radio/Store alternative resource paths, different URI variants, unknown formats, multi-library migration and missing/evicted images remain unsupported; the overlay retains its neutral cover/background on a miss. This scope is documented in the product README.

Renderer, alpha composition, font sizes, bubble geometry, hold/fade, input regions and audio analysis were not changed. Their established checks remain indexed separately; a full desktop drag/alpha rerun was not needed for this resource and account removal. The lifecycle check is not audible-sync, long-run, cache-coverage or visual-design acceptance.
