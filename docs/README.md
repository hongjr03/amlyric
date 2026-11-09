# Documentation

Current behavior is described by the root [README](../README.md).

- [Bubble motion study](design/bubbles/README.md): interactive reference for the shipped bubble layout; [Rust integration evidence](validation/bubbles.md).
- [Architecture](architecture.md): module ownership, data flow, worker and presentation invariants.
- [Development](../CONTRIBUTING.md): automated and interactive checks, evidence conventions.
- [Validation index](validation/README.md): current results and clearly labeled historical records.
- [Native external reader](research/native-external-reader.md): verified layout and consistency limits; implementation is now Rust.
- [Upgrade compatibility and agent IPC](research/agent-ipc.md): why the version gate broke a no-op upgrade, and why the agent's own COM channel is single-tenant.

Research records retain original paths and dates. They document observations and abandoned approaches; old source filenames, injection commands and fallback behavior in historical records do not describe current production code.

- [Workspace and test cleanup](validation/workspace.md): four crates, modern Rust module layout, cover-only missing-lyrics state and current desktop checks.
- [Lyric sources](research/lyrics-demand.md): client asset vs installed TTML, cache fallback, window requirement and bounded lookup policy.
- [Store artwork fix](validation/artwork-store.md): verified native database IDs → package Store/Radio caches, resolving the reported missing 800×800 cover.
- [Client-only resource implementation](validation/client-resources.md): extra account/HTTP removal, current TTML and verified native artwork → local library image.
- [Client cache investigation](research/client-cache.md): historical lyric audit and the native Artwork research that led to the current implementation.
- [No extra login follow-up](research/no-login-resources.md): historical fresh-data lyrics checks and native `.dbid` → library header → local artwork evidence; implementation now documented above.
- [Cover palette and lead voice study](design/voices/README.md): cover-derived stable voice colors, single-voice mesh and smooth transitions; not shipped.
- [Lyrics research](research/apple-music-lyrics.md)
- [Playback clock investigation](research/native-playback-clock.md)
- [Clock/COM follow-up](research/native-playback-followup.md)
- [Timing experiment and Frida crash](research/native-time-current.md)

The old injection tools were removed from the working project and can be inspected in commit `3b44786`. The former Python production reader is preserved in commit `a1837b5`; it has been replaced by `crates/playback/src/native.rs` and its child modules and is no longer needed to run the application.
