# Rust refactor and removal of Python runtime

Recorded 2026-11-05. Machine-readable observations: [refactor.json](refactor.json). Architecture: [../architecture.md](../architecture.md).

## Result

Production source is grouped into playback, lyrics, Apple services, overlay and audio. The entry file only dispatches to CLI. Font setup/window startup left the entry file; session storage, WebView login and probe diagnostics have separate owners. Lyric model, parser and cache are separate. The playback runtime no longer reaches into the pending/cache/quality fields of the lyric pipeline. Large parser/UI test fixtures live in adjacent test modules.

The Python production reader and its tests were removed. The same Rust exe now runs a child with `--native-worker`. Verified profile constants and SHA-256 gating, query/read-only permissions, scan budgets, current-item traversal, existing string copying and final identity checks remain in place. Process handles use RAII. Worker failures retain version blocking and retry semantics; process replacement clears old backoff immediately. The parent still bounds receipt waits and shutdown. The small worker response queue is now bounded.

The optional real-mouse/pixel tests moved to `tests/desktop/`; they still use Python standard library as development tooling. Normal builds, runs and Rust tests need no Python. The native profile's sparse memory/lifecycle regression coverage was migrated to Rust and expanded for UTF-16 handling, bounded discovery continuation, live-handle replacement/EOF, and stale lyric results.

Eframe now enables Glow and bundled default fonts explicitly, removing unused WGPU/system-font/default integrations. Independent SMTC example dependencies are scoped to dev dependencies. Lockfile package count dropped from 566 to 447. The renderer remains Glow.

## Automated checks

- `cargo fmt --check`: passed.
- `cargo test --locked --all-targets`: 62 unit tests and 3 subprocess integration tests passed; 4 environment-dependent tests ignored by default.
- `cargo clippy --locked --all-targets -- -D warnings`: passed.
- Integration tests invoke the actual exe with an empty PATH, exercise sample protocol, stop/EOF, oversized commands, and disabled-source reporting with no identity fallback.

## Desktop and live observations

Before deleting the Python implementation, sequential samples from old and new workers had equal native song ID, queue ID, playing flag, duration and complete TTML. Their position observations differed by 2050ms across sequential startup/discovery; this is not a synchronized clock-accuracy comparison. Both workers exited with code zero, and no TTML body was printed.

After the final module/dependency changes:

- A live Rust worker with an empty PATH reached a native playing snapshot after six requests and returned existing TTML, then exited normally.
- The formal status command reached `ready` from native ID `1785187856`, queue `22231`, 32 lines and 171 timed units, Word quality; positions advanced during the short check. Output contains no lyric bodies or credentials.
- Artwork diagnostic read the current native ID and decoded a 128 × 128 cover. Synthetic preview rendering completed with the explicit Glow setup.
- Three seconds of the production audio worker yielded 59 peak samples and 58 spectrum samples. Audio remained in RAM.
- First overlay launch preserved foreground focus, owned a child `amlyric.exe`, closed through WM_CLOSE with exit code zero, and released its worker. A second launch also preserved focus and was left running with a Rust child.
- Cover/text dragging moved exactly [80,-40] physical pixels. Right/bottom resizing changed the intended dimension by 80/60 physical pixels and preserved focus. Persistence/stable-size assertions passed. The user's configuration and geometry were restored after testing (420 × 112 logical pixels at check start).
- All four native corner pixels matched the temporary backdrop color, rather than an opaque black corner. No desktop screenshot was saved by that check.

These are bounded migration and smoke checks. They do not establish long-term stability, protected audio/device-switch behavior, visual acceptance of every vocal combination, or audible synchronization. Native cached playback time and extreme fixed-height overflow limits are unchanged.
