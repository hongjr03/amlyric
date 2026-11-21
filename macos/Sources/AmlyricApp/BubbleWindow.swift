import AppKit
import CoreGraphics
import AmlyricCore

/// One small borderless panel per bubble.
///
/// The windows *are* the visible surfaces, so every gap between them is
/// genuinely uncovered desktop and clicks pass through without a hit-test
/// region, a global mouse monitor or `ignoresMouseEvents` toggling. Fades are
/// `NSWindow.alphaValue` — the window server composites them.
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

    func apply(surface: Surface, frame: NSRect, fieldImage: CGImage?,
               field: CGRect, coverImage: NSImage?, isCover: Bool) {
        if frame != self.frame { setFrame(frame, display: false) }
        alphaValue = min(max(surface.opacity, 0), 1)
        ignoresMouseEvents = surface.opacity <= 0.01
        bubbleView.render(surface: surface, fieldImage: fieldImage, field: field,
                          coverImage: coverImage, isCover: isCover)
        if !isVisible { orderFrontRegardless() }
    }
}

/// Rounded, cover-coloured surface. Drawing is plain CoreGraphics in a flipped
/// view, so top-left coordinates match the shared layout exactly.
final class BubbleView: NSView {
    override var isFlipped: Bool { true }

    private var surface: Surface?
    private var fieldImage: CGImage?
    private var field: CGRect = .zero
    private var coverImage: NSImage?
    private var isCover = false

    var onDragStart: ((CGPoint) -> Void)?
    var onDrag: ((CGPoint) -> Void)?
    var onDragEnd: (() -> Void)?

    private var dragging = false
    /// Where the renderer put the text block, for the trace diagnostic.
    private(set) var textOrigin: CGPoint = .zero

    func render(surface: Surface, fieldImage: CGImage?, field: CGRect,
                coverImage: NSImage?, isCover: Bool) {
        self.surface = surface
        self.fieldImage = fieldImage
        self.field = field
        self.coverImage = coverImage
        self.isCover = isCover
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext, let surface else { return }
        let bounds = self.bounds
        // Diagnostic: rasterise this bubble with the same code, so a compositor
        // artefact can be told apart from a drawing bug.
        if let path = ProcessInfo.processInfo.environment["AMLYRIC_DUMP_PNG"], !path.isEmpty {
            Self.dump(self, surface: surface, to: path)
        }
        context.saveGState()
        // AppKit clips a view's drawing to the dirty rect; a bubble repaints its
        // whole surface on every change, so a partial clip would keep strips of
        // the previous content — stale glyphs and stale fills showing through.
        context.resetClip()
        paint(into: context, bounds: bounds)
        context.restoreGState()
    }

    /// The whole surface, drawn into a flipped context of `bounds` size.
    private func paint(into context: CGContext, bounds: CGRect) {
        guard let surface else { return }
        let path = CGPath(roundedRect: bounds, cornerWidth: Layout.RADIUS,
                          cornerHeight: Layout.RADIUS, transform: nil)
        context.addPath(path)
        context.clip()
        if isCover {
            if let image = coverImage {
                CoverRenderer.draw(image, in: bounds)
            } else {
                NSColor(calibratedRed: 0.11, green: 0.14, blue: 0.18, alpha: 1).setFill()
                bounds.fill()
                NSColor(calibratedRed: 0.34, green: 0.39, blue: 0.45, alpha: 1).setStroke()
                let circle = NSBezierPath(ovalIn: NSRect(
                    x: bounds.midX - bounds.width * 0.25,
                    y: bounds.midY - bounds.width * 0.25,
                    width: bounds.width * 0.5, height: bounds.width * 0.5))
                circle.lineWidth = 1
                circle.stroke()
            }
            paintRim(into: context, bounds: bounds, topAlpha: 0.14, bottomAlpha: 0.04)
            return
        }
        MeshRenderer.paint(fieldImage: fieldImage, rect: surface.rect, mesh: surface.mesh,
                           field: field, role: surface.role, tint: surface.tint,
                           bounds: bounds, context: context)
        if let content = surface.content {
            TextRenderer.draw(content, tint: surface.tint, in: bounds)
            textOrigin = TextRenderer.textOrigin(content, in: bounds)
        }
        paintRim(into: context, bounds: bounds, topAlpha: 0.13, bottomAlpha: 0.03)
    }

