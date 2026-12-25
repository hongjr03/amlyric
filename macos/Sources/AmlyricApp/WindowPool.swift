import AppKit
import CoreGraphics
import AmlyricCore

/// Reconciles a scene against a small pool of real windows. Keyed by the
/// stable surface id, so a bubble keeps its window (and its compositor fade)
/// while it moves, reflows or changes text.
final class WindowPool {
    private var windows: [String: BubbleWindow] = [:]
    private let display: DisplayResolver

    /// Drag callbacks carry the *global* cursor position, so the controller can
    /// derive an absolute anchor and never accumulates rounding drift.
    var onDragStart: ((CGPoint) -> Void)?
    var onDrag: ((CGPoint) -> Void)?
    var onDragEnd: (() -> Void)?
    var onZoomScroll: ((CGFloat) -> Void)?
    var onZoomReset: (() -> Void)?

    init(display: DisplayResolver) {
        self.display = display
    }

    func apply(scene: CoreFFI.Scene, surfaces: [Surface], fieldImage: CGImage?,
               coverImage: NSImage?, coverGlowImage: CGImage? = nil,
               uiScale: CGFloat = 1, dockEdge: DockEdge? = nil, isTucked: Bool = false) {
        let field = MeshRenderer.fieldRect(cover: scene.cover)
        var specs: [(String, Surface, Bool)] = [
            ("cover", Surface(id: "cover", rect: scene.cover, radius: scene.coverRadius,
                              opacity: 1, role: .status,
                              tint: .white, mesh: 1, content: nil), true),
        ]
        for surface in surfaces {
            specs.append((surface.id, surface, false))
        }
        var wanted = Set<String>()
        for (id, surface, isCover) in specs {
            wanted.insert(id)
            let window = windows[id] ?? {
                let created = BubbleWindow()
                created.bubbleView.onDragStart = onDragStart
                created.bubbleView.onDrag = onDrag
                created.bubbleView.onDragEnd = onDragEnd
                created.bubbleView.onZoomScroll = onZoomScroll
                created.bubbleView.onZoomReset = onZoomReset
                windows[id] = created
                return created
            }()
            let targetRect = isCover
                ? surface.rect.insetBy(dx: -Layout.COVER_GLOW_PAD, dy: -Layout.COVER_GLOW_PAD)
                : surface.rect
            window.apply(surface: surface,
                         frame: PlacementSnap.rect(display.frame(for: targetRect)),
                         fieldImage: isCover ? nil : fieldImage,
                         field: field,
                         coverImage: coverImage, isCover: isCover,
                         coverGlowImage: isCover ? coverGlowImage : nil,
                         uiScale: uiScale,
                         dockEdge: isCover ? dockEdge : nil,
                         isTucked: isCover && isTucked)
            if isHidden { window.orderOut(nil) }
        }
        if !isHidden,
           let coverWindow = windows["cover"],
           let firstBubble = surfaces.first.flatMap({ windows[$0.id] }) {
            coverWindow.order(.below, relativeTo: firstBubble.windowNumber)
        }
        for (id, window) in windows where !wanted.contains(id) {
            window.close()
            windows.removeValue(forKey: id)
        }
    }

    /// Hides every bubble (a full-screen game is in front) without tearing the
    /// pool down, so showing them again is instant.
    func setHidden(_ hidden: Bool) {
        guard hidden != isHidden else { return }
        isHidden = hidden
        for window in windows.values {
            if hidden { window.orderOut(nil) } else { window.orderFrontRegardless() }
        }
    }

    private var isHidden = false

    /// Moves every window immediately on a drag event, without waiting for
    /// the next layout/redraw tick.
    func translate(dx: CGFloat, dy: CGFloat) {
        for window in windows.values {
            let moved = PlacementSnap.rect(window.frame.offsetBy(dx: dx, dy: dy))
            window.setFrame(moved, display: false)
        }
    }

    func debugFrames() -> [NSRect] { windows.values.map(\.frame) }

    /// Per-window frames plus the text origin inside them, for `AMLYRIC_TRACE`.
    func traceLine() -> String {
        windows.sorted { $0.key < $1.key }.map { key, window in
            let frame = window.frame
            let text = window.bubbleView.textOrigin
            return String(format: "%@,%.3f,%.3f,%.1f,%.1f,%.3f,%.3f", key,
                          frame.minX, frame.minY, frame.width, frame.height,
                          text.x, text.y)
        }.joined(separator: ";")
    }

    func debugGeometry() -> [String] {
        windows.sorted { $0.key < $1.key }.map { key, window in
            let view = window.bubbleView
            return "\(key) window \(window.frame) view \(view.frame) "
                + "bounds \(view.bounds) alpha \(window.alphaValue) "
                + "layerBacked \(view.wantsLayer)"
        }
    }

    func simulateDrag(dx: CGFloat, dy: CGFloat) {
        onDragStart?(.zero)
        onDrag?(CGPoint(x: dx, y: dy))
        onDragEnd?()
    }

    func closeAll() {
        for window in windows.values { window.close() }
        windows.removeAll()
    }
}
