import AppKit
import CoreGraphics
import AmlyricCore

/// Reconciles a `Scene` against a small pool of real windows. Keyed by the
/// stable surface id, so a bubble keeps its window (and its compositor fade)
/// while it moves, reflows or changes text.
final class WindowPool {
    private var windows: [String: BubbleWindow] = [:]
    private let display: DisplayResolver

    var onDragStart: (() -> Void)?
    var onDrag: ((CGFloat, CGFloat) -> Void)?
    var onDragEnd: (() -> Void)?

    init(display: DisplayResolver) {
        self.display = display
    }

    func apply(scene: Scene, palette: [RGB], mesh: CGImage?, coverImage: NSImage?) {
        let field = MeshRenderer.fieldRect(cover: scene.cover)
        var specs: [(String, Surface, Bool)] = [
            ("cover", Surface(id: "cover", rect: scene.cover, opacity: 1, role: .status), true),
        ]
        for surface in scene.surfaces {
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
                windows[id] = created
                return created
            }()
            window.apply(surface: surface,
                         frame: display.frame(for: surface.rect),
                         palette: palette,
                         mesh: isCover ? nil : mesh, field: field,
                         coverImage: coverImage, isCover: isCover)
        }
        for (id, window) in windows where !wanted.contains(id) {
            window.close()
            windows.removeValue(forKey: id)
        }
    }

    /// Moves every window immediately on a drag event, without waiting for
    /// the next layout/redraw tick. `display: false` lets the WindowServer
    /// composite the move without re-rasterising mesh + text each frame.
    func translate(dx: CGFloat, dy: CGFloat) {
        for window in windows.values {
            window.setFrame(window.frame.offsetBy(dx: dx, dy: dy), display: false)
        }
    }

    // Diagnostic hooks used by `AMLYRIC_TEST_DRAG`; no effect in normal use.
    func debugFrames() -> [NSRect] { windows.values.map(\.frame) }

    func simulateDrag(dx: CGFloat, dy: CGFloat) {
        onDragStart?()
        onDrag?(dx, dy)
        onDragEnd?()
    }

    func closeAll() {
        for window in windows.values { window.close() }
        windows.removeAll()
    }
}
