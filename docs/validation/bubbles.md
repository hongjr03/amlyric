# Bubble overlay integration

The approved design study is now implemented in the Rust/egui/Glow overlay. The browser page remains a synthetic reference; normal use does not require a browser, Node or Python.

## Current behavior

- The cover remains **64×64 logical pixels** at all times. Main originals use 29px bold text and a 64px minimum height; backing uses 18px, translations 14px (12px for backing translations). Long originals wrap without shrinking or elision.
- **Top placement:** cover top is the reference edge, main original top aligns to it, translation sits above it, wrapping and existing groups extend downwards. **Bottom placement:** cover bottom is the reference edge, original bottom aligns, translation sits below it, groups extend upwards. Wrapping never changes the cover dimensions or position.
- One horizontal side governs all originals/translations/backing, independent of agent. Left placement aligns left, right placement aligns right. Original agent identity is retained for color/association.
- Shared 14px corners, 14px horizontal inset/gap, 8px vertical inset. Original/translation and related backing gaps are 4px, unrelated group gaps 10px.
- Active leads and backgrounds retain independent lifetimes. Translation follows the original. Ending begins a 180ms fade; the outgoing group retains its slot until faded, then others approach the freed space continuously. Instrumental gaps retain no historical line. Seeking clears expired presentation state. Pause freezes the lyric clock/background while placement/opacity can settle.
- A single native canvas covers the current monitor's working area. Its actual HWND region contains only the rounded cover and visible bubble surfaces, including individual translations. Empty space is excluded from drawing/input. This supersedes the former fixed rectangle and edge resizing.
- Pointer capture moves the whole group without activation. Cover-anchor coordinates are physical desktop pixels; text and geometry use DPI-adjusted logical pixels. Releasing chooses the horizontal side and vertical growth direction. Config migrates the former cover's left edge and bottom baseline, then saves `anchor` and `bubble_width`.
- Existing native identity, complete-asset selection, real TTML highlighting, artwork and process audio FFT remain the data sources. No fabricated word timing, playback commands or offset adjustment were added.

## Automated checks

`cargo fmt --check`, `cargo test --locked --all-targets`, strict all-target Clippy and `cargo build --locked` passed. **64 unit tests + 3 actual-subprocess integration tests** passed; four environment tests remain ignored by default.

Bubble regressions cover four-direction alignment and translation placement, fixed main font/geometry when backing arrives, independent accompaniment after its parent, full wrapped text above a fixed-size cover, deterministic real TTML highlighting, seek/gap removal, continuous movement and retained exit slots. A 15-second sequence sampled at 60Hz in each corner found no intersecting bubble rectangles when both opacities exceeded 0.5. Whole-group translation preserves each entry's geometry.

The design page also passed 24 four-corner/time geometry cases, fixed 64px cover checks, translation-side checks, stable main typography, mobile bounds and all four full motion runs. These are geometry checks and generated previews, not human visual acceptance.

## Actual Windows renderer

Run `python tests/desktop/bubbles.py` explicitly. It launches ignored Rust fixtures using the real app/renderer, waits for screenshot completion, sends real mouse input and restores cursor/config. It sends no playback controls.

[Recorded desktop results](bubbles-desktop.json) cover six scenes: translation in all four corners, plus wrapped duet/backing at both top corners, at 200% DPI on a 5120×2784 physical working area.

- Main originals align to the appropriate cover edge; top translations are above the baseline, bottom translations below it. Cover remains 64×64 even with a wrapped primary.
- Cover and lyric drags each produce `[40,-20]` physical movement, preserving foreground focus.
- Dragging a left group across the screen and releasing puts the cover on the right and gives original/translation a common right edge, without activating it.
- Gap/corner hit tests exclude the overlay. For each case a **different process** provides a temporary backdrop; a real gap click arrives there. Screen `GetPixel` also matches its exact solid color, establishing actual desktop transparency rather than relying on a Glow screenshot alpha channel.
- Every fixture exits normally; the test restores config and cursor. An initial harness failure was due to starting mouse input while synchronous screenshot encoding blocked the fixture UI; the harness now waits for the screenshot-ready marker before sending input.

## Shipped executable smoke check

[Live results](bubbles-live.json): first launch of the shipped exe closed via WM_CLOSE with exit code 0; second launch remains running with exactly one native worker child and no orphan worker from the closed launch. Foreground stayed unchanged and anchor `[227,2458]` survived restart. It came from the former logical position `[93.5,1209]` with 420×112 geometry at 200% DPI, preserving the old cover edge/baseline. No playback controls were sent.

Native status returned song `547978568`, queue `22615`, paused at 65579ms, 25 lines, Line quality. It correctly reports no real timed units for that asset. This validates the current paused native chain and display; synthetic timelines cover continuous vocal transitions. It does not establish new audible synchronization accuracy or long-term stability. Mixed-DPI cross-monitor movement and sustained GPU/compositor cost of the monitor-sized transparent canvas have not received extended acceptance testing.
