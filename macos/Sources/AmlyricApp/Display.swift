import AppKit
import CoreGraphics
import AmlyricCore

/// One place that knows about screens and coordinate systems.
///
/// `anchorGlobal` is the cover's top-left in AppKit's global bottom-left-origin
/// point space, so dragging across displays works naturally. The layout engine
/// stays in a `uiScale`-divided screen-local, top-left-origin space (matching
/// Windows `effective_scale`); all conversion lives here.
final class DisplayResolver {
    static let edgeMargin: CGFloat = 14

    private(set) var anchorGlobal: CGPoint
    private(set) var uiScale: CGFloat

    init(savedAnchor: [CGFloat]?, uiScale: CGFloat = 1) {
        self.uiScale = Config.sanitizeUIScale(uiScale)
        if let pair = savedAnchor, pair.count == 2 {
            anchorGlobal = CGPoint(x: pair[0], y: pair[1])
        } else {
            let visible = DisplayResolver.visible(for: nil)
            anchorGlobal = CGPoint(x: visible.minX + 48 * self.uiScale,
                                   y: visible.minY + 120 * self.uiScale)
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

    var area: CGRect {
        CGRect(x: 0, y: 0, width: visible.width / uiScale, height: visible.height / uiScale)
    }

    var localAnchor: CGPoint {
        localPoint(anchorGlobal)
    }

    func localPoint(_ globalPoint: CGPoint) -> CGPoint {
        CGPoint(x: (globalPoint.x - visible.minX) / uiScale,
                y: (visible.maxY - globalPoint.y) / uiScale)
    }

    func globalPoint(_ local: CGPoint) -> CGPoint {
        CGPoint(x: visible.minX + local.x * uiScale,
                y: visible.maxY - local.y * uiScale)
    }

    func setLocalAnchor(_ point: CGPoint) {
        anchorGlobal = globalPoint(point)
    }

    /// Absolute placement from a drag: the anchor is derived from where the
    /// press started, so no per-event delta can accumulate into drift.
    func setAnchor(_ point: CGPoint) {
        anchorGlobal = point
    }

    func applyUIScale(_ next: CGFloat, dock: DockEdge?) {
        let sanitized = Config.sanitizeUIScale(next)
        guard abs(sanitized - uiScale) > 1e-4 else { return }
        let oldScale = uiScale
        let centreY = anchorGlobal.y - Layout.COVER * 0.5 * oldScale
        anchorGlobal.y = centreY + Layout.COVER * 0.5 * sanitized
        switch dock {
        case .left:
            anchorGlobal.x = visible.minX
        case .right:
            anchorGlobal.x = visible.maxX - Layout.COVER * sanitized
        case nil:
            let centreX = anchorGlobal.x + Layout.COVER * 0.5 * oldScale
            anchorGlobal.x = centreX - Layout.COVER * 0.5 * sanitized
        }
        uiScale = sanitized
        clamp(dock: dock)
    }

    func clamp(dock: DockEdge? = nil) {
        let bounds = area
        var local = localAnchor
        let maxY = max(Self.edgeMargin, bounds.height - Layout.COVER - Self.edgeMargin)
        local.y = min(max(local.y, Self.edgeMargin), maxY)
        switch dock {
        case .left:
            local.x = 0
        case .right:
            local.x = max(0, bounds.width - Layout.COVER)
        case nil:
            let maxX = max(Self.edgeMargin, bounds.width - Layout.COVER - Self.edgeMargin)
            local.x = min(max(local.x, Self.edgeMargin), maxX)
        }
        setLocalAnchor(local)
    }

    func direction(for local: CGPoint, dock: DockEdge? = nil) -> Direction {
        let right = switch dock {
        case .left: false
        case .right: true
        case nil: local.x + Layout.COVER / 2 > area.midX
        }
        return Direction(right: right, bottom: local.y + Layout.COVER / 2 > area.midY)
    }

    func frame(for rect: CGRect) -> NSRect {
        NSRect(x: visible.minX + rect.minX * uiScale,
               y: visible.maxY - rect.maxY * uiScale,
               width: rect.width * uiScale,
               height: rect.height * uiScale)
    }
}
