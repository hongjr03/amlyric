import AppKit
import CoreGraphics
import CoreText
import Foundation

/// Colour kept in display space; the shared core speaks plain RGB triples.
public struct RGB: Equatable, Sendable {
    public var r: CGFloat
    public var g: CGFloat
    public var b: CGFloat

    public init(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat) {
        self.r = r
        self.g = g
        self.b = b
    }

    public init(_ values: [Float]) {
        self.init(CGFloat(values[0]), CGFloat(values[1]), CGFloat(values[2]))
    }

    public static let white = RGB(1, 1, 1)
    public static let neutral = RGB(0.18, 0.20, 0.21)
    public static let neutralPalette: [RGB] = [
        RGB(0.14, 0.18, 0.21), RGB(0.19, 0.20, 0.22),
        RGB(0.13, 0.17, 0.19), RGB(0.20, 0.17, 0.18),
    ]

    public var cgColor: CGColor { CGColor(red: r, green: g, blue: b, alpha: 1) }
    public var nsColor: NSColor { NSColor(calibratedRed: r, green: g, blue: b, alpha: 1) }
    public var floats: [Float] { [Float(r), Float(g), Float(b)] }
}

/// Layout constants shared with the Rust core; the extra padding pair only
/// matters to the platform renderer.
public enum Layout {
    public static let COVER: CGFloat = 64
    public static let RADIUS: CGFloat = 14
    public static let HORIZONTAL: CGFloat = 14
    public static let VERTICAL: CGFloat = 8
}

/// Monotonic seconds; the same clock Apple Events and the FFI handles use.
public func nowSeconds() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

public typealias Lyrics = CoreFFI.Lyrics
public typealias Cover = CoreFFI.Cover
public typealias Plan = CoreFFI.Plan
public typealias Background = CoreFFI.Background
public typealias Clock = CoreFFI.Clock
public typealias Role = CoreFFI.Role
public typealias Placement = CoreFFI.Placement
public typealias Direction = CoreFFI.Direction

/// What the renderer needs for one text run.
///
/// `sungUnits` is UTF-16 units, fractional inside the active span; only the
/// colour changes between frames, so the metrics never reflow while singing.
public struct TextContent: Equatable, Sendable {
    public let string: String
    public let size: CGFloat
    public let bold: Bool
    public let role: Role
    public let sungUnits: Double
    public let right: Bool
    public let hant: Bool
    /// The wrap width the shared core measured this surface with. The renderer
    /// must lay out at exactly this width or the drawn wrap can disagree with
    /// the box the core sized (a dropped last line, and text that jumps).
    public let maxWidth: CGFloat

    public init(string: String, size: CGFloat, bold: Bool, role: Role,
                sungUnits: Double = 0, right: Bool, hant: Bool = false,
                maxWidth: CGFloat = 0) {
        self.string = string
        self.size = size
        self.bold = bold
        self.role = role
        self.sungUnits = sungUnits
        self.right = right
        self.hant = hant
        self.maxWidth = maxWidth
    }
}

/// Real measurement through AppKit/CoreText. Reports the block bounds the
/// renderer will actually draw, plus the wrapped line count.
public final class AppKitTextMeasurer: CoreFFI.TextMeasuring {
    public init() {}

    public func measure(_ text: String, size: CGFloat, maxWidth: CGFloat,
                        bold: Bool, hant: Bool) -> (width: CGFloat, lines: Int) {
        let content = TextContent(string: text, size: size, bold: bold,
                                  role: bold ? .lead : .backing, right: false, hant: hant)
        let attributed = TextStyle.attributes(content, with: .white)
        let rect = attributed.boundingRect(
            with: NSSize(width: max(maxWidth, 1), height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        return (ceil(rect.width), lineCount(attributed, width: maxWidth))
    }

    /// The line count must come from the *same* engine as `TextRenderer`: the
    /// core sizes the bubble from this count, so a different wrap rule here
    /// (NSLayoutManager breaks some CJK runs differently from CoreText) sizes a
    /// box that is one row too short and the last row is clipped away.
    private func lineCount(_ attributed: NSAttributedString, width: CGFloat) -> Int {
        let framesetter = CTFramesetterCreateWithAttributedString(attributed as CFAttributedString)
        let path = CGPath(rect: CGRect(x: 0, y: 0, width: max(width, 1), height: 100_000),
                          transform: nil)
        let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), path, nil)
        return max((CTFrameGetLines(frame) as [AnyObject]).count, 1)
    }
}