    private func paintRim(into context: CGContext, bounds: CGRect,
                          topAlpha: CGFloat, bottomAlpha: CGFloat) {
        let rimBounds = bounds.insetBy(dx: 0.5, dy: 0.5)
        guard rimBounds.width > 2, rimBounds.height > 2 else { return }
        let rimPath = CGPath(roundedRect: rimBounds,
                             cornerWidth: max(Layout.RADIUS - 0.5, 1),
                             cornerHeight: max(Layout.RADIUS - 0.5, 1),
                             transform: nil)
        let colours = [
            NSColor(calibratedWhite: 1, alpha: topAlpha).cgColor,
            NSColor(calibratedWhite: 1, alpha: bottomAlpha).cgColor,
        ] as CFArray
        guard let gradient = CGGradient(
            colorsSpace: CGColorSpaceCreateDeviceRGB(),
            colors: colours,
            locations: [0, 1]
        ) else { return }
        context.saveGState()
        context.addPath(rimPath)
        context.setLineWidth(1)
        context.replacePathWithStrokedPath()
        context.clip()
        context.drawLinearGradient(
            gradient,
            start: CGPoint(x: bounds.midX, y: bounds.minY),
            end: CGPoint(x: bounds.midX, y: bounds.maxY),
            options: []
        )
        context.restoreGState()
    }

    /// Diagnostic: rasterise this bubble with the same code into a PNG, so a
    /// compositor-only artefact can be told from a drawing bug.
    private static func dump(_ view: BubbleView, surface: Surface, to path: String) {
        let width = Int(view.bounds.width), height = Int(view.bounds.height)
        guard width > 1, height > 1,
              let context = CGContext(data: nil, width: width, height: height,
                                      bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: CGColorSpaceCreateDeviceRGB(),
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return }
        let target = URL(fileURLWithPath: path)
            .appendingPathComponent("surface-\(surface.id).png")
        guard !FileManager.default.fileExists(atPath: target.path) else { return }
        // Draw through a flipped NSGraphicsContext, with the same flipped CTM a
        // flipped view gets, so AppKit, CoreText and CoreGraphics all land in
        // this bitmap exactly as they do on screen.
        context.translateBy(x: 0, y: CGFloat(height))
        context.scaleBy(x: 1, y: -1)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
        view.paint(into: context, bounds: view.bounds)
        NSGraphicsContext.restoreGraphicsState()
        guard let image = context.makeImage(),
              let data = NSBitmapImageRep(cgImage: image)
                .representation(using: .png, properties: [:]) else { return }
        try? data.write(to: target)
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

    // The panel never becomes key, so the very first click of an inactive app
    // must still reach the view or dragging appears dead until a second press.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .openHand)
    }

    // A blocking `nextEvent(... inMode: .eventTracking)` loop freezes the main
    // run loop's default-mode timer, so bubbles only snapped into place on
    // mouse-up. Standard pressed-mouse tracking keeps the run loop running.
    override func mouseDown(with event: NSEvent) {
        guard event.buttonNumber == 0 else { return }
        dragging = true
        onDragStart?(NSEvent.mouseLocation)
    }

    override func mouseDragged(with event: NSEvent) {
        guard dragging else { return }
        // Recover even if the mouse-up event is lost outside the window.
        guard NSEvent.pressedMouseButtons & 1 != 0 else {
            finishDrag()
            return
        }
        onDrag?(NSEvent.mouseLocation)
    }

    override func mouseUp(with event: NSEvent) { finishDrag() }

    private func finishDrag() {
        guard dragging else { return }
        dragging = false
        onDragEnd?()
    }
}
