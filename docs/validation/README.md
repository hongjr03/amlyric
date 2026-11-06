# Validation

Current implementation and build instructions are in the root [README](../../README.md). Counts and short checks below do not imply long-term host stability or audible synchronization accuracy.

| Area                                    | Current evidence                                                                            | Scope                                                                                                                         |
| --------------------------------------- | ------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| Cover-anchored voice tones | [voice-tones.md](voice-tones.md), [voice-tones.json](voice-tones.json) | Per-agent fixed cover tone, CIEDE2000 max-min assignment over co-active pairs, mesh-scale fallback |
| Lyric sources / client asset fallback | [lyrics-source.md](lyrics-source.md), [lyrics-source.json](lyrics-source.json) | Installed TTML vs fetched-but-not-installed asset, exact catalog identity, bounded retries, zero-window limit |
| Workspace / missing-lyrics UI / cleanup | [workspace.md](workspace.md), [workspace.json](workspace.json) | Independent crates, current desktop input/alpha, cover-only missing-lyrics fixture, preserved config and restart |
| Store cache artwork regression          | [artwork-store.md](artwork-store.md), [artwork-store.json](artwork-store.json)              | Native dbid=1/2 routing, exact original cached image decode, Store/Radio isolation and fixed-window restart                   |
| Client-only resources / account removal | [client-resources.md](client-resources.md), [client-resources.json](client-resources.json)  | No account/HTTP fallback, current native TTML, exact local Artwork lookup, fresh-data and lifecycle checks                    |
| Bubble UI / desktop input               | [bubbles.md](bubbles.md), [bubbles-desktop.json](bubbles-desktop.json)                      | Four-corner baseline/height/alignment, independent timed bubbles, actual Rust region passthrough and nonactivating group drag |
| Bubble fade / desktop alpha             | [bubbles.md](bubbles.md#desktop-alpha-regression), [bubbles-alpha.json](bubbles-alpha.json) | Actual desktop RGB over another process, DirectComposition alpha, 240ms hold followed by 180ms fade                           |
| Rust refactor / Python removal          | [refactor.md](refactor.md), [refactor.json](refactor.json)                                  | Module organization, deterministic model tests, actual worker without Python, live reads and desktop smoke checks             |
| Process audio FFT                       | [spectrum.md](spectrum.md), [spectrum.json](spectrum.json)                                  | RAM-only process capture, calibrated bands, short live observations; not device-switch/long-run acceptance                    |

Older records remain available as evidence for the implementation at that time:

- [Fixed viewport](fixed-layout.md): former user-sized rectangular window, compressed spacing and horizontal tracks; superseded by bubbles.
- [External reader](external-reader.json), [status](external-reader-status.jsonl), [close](external-reader-overlay-close.json): previous Python helper, now migrated to Rust.
- [Initial mesh overlay](mesh-overlay.md): older automatic-height/two-line behavior superseded by fixed layout.
- [Desktop movement](desktop-drag.json), [corner pixels](desktop-corners.json): original native dragging and clipping fixes.
- [First production chain](production-chain.md): historical injected reader and SMTC fallback. Both paths were removed from production.

Research history is indexed in [docs/README.md](../README.md). No credentials, raw lyric bodies or audio are included in current validation summaries.