/// Deterministic stand-in for layout tests.
public final class FixedTextMeasurer: CoreFFI.TextMeasuring {
    public let glyphWidth: CGFloat

    public init(glyphWidth: CGFloat = 12) {
        self.glyphWidth = glyphWidth
    }

    public func measure(_ text: String, size: CGFloat, maxWidth: CGFloat,
                        bold: Bool, hant: Bool) -> (width: CGFloat, lines: Int) {
        let glyph = size * 0.5
        let characters = CGFloat((text as NSString).length)
        let perLine = max((max(maxWidth, 1) / glyph).rounded(.down), 1)
        let lines = max((characters / perLine).rounded(.up), 1)
        return (min(characters, perLine) * glyph, Int(lines))
    }
}

/// Decode the client's artwork once: a display image, the 64x64 pixels the
/// shared core uses for palette and tones, and the blurred field texture the
/// Windows overlay also uploads (128x128 source, 160x128 field).
public enum CoverImage {
    public static let fieldSourceSide = 128
    public static let fieldColumns = 160
    public static let fieldRows = 128

    public static func decode(_ data: Data)
        -> (image: NSImage?, palette: [RGB], cover: Cover?, field: CGImage?) {
        let image = NSImage(data: data)
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let thumbnail = thumbnail(source, side: 64) else {
            return (image, RGB.neutralPalette, nil, nil)
        }
        let side = 64
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        guard let context = pixels.withUnsafeMutableBytes({ raw -> CGContext? in
            CGContext(data: raw.baseAddress, width: side, height: side,
                      bitsPerComponent: 8, bytesPerRow: side * 4,
                      space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }) else {
            return (image, RGB.neutralPalette, nil, nil)
        }
        // A CGBitmapContext's first row is the image's top row; no flip here.
        context.draw(thumbnail, in: CGRect(x: 0, y: 0, width: side, height: side))
        guard let cover = Cover(rgba: pixels) else {
            return (image, RGB.neutralPalette, nil, nil)
        }
        return (image, cover.palette.map { RGB($0) }, cover, field(source))
    }

    /// The cover's own texture, blurred into the shared dark band. `nil` keeps
    /// the palette-only background, exactly like the Windows build.
    private static func field(_ source: CGImageSource) -> CGImage? {
        let side = fieldSourceSide
        guard let thumbnail = thumbnail(source, side: side) else { return nil }
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        guard let context = pixels.withUnsafeMutableBytes({ raw -> CGContext? in
            CGContext(data: raw.baseAddress, width: side, height: side,
                      bitsPerComponent: 8, bytesPerRow: side * 4,
                      space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }) else { return nil }
        context.draw(thumbnail, in: CGRect(x: 0, y: 0, width: side, height: side))
        guard let blurred = CoreFFI.artworkField(source: Data(pixels), width: side, height: side)
        else { return nil }
        return MeshRenderer.image(blurred, width: fieldColumns, height: fieldRows)
    }

    private static func thumbnail(_ source: CGImageSource, side: Int) -> CGImage? {
        CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceThumbnailMaxPixelSize: side,
            kCGImageSourceCreateThumbnailFromImageAlways: true,
        ] as CFDictionary)
    }
}

/// The shared 1200x1000 field: every bubble clips its own window onto it.
///
/// Two layers, the same two the Windows overlay paints: the cover's blurred
/// texture, then the palette flow over it at 45%, so a static cover still
/// moves. Both sample through the same zoom-and-drift window.
public enum MeshRenderer {
    public static let fieldWidth: CGFloat = 1200
    public static let fieldHeight: CGFloat = 1000
    /// Shared field resolution (`amlyric_core::background::MESH`). A 200x64
    /// bubble covers about 21x7 of these texels, which is the minimum where the
    /// motion still reads inside one bubble; 64x24 left 11x1.5 and flattened it.
    public static let meshColumns = 128
    public static let meshRows = 107
    /// Share of the palette wash over the cover texture (Windows: `0.45`).
    static let washOverArtwork: CGFloat = 0.45

    public static func fieldRect(cover: CGRect) -> CGRect {
        CGRect(x: cover.minX - fieldWidth / 2, y: cover.minY - fieldHeight / 2,
               width: fieldWidth, height: fieldHeight)
    }

