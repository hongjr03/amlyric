# Validation

Current implementation and build instructions are in the root [README](../../README.md). Counts and short checks below do not imply long-term host stability or audible synchronization accuracy.

| Area | Current evidence | Scope |
|---|---|---|
| Rust refactor / Python removal | [refactor.md](refactor.md), [refactor.json](refactor.json) | Module organization, deterministic model tests, actual worker without Python, live reads and desktop smoke checks |
| Fixed viewport / vocal hierarchy | [fixed-layout.md](fixed-layout.md) | User geometry, independent horizontal tracks, 29px main voice, compressed spacing and smaller backing |
| Process audio FFT | [spectrum.md](spectrum.md), [spectrum.json](spectrum.json) | RAM-only process capture, calibrated bands, short live observations; not device-switch/long-run acceptance |

Older records remain available as evidence for the implementation at that time:

- [External reader](external-reader.json), [status](external-reader-status.jsonl), [close](external-reader-overlay-close.json): previous Python helper, now migrated to Rust.
- [Initial mesh overlay](mesh-overlay.md): older automatic-height/two-line behavior superseded by fixed layout.
- [Desktop movement](desktop-drag.json), [corner pixels](desktop-corners.json): original native dragging and clipping fixes.
- [First production chain](production-chain.md): historical injected reader and SMTC fallback. Both paths were removed from production.

Research history is indexed in [docs/README.md](../README.md). No credentials, raw lyric bodies or audio are included in current validation summaries.
