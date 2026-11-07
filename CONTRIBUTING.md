# Development

Build on Windows x64 with stable Rust and a DX12-capable adapter. Runtime has no extra login, HTTP client, curl, WebView2 or Python dependency. SQLite is bundled for read-only client artwork indices. See [architecture](docs/architecture.md) for ownership and [README](README.md) for product behavior.

Run the normal checks before committing:

```powershell
cargo fmt --all --check
cargo test --workspace --locked --all-targets
cargo clippy --workspace --locked --all-targets -- -D warnings
```

A pinned toolchain is also available on any host through the flake. Only `amlyric-core` and `amlyric-ffi` are platform-neutral; the root crate, `amlyric-playback` and `amlyric-audio` reach into Win32 and are deliberately not built here.

```bash
nix develop                       # cargo, rustc, rustfmt, clippy
cargo test -p amlyric-core        # model, clock, geometry, tones and flow on any host
cargo test -p amlyric-ffi         # the C ABI the macOS app links
nix flake check                   # cargo fmt --check + the same model tests, hermetic
```

The macOS port is built with the Swift toolchain from Xcode Command Line Tools (`cd macos && swift build`); Nix does not provide Swift for Darwin. `macos/.build` is ignored, so the flake source stays small.

Native model tests use deterministic sparse memory, not a live Apple process. Process integration tests invoke Cargo's built exe with an empty PATH; Apple Music need not be open. They verify worker startup/protocol, EOF/stop, bounded commands and disabled-source behavior. Do not replace missing native identity with SMTC or search to make a test pass.

Tests requiring a desktop, current client resources or audio are explicitly ignored. Build the real exe first; its worker is also used by the ignored artwork diagnostic:

```powershell
cargo build --locked
cargo test --locked visual_fixture -- --ignored --nocapture
cargo test --locked current_native_assets -- --ignored --nocapture
# Optional: AMLYRIC_TEST_ARTWORK_URI=<exact previously observed native URI>
cargo test --locked cached_native_artwork_probe -- --ignored --nocapture
cargo test --locked -p amlyric-audio live_meter -- --ignored --nocapture
cargo test --locked -p amlyric-audio live_spectrum -- --ignored --nocapture
```

Optional client-asset probe (counts only, no lyric text) reads the response the client already cached for one catalog id:

```powershell
$env:AMLYRIC_TEST_ADAM_ID = "1598246571"
cargo test --locked -p amlyric-playback cache::tests::cached_asset_probe -- --ignored --nocapture
```

`AMLYRIC_UI_SCENE=duet`, `translation`, `short` or `no-lyrics` selects another synthetic visual fixture. Generated screenshots go to the temporary directory. Generation and geometry assertions are not human visual acceptance.

Optional desktop checks require Python's standard library. The bubble check launches six synthetic Rust fixtures and briefly sends real mouse input, preserves foreground focus and restores cursor/config; it sends no playback controls. Former fixed-window corner/drag/resize scripts and the region-only experiment were removed. `win32.py` supplies shared input helpers; `bubble_region.py --host x y` supplies the independent-process backdrop. Current checks are:

```powershell
python tests/desktop/bubbles.py
python tests/desktop/bubble_alpha.py
```

The alpha check samples actual desktop pixels over an independent-process backdrop at six opacities. It verifies the production WGPU DX12 DirectComposition path; rendered screenshot alpha and hit-test regions alone cannot establish correct desktop fades. Run desktop checks sequentially, close an overlapping live overlay normally, and avoid moving the mouse during the drag check. The alpha probe overrides only test-fixture surfaces and never writes user config.

Store validation summaries under `docs/validation/`; log identities, timings, counts and outcomes only. Do not commit credentials, raw TTML or PCM. Keep historical research evidence distinct from current behavior. Profile updates must establish the new package/hash/layout before adding support; copying offsets into a permissive fallback is not validation.

Keep changes within the owning crate/module. Use `name.rs` plus `name/` for ordinary modules, never `name/mod.rs`; crate roots use `lib.rs`. Each library must compile independently. Core has no UI/Windows dependencies; audio never selects a song or drives the lyric clock. Preserve 29px main vocals, independent concurrent parts, real word timing, common side alignment, cover baseline and nonactivating whole-group dragging. Fixed viewport dimensions, singer-based side assignment and edge resizing are historical behavior superseded by the approved bubble design. Native input regions must follow the animated visible surfaces; empty space must pass input through to other applications.
