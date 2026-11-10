import CoreGraphics

/// Whether an app is occupying a whole display, which is what a game does and
/// what a merely maximised window never does: a full-screen window covers the
/// screen frame including the menu bar, while a zoomed window stops at the
/// visible frame.
public enum FullScreen {
    /// CoreGraphics window bounds use a top-left origin on the main display,
    /// AppKit screen frames a bottom-left one; this is the only place that
    /// conversion happens.
    public static func cgRect(_ frame: CGRect, mainHeight: CGFloat) -> CGRect {
        CGRect(x: frame.minX, y: mainHeight - frame.maxY,
               width: frame.width, height: frame.height)
    }

    public static func covers(_ window: CGRect, screen: CGRect) -> Bool {
        guard window.width > 0, window.height > 0,
              screen.width > 0, screen.height > 0 else { return false }
        // A menu bar of 20–40 pt is enough of a gap to tell the two apart, but
        // allow a couple of points of rounding on the outer edges.
        let tolerance: CGFloat = 2
        return window.minX <= screen.minX + tolerance
            && window.minY <= screen.minY + tolerance
            && window.maxX >= screen.maxX - tolerance
            && window.maxY >= screen.maxY - tolerance
    }
}