    public static func image(_ data: Data, width: Int, height: Int) -> CGImage? {
        guard width > 1, height > 1, data.count == width * height * 4 else { return nil }
        return data.withUnsafeBytes { raw -> CGImage? in
            CGContext(data: UnsafeMutableRawPointer(mutating: raw.baseAddress),
                      width: width, height: height, bitsPerComponent: 8,
                      bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
        }
    }

    /// Where the whole field texture has to go so that the bubble shows the
    /// window the flow asks for. Mirrors the Windows `paint_surface` sampler.
    public static func textureRect(rect: CGRect, mesh: CGFloat, field: CGRect,
                                   view: CoreFFI.FieldView) -> CGRect {
        // A mesh scale other than 1 samples the same field at a different
        // frequency, so near-monochrome voices differ by texture, not hue.
        let scale = max(mesh, 0.5)
        let centre = CGPoint(x: rect.midX, y: rect.midY)
        let sampled = CGRect(x: centre.x + (rect.minX - centre.x) * scale,
                             y: centre.y + (rect.minY - centre.y) * scale,
                             width: rect.width * scale, height: rect.height * scale)
        var uv = CGRect(x: (sampled.minX - field.minX) / field.width,
                        y: (sampled.minY - field.minY) / field.height,
                        width: sampled.width / field.width,
                        height: sampled.height / field.height)
        // Slow zoom and drift of the sampled window: the field itself is static
        // per track, so this is what the eye reads as motion.
        var half = CGSize(width: uv.width / (2 * max(view.zoom.width, 0.01)),
                          height: uv.height / (2 * max(view.zoom.height, 0.01)))
        func inside(_ value: CGFloat, _ half: CGFloat) -> CGFloat {
            half >= 0.5 ? 0.5 : min(max(value, half), 1 - half)
        }
        let centreUV = CGPoint(x: inside(uv.midX + view.drift.width, half.width),
                               y: inside(uv.midY + view.drift.height, half.height))
        half.width = min(half.width, 0.5)
        half.height = min(half.height, 0.5)
        uv = CGRect(x: centreUV.x - half.width, y: centreUV.y - half.height,
                    width: half.width * 2, height: half.height * 2)
        guard uv.width > 0, uv.height > 0 else { return rect }
        return CGRect(x: rect.minX - uv.minX * rect.width / uv.width,
                      y: rect.minY - uv.minY * rect.height / uv.height,
                      width: rect.width / uv.width,
                      height: rect.height / uv.height)
    }

    /// `rect` and `field` are in the layout's screen-local space; the drawing
    /// happens in the bubble view's own space, so both are rebased on the
    /// bubble's origin first. Skipping that put the texture outside the view.
    public static func paint(wash: CGImage?, artwork: CGImage?, rect: CGRect, mesh: CGFloat,
                             field: CGRect, view: CoreFFI.FieldView, role: Role,
                             tint: RGB, bounds: CGRect, context: CGContext) {
        let bubble = CGRect(origin: .zero, size: rect.size)
        let localField = CGRect(x: field.minX - rect.minX, y: field.minY - rect.minY,
                                width: field.width, height: field.height)
        let target = textureRect(rect: bubble, mesh: mesh, field: localField, view: view)
        if let artwork {
            draw(artwork, in: target, alpha: 1, context: context)
        }
        if let wash {
            draw(wash, in: target, alpha: artwork == nil ? 1 : washOverArtwork, context: context)
        }
        if role == .backing || role == .translation {
            context.setFillColor(NSColor(calibratedWhite: 0, alpha: 22 / 255).cgColor)
            context.fill(bounds)
        }
        if tint != .white {
            context.setFillColor(NSColor(calibratedRed: tint.r, green: tint.g,
                                         blue: tint.b, alpha: 92 / 255).cgColor)
            context.fill(bounds)
        }
    }

    private static func draw(_ image: CGImage, in target: CGRect, alpha: CGFloat,
                             context: CGContext) {
        // CGImage is top-row-first while the flipped view's context grows
        // downwards; flip around the field rect so the texture is upright.
        context.saveGState()
        context.setAlpha(alpha)
        context.translateBy(x: target.minX, y: target.maxY)
        context.scaleBy(x: 1, y: -1)
        context.draw(image, in: CGRect(x: 0, y: 0, width: target.width, height: target.height))
        context.restoreGState()
    }
}
