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
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect { frameRect }

    func apply(surface: Surface, frame: NSRect, fieldImage: CGImage?,
               field: CGRect, coverImage: NSImage?, isCover: Bool,
               coverGlowImage: CGImage? = nil, uiScale: CGFloat = 1,
               dockEdge: DockEdge? = nil, isTucked: Bool = false) {
        if frame != self.frame { setFrame(frame, display: false) }
        alphaValue = min(max(surface.opacity, 0), 1)
        ignoresMouseEvents = surface.opacity <= 0.01
        bubbleView.render(surface: surface, fieldImage: fieldImage, field: field,
                          coverImage: coverImage, isCover: isCover,
                          coverGlowImage: coverGlowImage, uiScale: uiScale,
                          dockEdge: dockEdge, isTucked: isTucked)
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
    private var coverGlowImage: CGImage?
    private var isCover = false
    private var uiScale: CGFloat = 1
    private var dockEdge: DockEdge?
    private var isTucked = false

    var onDragStart: ((CGPoint) -> Void)?
    var onDrag: ((CGPoint) -> Void)?
    var onDragEnd: (() -> Void)?
    var onZoomScroll: ((CGFloat) -> Void)?
    var onZoomReset: (() -> Void)?

    private var dragging = false
    /// Where the renderer put the text block, for the trace diagnostic.
    private(set) var textOrigin: CGPoint = .zero

    func render(surface: Surface, fieldImage: CGImage?, field: CGRect,
                coverImage: NSImage?, isCover: Bool,
                coverGlowImage: CGImage? = nil, uiScale: CGFloat = 1,
                dockEdge: DockEdge? = nil, isTucked: Bool = false) {
        self.surface = surface
        self.fieldImage = fieldImage
        self.field = field
        self.coverImage = coverImage
        self.coverGlowImage = coverGlowImage
        self.isCover = isCover
        self.uiScale = max(uiScale, 0.5)
        self.dockEdge = dockEdge
        self.isTucked = isTucked
        needsDisplay = true
    }

    private func logicalBounds(for viewBounds: CGRect) -> CGRect {
        guard let surface else { return viewBounds }
        if isCover && viewBounds.width > (surface.rect.width + 2) * uiScale * 0.9 {
            return CGRect(x: 0, y: 0,
                          width: surface.rect.width + Layout.COVER_GLOW_PAD * 2,
                          height: surface.rect.height + Layout.COVER_GLOW_PAD * 2)
        }
        return CGRect(origin: .zero, size: surface.rect.size)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext, let surface else { return }
        let bounds = self.bounds
        // Diagnostic: rasterise this bubble with the same code, so a compositor
        // artefact can be told apart from a drawing bug.
        if let path = ProcessInfo.processInfo.environment["AMLYRIC_DUMP_PNG"], !path.isEmpty {
            Self.dump(self, surface: surface, to: path)
        }
        let logical = logicalBounds(for: bounds)
        let sx = bounds.width / max(logical.width, 1)
        let sy = bounds.height / max(logical.height, 1)
        context.saveGState()
        // AppKit clips a view's drawing to the dirty rect; a bubble repaints its
        // whole surface on every change, so a partial clip would keep strips of
        // the previous content — stale glyphs and stale fills showing through.
        context.resetClip()
        if abs(sx - 1) > 1e-3 || abs(sy - 1) > 1e-3 {
            context.scaleBy(x: sx, y: sy)
        }
        paint(into: context, bounds: logical)
        context.restoreGState()
    }

    /// The whole surface, drawn into a flipped context of `logicalBounds` size.
    private func paint(into context: CGContext, bounds: CGRect) {
        guard let surface else { return }
        if isCover {
            let hasPad = bounds.width > Layout.COVER + 2
            let coverRect = hasPad
                ? bounds.insetBy(dx: Layout.COVER_GLOW_PAD, dy: Layout.COVER_GLOW_PAD)
                : bounds
            if let coverGlowImage {
                MeshRenderer.drawUpright(coverGlowImage, in: bounds, context: context)
            }
            let path = CGPath(roundedRect: coverRect, cornerWidth: surface.radius,
                              cornerHeight: surface.radius, transform: nil)
            context.saveGState()
            context.addPath(path)
            context.clip()
            if let image = coverImage {
                CoverRenderer.draw(image, in: coverRect)
            } else {
                NSColor(calibratedRed: 0.11, green: 0.14, blue: 0.18, alpha: 1).setFill()
                coverRect.fill()
                NSColor(calibratedRed: 0.34, green: 0.39, blue: 0.45, alpha: 1).setStroke()
                let circle = NSBezierPath(ovalIn: NSRect(
                    x: coverRect.midX - coverRect.width * 0.25,
                    y: coverRect.midY - coverRect.width * 0.25,
                    width: coverRect.width * 0.5, height: coverRect.width * 0.5))
                circle.lineWidth = 1
                circle.stroke()
            }
            paintRim(into: context, bounds: coverRect, radius: surface.radius,
                     topAlpha: 0.10, bottomAlpha: 0.03)
            context.restoreGState()
            return
        }
        let path = CGPath(roundedRect: bounds, cornerWidth: surface.radius,
                          cornerHeight: surface.radius, transform: nil)
        context.addPath(path)
        context.clip()
        MeshRenderer.paint(fieldImage: fieldImage, rect: surface.rect, mesh: surface.mesh,
                           field: field, role: surface.role, tint: surface.tint,
                           bounds: bounds, context: context)
        if let content = surface.content {
            TextRenderer.draw(content, tint: surface.tint, in: bounds)
            textOrigin = TextRenderer.textOrigin(content, in: bounds)
        }
        paintRim(into: context, bounds: bounds, radius: surface.radius,
                 topAlpha: 0.13, bottomAlpha: 0.03)
    }

    private func paintRim(into context: CGContext, bounds: CGRect, radius: CGFloat,
                          topAlpha: CGFloat, bottomAlpha: CGFloat) {
        let rimBounds = bounds.insetBy(dx: 0.5, dy: 0.5)
        guard rimBounds.width > 2, rimBounds.height > 2 else { return }
        let rimRadius = Layout.innerStrokeRadius(outer: radius, inset: 0.5)
        let rimPath = CGPath(roundedRect: rimBounds,
                             cornerWidth: rimRadius,
                             cornerHeight: rimRadius,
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
        let logical = view.logicalBounds(for: view.bounds)
        let sx = view.bounds.width / max(logical.width, 1)
        let sy = view.bounds.height / max(logical.height, 1)
        // Draw through a flipped NSGraphicsContext, with the same flipped CTM a
        // flipped view gets, so AppKit, CoreText and CoreGraphics all land in
        // this bitmap exactly as they do on screen.
        context.translateBy(x: 0, y: CGFloat(height))
        context.scaleBy(x: 1, y: -1)
        if abs(sx - 1) > 1e-3 || abs(sy - 1) > 1e-3 {
            context.scaleBy(x: sx, y: sy)
        }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
        view.paint(into: context, bounds: logical)
        NSGraphicsContext.restoreGraphicsState()
        guard let image = context.makeImage(),
              let data = NSBitmapImageRep(cgImage: image)
                .representation(using: .png, properties: [:]) else { return }
        try? data.write(to: target)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        // Respect rounded corners and pass clicks straight through transparent
        // cover-glow margins; when tucked, expose the inner edge strip.
        let logical = logicalBounds(for: bounds)
        let sx = max(bounds.width / max(logical.width, 1), 1e-3)
        let sy = max(bounds.height / max(logical.height, 1), 1e-3)
        let local = CGPoint(x: point.x / sx, y: point.y / sy)
        guard logical.contains(local) else { return nil }
        let target: CGRect = if isCover && logical.width > Layout.COVER + 2 {
            logical.insetBy(dx: Layout.COVER_GLOW_PAD, dy: Layout.COVER_GLOW_PAD)
        } else {
            logical
        }
        if isCover && isTucked, let dockEdge {
            let strip: CGRect = switch dockEdge {
            case .left:
                CGRect(x: target.maxX, y: target.minY - 8,
                       width: 14, height: target.height + 16)
            case .right:
                CGRect(x: target.minX - 14, y: target.minY - 8,
                       width: 14, height: target.height + 16)
            }
            if strip.contains(local) { return super.hitTest(point) }
        }
        guard target.contains(local) else { return nil }
        let baseRadius = surface?.radius ?? Layout.surfaceRadius(size: target.size)
        let radius = min(baseRadius, target.width / 2, target.height / 2)
        let centre = CGPoint(
            x: min(max(local.x, target.minX + radius), target.maxX - radius),
            y: min(max(local.y, target.minY + radius), target.maxY - radius))
        let dx = local.x - centre.x, dy = local.y - centre.y
        guard dx * dx + dy * dy <= radius * radius else { return nil }
        return super.hitTest(point)
    }

    // The panel never becomes key, so the very first click of an inactive app
    // must still reach the view or dragging appears dead until a second press.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .openHand)
    }

    private static func hasZoomModifier(_ event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        return flags.contains(.command) || flags.contains(.control)
    }

    override func scrollWheel(with event: NSEvent) {
        guard Self.hasZoomModifier(event) else {
            super.scrollWheel(with: event)
            return
        }
        let delta = event.hasPreciseScrollingDeltas
            ? event.scrollingDeltaY / 24
            : event.scrollingDeltaY
        if delta != 0 { onZoomScroll?(delta) }
    }

    override func otherMouseDown(with event: NSEvent) {
        if event.buttonNumber == 2, Self.hasZoomModifier(event) {
            onZoomReset?()
            return
        }
        super.otherMouseDown(with: event)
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
