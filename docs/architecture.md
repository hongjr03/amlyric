# Architecture

`main.rs` only declares modules and starts `cli::run`. The production executable contains the overlay and its read-only worker. Python is not part of runtime or automated Rust checks.

| Module | Owns | Main interface |
|---|---|---|
| `playback` | Observation loop, published state, request generations, quality/retry pipeline, local interpolation | `shared()`, `spawn()`, `ViewState`, `Snapshot`, `Phase` |
| `playback/native` | Child lifetime/protocol, verified profile, bounded discovery and snapshot consistency | `Client::start()`, `sample()`, `Observation`; internal worker entry |
| `lyrics` | Timed lyric model, validation, active voices/highlighting, TTML parsing, v3 cache | `parse()`, `Lyrics`, `Line`, `Syllable`, `Quality` |
| `apple` | DPAPI session, WebView login, authenticated catalog/token/lyric access | `session`, `login()`, `catalog` |
| `overlay` | Window startup, presentation state, animated bubble layout, artwork, background, fonts/config/native window handling | `run()` |
| `audio` | Worker-owned COM, session peaks, verified process-loopback roots, in-memory FFT | `Meter`, `Levels`, `Bands` |
| `cli` | Public command parsing, structure-only status/probe diagnostics | `run()` |
| `paths` | Application data directory | `data_dir()` |

The lyric model has no egui or Windows dependency. Its TTML parser and cache are separate implementations of parsing/storage responsibilities. The playback runtime orchestrates observation and publication; `pipeline.rs` owns complete-asset selection, retry scheduling, session errors and stale-request rejection. Pipeline internals are private: runtime does not manipulate pending/quality/cache fields.

```mermaid
flowchart LR
    AM[Apple Music process] -->|ReadProcessMemory| W[Rust worker]
    W -->|validated observations| P[Playback runtime]
    S[DPAPI session] --> A[Apple catalog]
    A -->|whole lyric assets| Q[Lyric pipeline]
    C[Versioned lyric cache] <--> Q
    P <--> Q
    P -->|immutable view state| O[Overlay]
    AM -->|process loopback in RAM| F[FFT and session meter]
    F -->|bands and peak only| O
```

## Native reader

`native/profile.rs` contains the exact package/hash and verified vtable RVAs. `process.rs` owns Windows handles with RAII and provides bounded byte reads and memory-region queries. `reader.rs` follows typed object edges and copies existing strings; no remote address is dereferenced in local Rust, and no target getter is called. Private memory and host interfaces have two adapters: Windows and sparse deterministic fixtures. Callers do not see them.

The parent launches `current_exe --native-worker`, exchanges sample/stop messages over anonymous pipes, bounds receipt waits, and owns shutdown. Worker EOF, stop, output failure and process replacement release owned read-only handles. Discovery is limited to 64 MiB/about 350ms per response and 2 GiB overall. Unsupported profiles block for that PID; temporary errors back off. PID changes clear old backoff so a new process can be read immediately.

The internal worker protocol contains TTML in memory and pipes, never in command arguments or diagnostic logs. `status` prints only identity/state/counts. Version validation and snapshot checks remain observations rather than atomic target transactions or complete ABA prevention.

## Presentation invariants

Only active voices enter; finished voices remain briefly for presentation. Each original and translation has its own bubble; backing parts keep independent lifetimes and can outlive parents. Main voice font stays at 29, secondary vocals remain smaller/dimmer, and genuine word ranges preserve original UTF-8 indices. Text wraps at a stable width. The cover stays 64×64 logical pixels regardless of wrapping or vocal count. Single-line main originals are equally high. Top placement anchors the original's top to the cover's top, puts translation above it and grows downwards; bottom placement anchors the original's bottom to the cover's bottom, puts translation below it and grows upwards. A single side determines horizontal alignment for every voice, with agent identity retained for color rather than anchoring. Exiting bubbles remain fully opaque for 240ms, then fade over 180ms while retaining their slot; only after removal do remaining bubbles approach their new positions. A late end frame consumes the elapsed part of the hold. Reduced motion retains the hold and removes immediately afterward. New voices still enter on their real TTML start. Seeks clear expired presentation state; no instrumental-gap history is selected by the lyric model.

Rendering uses WGPU DX12 with `DxgiFromVisual`: wgpu owns the DirectComposition device/visual and commits the premultiplied-alpha swapchain. The default HWND swapchain discards desktop alpha, which previously made fades darken to black. The native window does not force `WS_EX_LAYERED` or constant-alpha attributes; rounded HWND regions continue to define input islands independently of pixel alpha. Both the app and desktop fixtures share the same renderer options.

The native canvas covers one monitor's working area, while its HWND region is the union of visible rounded bubbles and cover. Unused space passes input to other processes. `app` owns physical cover-anchor persistence and drag state; `layout` owns text preparation, active/retiring entries and geometry; `window` owns monitor coordinates, pointer capture and GDI region lifetimes. Dragging shifts every entry as a group, and release selects the horizontal alignment and growth direction. The old fixed dimensions and edge resizing have been superseded by this design.

The native cached position remains the timing source. FFT drives decoration only. No audio-derived timing correction, identity substitution or manual offset exists.

## Project evidence

`tests/native_worker.rs` tests the real executable with an empty PATH, including normal stop, EOF and disabled-source behavior. Model/lifecycle fixtures live next to their private implementations. Large UI/parser test fixtures have their own `tests.rs` so production files remain navigable. Optional interactive checks live under `tests/desktop/`.

`docs/validation/README.md` indexes current checks and labels historical ones. Raw research evidence remains under its original paths to preserve cross-references. Historical injection tools are recoverable from Git; they do not enter the build.
