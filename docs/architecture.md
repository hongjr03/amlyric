# Architecture

`main.rs` imports three workspace libraries and starts `cli::run`. The production executable contains the overlay and its read-only worker. Python is not part of runtime or automated Rust checks. Ordinary modules use `name.rs` with a `name/` directory for children; crate roots use `lib.rs`. There are no `mod.rs` files.

| Crate | Dependencies within workspace | Owns |
| --- | --- | --- |
| `amlyric` (root) | core, playback, audio | CLI, overlay, local artwork, configuration |
| `amlyric-core` | none | TTML parsing, timed lyric model, playback clock and bubble geometry; no Windows/UI dependency |
| `amlyric-playback` | core | Read-only native reader, worker protocol/lifetime, client asset fallback, resource state |
| `amlyric-audio` | none | Process capture, session meter, FFT; no lyric or playback-state dependency |

Each library compiles independently with `cargo check -p <crate> --lib`. The application imports them under the short names `lyrics` (the core crate), `playback` and `audio`. Native process/memory adapters and the resolver remain private; splitting crates does not introduce a plugin layer or new executable.

| Module            | Owns                                                                                                                 | Main interface                                                      |
| ----------------- | -------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------- |
| `playback`        | Observation loop, current native resources, published state                                                          | `shared()`, `spawn()`, `ViewState`, `Snapshot`, `Phase`             |
| `playback/native` | Child lifetime/protocol, verified profile, bounded discovery and snapshot consistency                                | `Client::start()`, `sample()`, `Observation`; internal worker entry |
| `core` (as `lyrics`) | Timed lyric model, validation, active voices/highlighting, TTML parsing, playback clock                           | `parse()`, `Lyrics`, `Line`, `Syllable`, `Quality`, `clock::PlaybackClock` |
| `core/layout`     | Cover-anchored bubble geometry, entrance/hold/fade state, scene output via a `TextEngine` seam                        | `Plan`, `Scene`, `Surface`, `TextEngine`, `Tones`                   |
| `overlay`         | Window startup, egui shaping/painting adapter, artwork, background, fonts/config/native window handling               | `run()`, `layout::EguiText`                                         |
| `audio`           | Worker-owned COM, session peaks, verified process-loopback roots, in-memory FFT                                      | `Meter`, `Levels`, `Bands`                                          |
| `cli`             | Public command parsing, structure-only status diagnostics                                                            | `run()`                                                             |
| `paths`           | Application data directory                                                                                           | `data_dir()`                                                        |

`playback/cache.rs` reads the client's own fetched `syllable-lyrics` responses only when the current item has no installed TTML. It matches `playParams.catalogId` against the native AdamId exactly, bounds directories/files/size, prefers the newest copy of the same resource, and retries a bounded number of times per track, watching only newly written files after the first attempt. `playback/warm.rs` covers the case where the client would never ask for lyrics itself: it finds the client window's `LyricsToggleButton` through UI Automation, enables it, and restores the previous state as soon as a document appears (at most 6 s, checked every 100 ms), with attempts at 0/6/15 s per track. It never activates a window and never overrides a state the user changed. `Snapshot::lyric_source` records `native` or `client_cache` so diagnostics never confuse the two. The lyric model has no egui or Windows dependency. Playback publishes only the current native TTML, including replacement and removal; no quality floor retains an independently acquired old asset. The former account/session, catalog HTTP, lyric pipeline and versioned disk cache modules have been removed. `login`, `logout`, `probe` and storefront arguments are rejected. There is no production network client or credential storage.

```mermaid
flowchart LR
    AM[Apple Music process] -->|ReadProcessMemory| W[Rust worker]
    W -->|current TTML and exact artwork key| P[Playback runtime]
    P -->|immutable view state| O[Overlay]
    L[Client library header and artwork SQLite] -->|verified local image| O
    AM -->|process loopback in RAM| F[FFT and session meter]
    F -->|bands and peak only| O
```

## Native reader

`crates/playback/src/native/profile.rs` contains the exact package/hash and verified vtable RVAs. `process.rs` owns Windows handles with RAII and provides bounded byte reads and memory-region queries. `reader.rs` follows typed object edges and copies existing strings; no remote address is dereferenced in local Rust, and no target getter is called. Private memory and host interfaces have two adapters: Windows and sparse deterministic fixtures. Callers do not see them.

The parent launches `current_exe --native-worker`, exchanges sample/stop messages over anonymous pipes, bounds receipt waits, and owns shutdown. The root CLI dispatches that flag to the playback library's worker entry. The explicit executable constructor also supports diagnostics hosted by Cargo's test harness; no test-only library API is exposed. Worker EOF, stop, output failure and process replacement release owned read-only handles. Discovery is limited to 64 MiB/about 350ms per response and 2 GiB overall. Unsupported profiles block for that PID; temporary errors back off. PID changes clear old backoff so a new process can be read immediately.

