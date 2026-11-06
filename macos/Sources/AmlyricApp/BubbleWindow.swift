import AppKit
import CoreGraphics
import AmlyricCore

/// One small borderless panel per bubble.
///
/// This is the macOS replacement for the Windows "full-screen transparent
/// canvas + GDI rounded input regions" hack: the windows *are* the visible
/// surfaces, so every gap between them is genuinely uncovered desktop and
/// clicks pass through without a hit-test region, a global mouse monitor or
/// `ignoresMouseEvents` toggling. Fades are `NSWindow.alphaValue` — the window
/// server composites them, no premultiplied-alpha swapchain trick needed.
final class BubbleWindow: NSPanel {
    let bubbleView = BubbleView()

    init() {
        super.init(contentRect: NSRect(x: 0, y: 0, width: 10, height: 10),
                   styleMask: [.borderless, .nonactivatingPanel],
                   backing: .buffered, defer: false)
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        level = .floating
        hidesOnDeactivate = false
        isMovableByWindowBackground = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        isReleasedWhenClosed = false
        animationBehavior = .none
        contentView = bubbleView
    }

    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    func apply(surface: Surface, frame: NSRect, palette: [RGB],
               mesh: CGImage?, field: CGRect, coverImage: NSImage?, isCover: Bool) {
        if frame != self.frame { setFrame(frame, display: false) }
        alphaValue = min(max(surface.opacity, 0), 1)
        ignoresMouseEvents = surface.opacity <= 0.01
        bubbleView.render(surface: surface, palette: palette, mesh: mesh,
                          field: field, coverImage: coverImage, isCover: isCover)
        if !isVisible { orderFrontRegardless() }
    }
}

/// Rounded, cover-coloured surface. Drawing is plain CoreGraphics in a flipped
/// view, so top-left coordinates match the layout engine exactly.
final class BubbleView: NSView {
    override var isFlipped: Bool { true }

    private var surface: Surface?
    private var palette: [RGB] = Palette.neutral
    private var mesh: CGImage?
    private var field: CGRect = .zero
    private var coverImage: NSImage?
    private var isCover = false

    var onDragStart: (() -> Void)?
    var onDrag: ((CGFloat, CGFloat) -> Void)?
    var onDragEnd: (() -> Void)?

    private var dragging = false
    private var lastMouseLocation: NSPoint = .zero

    func render(surface: Surface, palette: [RGB], mesh: CGImage?,
                field: CGRect, coverImage: NSImage?, isCover: Bool) {
        self.surface = surface
        self.palette = palette
        self.mesh = mesh
        self.field = field
        self.coverImage = coverImage
        self.isCover = isCover
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext, let surface else { return }
        let bounds = self.bounds
        let path = CGPath(roundedRect: bounds, cornerWidth: Layout.RADIUS,
                          cornerHeight: Layout.RADIUS, transform: nil)
        context.saveGState()
        context.addPath(path)
        context.clip()

        if isCover {
            if let image = coverImage {
                CoverRenderer.draw(image, in: bounds)
            } else {
                NSColor(calibratedRed: 45 / 255, green: 60 / 255, blue: 55 / 255, alpha: 1).setFill()
                bounds.fill()
                NSColor(calibratedRed: 110 / 255, green: 125 / 255, blue: 117 / 255, alpha: 1).setStroke()
                let circle = NSBezierPath(ovalIn: NSRect(
                    x: bounds.midX - bounds.width * 0.25,
                    y: bounds.midY - bounds.width * 0.25,
                    width: bounds.width * 0.5, height: bounds.width * 0.5))
                circle.lineWidth = 1
                circle.stroke()
            }
        } else {
            if let mesh {
                MeshRenderer.draw(mesh, surface: surface, field: field,
                                  bounds: bounds, context: context)
            } else {
                // Fallback if the texture could not be built: flat dark cover tone.
                let average = RGB(
                    palette.reduce(0) { $0 + $1.r } / CGFloat(palette.count),
                    palette.reduce(0) { $0 + $1.g } / CGFloat(palette.count),
                    palette.reduce(0) { $0 + $1.b } / CGFloat(palette.count))
                context.setFillColor(NSColor(calibratedRed: average.r, green: average.g,
                                             blue: average.b, alpha: 1).cgColor)
                context.fill(bounds)
            }

            if let content = surface.content {
                TextRenderer.draw(content, tint: surface.tint, in: bounds)
            }
        }
        context.restoreGState()
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        // Respect the rounded corners: the small squares outside the radius do
        // not belong to this bubble. The window is exactly the bubble bounds,
        // so returning nil here is enough for AppKit to ignore the click.
        let radius = min(Layout.RADIUS, bounds.width / 2, bounds.height / 2)
        let centre = CGPoint(
            x: min(max(point.x, radius), bounds.width - radius),
            y: min(max(point.y, radius), bounds.height - radius))
        let dx = point.x - centre.x, dy = point.y - centre.y
        guard dx * dx + dy * dy <= radius * radius else { return nil }
        return super.hitTest(point)
    }

    // A blocking `nextEvent(... inMode: .eventTracking)` loop freezes the main
    // run loop's default-mode timer, so bubbles only snapped into place on
    // mouse-up. Standard pressed-mouse tracking keeps the run loop running.
    override func mouseDown(with event: NSEvent) {
        dragging = true
        lastMouseLocation = NSEvent.mouseLocation
        onDragStart?()
    }

    override func mouseDragged(with event: NSEvent) {
        guard dragging else { return }
        // Recover even if the mouse-up event is lost outside the window.
        guard NSEvent.pressedMouseButtons & 1 != 0 else {
            finishDrag()
            return
        }
        let current = NSEvent.mouseLocation
        onDrag?(current.x - lastMouseLocation.x, current.y - lastMouseLocation.y)
        lastMouseLocation = current
    }

    override func mouseUp(with event: NSEvent) { finishDrag() }

    private func finishDrag() {
        guard dragging else { return }
        dragging = false
        onDragEnd?()
    }
}
