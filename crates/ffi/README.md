# amlyric-ffi

C ABI over `amlyric-core`, so the macOS app can run the same lyric model,
geometry, palette, tones, mesh and clock as the Windows build. The contract is
[`include/amlyric.h`](include/amlyric.h); `src/lib.rs` only adapts handles and
time.

## Build

```bash
cargo build -p amlyric-ffi --release        # target/release/libamlyric_ffi.a
```

The library is a `staticlib` plus an `rlib` (for Rust tests). It has no
platform dependencies beyond the core, so it also builds on Linux and Windows.

## Use from Swift

```bash
swiftc -I crates/ffi/include -L target/release -lamlyric_ffi app.swift
```

`include/module.modulemap` exposes the header as `import CAmlyric`. A SwiftPM
target can use a system-library target with the same module map and
`-L target/release -lamlyric_ffi` linker flags.

## Verification

```bash
cargo test -p amlyric-ffi
swiftc -I crates/ffi/include -L target/release -lamlyric_ffi \
    crates/ffi/smoke.swift -o /tmp/amlyric-ffi-smoke && /tmp/amlyric-ffi-smoke
```

## Rules

- Every `Amlyric*` pointer is caller-owned; release it with the matching
  `_free`.
- `AmlyricSurface.text` borrows plan-owned storage until the next
  `amlyric_plan_update`/`amlyric_plan_configure` on that plan, or until the
  plan is freed. Copy it before then.
- The measure callback is invoked only during configure/update and is never
  retained.
- Times are monotonic seconds from one clock (`ProcessInfo.systemUptime` on
  macOS). The ABI maps them onto a per-handle origin, so only differences
  matter.
- `amlyric_tones_new` results are copied into the plan; free them right after
  `amlyric_plan_new`.
