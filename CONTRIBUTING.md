# Development

Build on Windows x64 with stable Rust. Runtime uses Windows curl and WebView2 for login; it does not require Python. See [architecture](docs/architecture.md) for ownership and [README](README.md) for product behavior.

Run the normal checks before committing:

```powershell
cargo fmt --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

Native model tests use deterministic sparse memory, not a live Apple process. Process integration tests invoke Cargo's built exe with an empty PATH; Apple Music need not be open. They verify worker startup/protocol, EOF/stop, bounded commands and disabled-source behavior. Do not replace missing native identity with SMTC or search to make a test pass.

Tests requiring desktop/network/audio are explicitly ignored. Build the real exe first; its worker is also used by the ignored artwork diagnostic:

```powershell
cargo build --locked
cargo test --locked visual_fixture -- --ignored --nocapture
cargo test --locked current_native_assets -- --ignored --nocapture
cargo test --locked live_meter -- --ignored --nocapture
cargo test --locked live_spectrum -- --ignored --nocapture
```

`AMLYRIC_UI_SCENE=duet`, `translation` or `short` selects another synthetic visual fixture. Generated screenshots go to the temporary directory. Generation and geometry assertions are not human visual acceptance.

Optional desktop checks require Python's standard library and exactly one live overlay. They briefly send real mouse input, preserve foreground focus and restore cursor/window geometry; they send no playback controls:

```powershell
python tests/desktop/corners.py
python tests/desktop/drag.py
python tests/desktop/resize.py
```

Store validation summaries under `docs/validation/`; log identities, timings, counts and outcomes only. Do not commit credentials, raw TTML or PCM. Keep historical research evidence distinct from current behavior. Profile updates must establish the new package/hash/layout before adding support; copying offsets into a permissive fallback is not validation.

Keep changes within the owning module. Lyrics have no UI/Windows dependencies; audio never selects a song or drives the lyric clock; overlay never resizes itself to fit content. Preserve 29px main vocals, independent concurrent parts, left/right singer anchoring, fixed user geometry and no-activate dragging.
