import AppKit
import CoreGraphics
import AmlyricCore

/// One place that knows about screens and coordinate systems.
///
/// `anchorGlobal` is the cover's top-left in AppKit's global bottom-left-origin
/// point space, so dragging across displays works naturally. The layout engine
/// stays in a screen-local, top-left-origin space (same convention as the
/// Windows build); all conversion lives here.
final class DisplayResolver {
    private(set) var anchorGlobal: CGPoint

    init(savedAnchor: [CGFloat]?) {
        if let pair = savedAnchor, pair.count == 2 {
            anchorGlobal = CGPoint(x: pair[0], y: pair[1])
        } else {
            let visible = DisplayResolver.visible(for: nil)
            anchorGlobal = CGPoint(x: visible.minX + 48,
                                   y: visible.minY + 164)
        }
    }

    static func visible(for screen: NSScreen?) -> NSRect {
        (screen ?? NSScreen.main ?? NSScreen.screens.first)?.visibleFrame
            ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
    }

    func screen() -> NSScreen? {
        NSScreen.screens.first { $0.frame.contains(anchorGlobal) }
            ?? NSScreen.main ?? NSScreen.screens.first
    }

    var visible: NSRect { DisplayResolver.visible(for: screen()) }

    var area: CGRect { CGRect(x: 0, y: 0, width: visible.width, height: visible.height) }

    var localAnchor: CGPoint {
        CGPoint(x: anchorGlobal.x - visible.minX,
                y: visible.maxY - anchorGlobal.y)
    }

    func setLocalAnchor(_ point: CGPoint) {
        anchorGlobal = CGPoint(x: visible.minX + point.x,
                               y: visible.maxY - point.y)
    }

    /// Absolute placement from a drag: the anchor is derived from where the
    /// press started, so no per-event delta can accumulate into drift.
    func setAnchor(_ point: CGPoint) {
        anchorGlobal = point
    }

    func clamp() {
        let bounds = area
        var local = localAnchor
        let top = min(140, bounds.height * 0.3)
        let bottom = max(top, bounds.height - 150)
        local.x = min(max(local.x, 14), max(14, bounds.width - Layout.COVER - 14))
        local.y = min(max(local.y, top), bottom)
        setLocalAnchor(local)
    }

    func direction(for local: CGPoint) -> Direction {
        let centre = CGPoint(x: local.x + Layout.COVER / 2, y: local.y + Layout.COVER / 2)
        return Direction(right: centre.x > area.midX, bottom: centre.y > area.midY)
    }

    func frame(for rect: CGRect) -> NSRect {
        NSRect(x: visible.minX + rect.minX,
               y: visible.maxY - rect.maxY,
               width: rect.width, height: rect.height)
    }
}
