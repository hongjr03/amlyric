# Bubble overlay integration

The approved design study is now implemented in the Rust/egui/WGPU DX12 overlay, presented through a DirectComposition visual. The browser page remains a synthetic reference; normal use does not require a browser, Node or Python.

## Current behavior

- The cover remains **64×64 logical pixels** at all times. Main originals use 29px bold text and a 64px minimum height; backing uses 18px, translations 14px (12px for backing translations). Long originals wrap without shrinking or elision.
- **Top placement:** cover top is the reference edge, main original top aligns to it, translation sits above it, wrapping and existing groups extend downwards. **Bottom placement:** cover bottom is the reference edge, original bottom aligns, translation sits below it, groups extend upwards. Wrapping never changes the cover dimensions or position.
- One horizontal side governs all originals/translations/backing, independent of agent. Left placement aligns left, right placement aligns right. Original agent identity is retained for color/association.
- Shared 14px corners, 14px horizontal inset/gap, 8px vertical inset. Original/translation and related backing gaps are 4px, unrelated group gaps 10px.
- Active leads and backgrounds retain independent lifetimes. Translation follows the original. Ending holds full opacity for 240ms and then fades over 180ms; the outgoing group retains its slot until faded, then others approach the freed space continuously. New lines still enter at their true start. Reduced motion keeps the hold and removes without fading. Instrumental gaps select no historical line. Seeking clears expired presentation state. Pause freezes the lyric clock/background while placement/opacity can settle.
- A single native canvas covers the current monitor's working area. Its actual HWND region contains only the rounded cover and visible bubble surfaces, including individual translations. Empty space is excluded from drawing/input. This supersedes the former fixed rectangle and edge resizing.
- Pointer capture moves the whole group without activation. Cover-anchor coordinates are physical desktop pixels; text and geometry use DPI-adjusted logical pixels. Releasing chooses the horizontal side and vertical growth direction. Config migrates the former cover's left edge and bottom baseline, then saves `anchor` and `bubble_width`.
- Existing native identity, complete-asset selection, real TTML highlighting, artwork and process audio FFT remain the data sources. No fabricated word timing, playback commands or offset adjustment were added.

## Automated checks

`cargo fmt --check`, `cargo test --locked --all-targets`, strict all-target Clippy and `cargo build --locked` passed. **66 unit tests + 3 actual-subprocess integration tests** passed; four environment tests remain ignored by default.

Bubble regressions cover four-direction alignment and translation placement, fixed main font/geometry when backing arrives, independent accompaniment after its parent, full wrapped text above a fixed-size cover, deterministic real TTML highlighting, seek/gap removal, late end frames, reduced-motion hold, next-line entry during the previous hold, continuous movement and retained exit slots. A 15-second sequence sampled at 60Hz in each corner found no intersecting bubble rectangles when both opacities exceeded 0.5. Whole-group translation preserves each entry's geometry.

The design page also passed 24 four-corner/time geometry cases, fixed 64px cover checks, translation-side checks, stable main typography, mobile bounds and all four full motion runs. These are geometry checks and generated previews, not human visual acceptance.

## Actual Windows renderer

Run `python tests/desktop/bubbles.py` explicitly. It launches ignored Rust fixtures using the real app/renderer, waits for screenshot completion, sends real mouse input and restores cursor/config. It sends no playback controls.

[Recorded desktop results](bubbles-desktop.json) cover six scenes: translation in all four corners, plus wrapped duet/backing at both top corners, at 200% DPI on a 5120×2784 physical working area.

- Main originals align to the appropriate cover edge; top translations are above the baseline, bottom translations below it. Cover remains 64×64 even with a wrapped primary.
- Cover and lyric drags each produce `[40,-20]` physical movement, preserving foreground focus.
- Dragging a left group across the screen and releasing puts the cover on the right and gives original/translation a common right edge, without activating it.
- Gap/corner hit tests exclude the overlay. For each case a **different process** provides a temporary backdrop; a real gap click arrives there. Screen `GetPixel` also matches its exact solid color, establishing empty-space desktop transparency. Partial-opacity compositing is validated separately below.
- Every fixture exits normally; the test restores config and cursor. The desktop harness now also waits for the expected native-region movement instead of assuming that 100ms is always enough, allows one pixel of absolute-input coordinate quantization, and gives the initial drag-threshold movement time to settle. It still checks the requested physical displacement, cursor location and foreground focus. A live overlay that overlapped the right-corner fixtures was closed normally before the complete six-scene rerun.

## Desktop alpha regression

`python tests/desktop/bubble_alpha.py` holds a real bubble over a solid backdrop owned by another process, changes only its opacity, and reads actual desktop pixels. It shares the production renderer options; the probe exists only in the ignored test fixture. It sends no mouse input or playback commands.

The original defect was reproducible: RGB `[31,44,50]` at full opacity became `[16,22,25]` at half opacity and `[2,2,3]` near zero, then abruptly revealed the backdrop `[187,207,224]` when the native region was removed. Region passthrough and screenshot alpha alone had missed this defect. Switching to default WGPU HWND presentation reproduced it too.

The fix selects DX12 `DxgiFromVisual`, allowing wgpu to own and commit a DirectComposition visual with premultiplied alpha. The former forced `WS_EX_LAYERED`/constant-alpha setup is removed. No DWM blur/frame workaround or patched dependency is retained. A DX12-capable adapter is now required; other GPU/Windows configurations still need their own desktop acceptance check.

[Actual pixel results](bubbles-alpha.json): opacities `1, .75, .5, .25, .05, 0` produced `[31,44,50]`, `[70,85,94]`, `[108,125,137]`, `[148,166,180]`, `[178,198,215]`, and the exact backdrop. Maximum channel error from the expected alpha mixture was **1.2/255**, below the regression tolerance of 6/255. Foreground focus stayed unchanged.

## Shipped executable smoke check

The current [alpha-fix executable check](bubbles-alpha-live.json) passed normal WM_CLOSE (exit 0), worker release, a second startup with exactly one worker, unchanged foreground focus and preserved user anchor `[4846,2484]`. The second launch remains running. Native status reached Ready from the native source for song `1544268344`, queue `23307`, paused at 72791ms, with 44 lines and 327 real timed units (Word quality). This verifies startup, lifecycle and the current paused source; it is not an audible synchronization or long-run acceptance test.

The original bubble rollout [live results](bubbles-live.json): first launch of the shipped exe closed via WM_CLOSE with exit code 0; second launch remains running with exactly one native worker child and no orphan worker from the closed launch. Foreground stayed unchanged and anchor `[227,2458]` survived restart. It came from the former logical position `[93.5,1209]` with 420×112 geometry at 200% DPI, preserving the old cover edge/baseline. No playback controls were sent.

Native status returned song `547978568`, queue `22615`, paused at 65579ms, 25 lines, Line quality. It correctly reports no real timed units for that asset. This validates the current paused native chain and display; synthetic timelines cover continuous vocal transitions. It does not establish new audible synchronization accuracy or long-term stability. Mixed-DPI cross-monitor movement and sustained GPU/compositor cost of the monitor-sized transparent canvas have not received extended acceptance testing.
