# Store artwork cache regression

The reported current song (`1025212473`, queue `21710`) had an existing native Artwork URI with authority **`1.dbid`** and UUID **`3CC3BF0D-32C4-4C4B-88F7-7C62636D580E`**. The client already had its 800×800 JPEG in **Store_1**; the SQLite image hash matched. The resolver introduced during account removal only searched `.musiclibrary` headers, whose database ID was `2472523948121972822`, so it returned a cover miss. This was missing cache-route coverage, not a login requirement or a missing client image.

Original reproduction:

```text
cargo test --locked --bin amlyric overlay::artwork::tests::current_native_assets -- --ignored --exact --nocapture
FAILED: verified local cover decode
```

A deterministic regression was then added at the filesystem/resource-selection seam: a valid exact native URI, headerless Store_1 index/image, and no user Music library. It returned `None` before the fix. It now passes, and checks that Store pixels cannot satisfy a Radio URI, traversal keys are rejected, and the same rules work for a Radio_2 fixture. Main-library header/hash/conflict tests remain in place.

## Verified routing

[artwork_cache_layout.py](../../examples/artwork_cache_layout.py) captures bounded static disassembly in [artwork-store-routing.json](../research/artwork-store-routing.json). It resolves the exact installed package through `GetPackagePathByFullName`, then requires AMPLibraryAgent SHA-256 **`1fb27b064ae71bbf71ec7e99209dd1b9640e9f042ce6201269e994181afae0c4`** before inspecting code.

- Store setup sets its database ID to **1** and passes `Store` with that ID to the cache-directory helper.
- Radio setup sets its ID to **2** and passes `Radio` with that ID.
- The cache helper builds **`%S_%llu`**, the prefix followed by the actual database ID. Additional artwork DB kind 4 selects Store; kind 5 selects Radio.

Production accepts these two fixed namespaces only after verifying the installed Apple service profile and the exact agent binary hash; the immutable installed-package check is cached for the process lifetime. Paths come from the Windows LocalAppData known folder and the exact package family, not the application-data override used by test harnesses. The resolver selects the matching Store_1/Radio_2 directory directly, never scans all caches for the first UUID. A conflict with a user-library header claiming the same reserved ID is rejected.

Both routes reuse the existing read-only SQLite, canonical path, row/size/time bounds, image SHA-256 and decode validation. Music-library header lookup continues for other library IDs. Absence of a Music directory no longer prevents a valid package cache lookup. No account, storefront, HTTP fallback, injection or remote calls were introduced.

## Verification and limits

[artwork-store.json](artwork-store.json) records the original exact asset and successful decode after the fix. The original song naturally changed during diagnosis, so an ignored test accepting a previously observed exact native URI was used to verify **the same original cached image**, rather than claiming a later current-song success fixed that specific image. The separate current-native-resource test also passed for the then-current song `1808910365`.

```text
cargo fmt --check
cargo test --locked --all-targets       58 passed, 5 ignored; 4 subprocess tests passed
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
```

The additional ignored test is `cached_native_artwork_probe`; supply `AMLYRIC_TEST_ARTWORK_URI` with an exact previously copied native URI. It prints only resource identity and decoded size. The existing current-native test remains available.

The overlay was normally closed and restarted with the fixed exe, foreground focus and saved config unchanged. No playback controls were sent. Actual desktop image contents were not visually inspected by the model; decoder/resource checks establish the retrieval fix, not a pixel-level visual acceptance. Radio routing has static proof and a regression fixture but no new live radio sample. Custom media libraries outside Music, unsupported URI variants, eviction and unknown client versions remain conservative misses.