The internal worker protocol contains TTML in memory and pipes, never in command arguments or diagnostic logs. `status` prints only identity/state/counts and native artwork availability. Artwork reads reuse the existing discovered reader: the verified Artwork vtable points to an existing URI; the system URI module hash and both known getter addresses gate cached HSTRING reads. No getter is invoked. URI/layout failure is an artwork miss and does not block lyrics. Snapshot and artwork links are rechecked, but remain observations rather than atomic target transactions or complete ABA prevention.

`overlay/voices.rs` gives every agent a fixed tone derived from the current cover: CIELAB hue families of the artwork, a lightness band that keeps lyric text above 7:1 contrast, and a CIEDE2000 max-min assignment restricted to the agent pairs that actually sing together. Near-monochrome covers fall back to a lightness ladder plus a mesh sampling scale, which is texture rather than a symbol. Single-voice documents keep the shared cover mesh unchanged. `overlay/artwork/cache.rs` routes the verified client's reserved database IDs 1/2 directly to package Store_1/Radio_2 caches; the installed service and agent binary hashes gate that mapping, and the Windows LocalAppData known folder locates the exact package family. Other IDs resolve through uniquely matching library headers under the Windows Music known folder's `Apple Music/*.musiclibrary` directories. Discovery has entry/library limits, accepts only the observed `hfma` header/version, and rejects duplicate library IDs. SQLite uses read-only open, query-only/trusted-schema settings, a busy timeout, query progress deadline and bounded rows/values. Images remain within canonical library roots, have size/decode bounds, and must match the index SHA-256; library headers are rechecked. At most two background jobs run; changing native identity detaches obsolete results, misses retry after three seconds. Unsupported locations, URI forms, uncached strings, evicted files and unknown formats retain neutral artwork. No old amlyric image/lyric cache or default storefront is used.

## Presentation invariants

Only active voices enter; finished voices remain briefly for presentation. Missing native lyrics leave only the cover; no missing-lyrics text or empty status bubble is created. Waiting-for-player and source-unavailable diagnostics remain. Each original and translation has its own bubble; backing parts keep independent lifetimes and can outlive parents. Main voice font stays at 29, secondary vocals remain smaller/dimmer, and genuine word ranges preserve original UTF-8 indices. Text wraps at a stable width. The cover stays 64×64 logical pixels regardless of wrapping or vocal count. Single-line main originals are equally high. Top placement anchors the original's top to the cover's top, puts translation above it and grows downwards; bottom placement anchors the original's bottom to the cover's bottom, puts translation below it and grows upwards. A single side determines horizontal alignment for every voice, with agent identity retained for color rather than anchoring. Exiting bubbles remain fully opaque for 240ms, then fade over 180ms while retaining their slot; only after removal do remaining bubbles approach their new positions. A late end frame consumes the elapsed part of the hold. Reduced motion retains the hold and removes immediately afterward. New voices still enter on their real TTML start. Seeks clear expired presentation state; no instrumental-gap history is selected by the lyric model.

Rendering uses WGPU DX12 with `DxgiFromVisual`: wgpu owns the DirectComposition device/visual and commits the premultiplied-alpha swapchain. The default HWND swapchain discards desktop alpha, which previously made fades darken to black. The native window does not force `WS_EX_LAYERED` or constant-alpha attributes; rounded HWND regions continue to define input islands independently of pixel alpha. Both the app and desktop fixtures share the same renderer options.

The native canvas covers one monitor's working area, while its HWND region is the union of visible rounded bubbles and cover. Unused space passes input to other processes. `app` owns physical cover-anchor persistence and drag state; `core::layout` owns text preparation, active/retiring entries and geometry; `overlay/layout` implements the egui `TextEngine` (shaping and word-timed highlighting) and paints the returned scene; `window` owns monitor coordinates, pointer capture and GDI region lifetimes. Because measurement is a trait, the same geometry runs against a deterministic engine in tests and, later, against CoreText. Dragging shifts every entry as a group, and release selects the horizontal alignment and growth direction. The old fixed dimensions and edge resizing have been superseded by this design.

The native cached position remains the timing source. FFT drives decoration only. No audio-derived timing correction, identity substitution or manual offset exists.

## Project evidence

`tests/native_worker.rs` tests the real executable with an empty PATH, including normal stop, EOF and disabled-source behavior. Model/lifecycle fixtures live next to their private implementations in the owning crate. Large UI/parser test fixtures have their own `tests.rs` so production files remain navigable. Optional interactive checks live under `tests/desktop/`: `bubbles.py`, `bubble_alpha.py`, their independent-process backdrop and `win32.py` helpers. Former fixed-window corner/resize/drag checks and the synthetic region-only experiment were removed; the current checks exercise real Rust windows and actual desktop pixels.

`docs/validation/README.md` indexes current checks and labels historical ones. Raw research evidence remains under its original paths to preserve cross-references. Historical injection tools are recoverable from Git; they do not enter the build.
