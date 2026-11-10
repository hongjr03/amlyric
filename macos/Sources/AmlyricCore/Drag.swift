import CoreGraphics

/// Where a dragged group goes. The anchor is derived absolutely from where the
/// press started, never by accumulating per-event deltas, so a dropped or
/// coalesced mouse event cannot leave the bubbles trailing the pointer.
public enum Drag {
    public static func anchor(origin: CGPoint, from start: CGPoint,
                             to cursor: CGPoint) -> CGPoint {
        CGPoint(x: origin.x + cursor.x - start.x, y: origin.y + cursor.y - start.y)
    }
}
