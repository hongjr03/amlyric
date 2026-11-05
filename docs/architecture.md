# Architecture

`main.rs` only declares modules and starts `cli::run`. The production executable contains the overlay and its read-only worker. Python is not part of runtime or automated Rust checks.

| Module | Owns | Main interface |
|---|---|---|
| `playback` | Observation loop, published state, request generations, quality/retry pipeline, local interpolation | `shared()`, `spawn()`, `ViewState`, `Snapshot`, `Phase` |
| `playback/native` | Child lifetime/protocol, verified profile, bounded discovery and snapshot consistency | `Client::start()`, `sample()`, `Observation`; internal worker entry |
| `lyrics` | Timed lyric model, validation, active voices/highlighting, TTML parsing, v3 cache | `parse()`, `Lyrics`, `Line`, `Syllable`, `Quality` |
| `apple` | DPAPI session, WebView login, authenticated catalog/token/lyric access | `session`, `login()`, `catalog` |
| `overlay` | Window startup, presentation state, fixed viewport layout, artwork, background, fonts/config/native window handling | `run()` |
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

User dimensions never change in response to playback. Current active parts own independent one-line tracks and translations. Main voice font stays at 29, secondary vocals remain smaller/dimmer, agent parity determines left/right anchoring, and genuine word ranges preserve original UTF-8 indices. Compression affects spacing first and subordinate fonts next. Extreme vertical overflow pans inside the viewport.

Native cached position remains the timing source. FFT drives decoration only. No audio-derived timing correction, identity substitution or manual offset exists.

## Project evidence

`tests/native_worker.rs` tests the real executable with an empty PATH, including normal stop, EOF and disabled-source behavior. Model/lifecycle fixtures live next to their private implementations. Large UI/parser test fixtures have their own `tests.rs` so production files remain navigable. Optional interactive checks live under `tests/desktop/`.

`docs/validation/README.md` indexes current checks and labels historical ones. Raw research evidence remains under its original paths to preserve cross-references. Historical injection tools are recoverable from Git; they do not enter the build.
