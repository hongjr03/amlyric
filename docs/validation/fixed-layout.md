# Fixed window and vocal hierarchy

This replaces the automatic height and two-line lyric window described in the earlier `mesh-overlay.md` snapshots.

The user owns width and height. Interior dragging moves the window; edge dragging resizes it and preserves foreground focus. Saved dimensions are never changed by playback. Default size is 680 × 220 logical pixels.

Only active lines reserve vertical space. Original and translation each occupy one unwrapped horizontal track. Original byte offsets remain untouched for genuine word highlighting. Long word-timed originals scroll with their highlight endpoint; line-only originals and translations use a whole-line display schedule with initial/final holds. This schedule is not word timing. Agent parity anchors short lyrics to left/right edges. Every active lead/backing part keeps an independent track and lifetime.

Lead font size is always 29. Backing uses smaller, dimmer regular text (21 down to 12). Crowding first compresses leading, gaps and vertical padding, then reduces subordinate translation/backing fonts. It never reduces lead font size. Mesh bounds are included in row heights to avoid clipping glyphs when leading is reduced. If many fixed-size leads and translations exceed even the compressed physical height, the group pans vertically over the common active interval; all parts cannot remain simultaneously visible in that case. No pagination, text elision, or window growth is used.

## Verification

- 48 Rust tests passed; five environment-dependent tests skipped by default. Strict all-target Clippy passed.
- New regression checks cover backing entering/exiting and seeks with invariant 29px lead size, distinct backing hierarchy, independent overlapping blocks, full text retention, horizontal end exposure and word-time gap holds.
- User-reported song ID `1684468961`, cached sample 156369ms: at 536 × 112, one active lead with translation, 66 logical pixels of content, no crowding, 29px lead. No lyric text or raw TTML logged or committed. Cache has two-lead overlap elsewhere and backing, which no longer reserve empty tracks throughout the song.
- Native desktop checks on the final build passed: movement from cover and text exactly [80,-40] physical pixels, right edge +80, bottom edge +60, focus preserved, saved dimensions stable during subsequent playback. Tests restore user geometry. Native rounded corner pixels match the temporary desktop backdrop at all four corners.

These measurements establish layout behavior, not visual acceptance of a real duet or audible synchronization. Extreme overflow still needs visual refinement. Native playback timing retains its existing cache/interpolation limits.
