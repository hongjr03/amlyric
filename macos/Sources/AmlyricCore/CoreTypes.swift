import AppKit
import CoreGraphics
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

    public init(string: String, size: CGFloat, bold: Bool, role: Role,
                sungUnits: Double = 0, right: Bool, hant: Bool = false) {
        self.string = string
        self.size = size
        self.bold = bold
        self.role = role
        self.sungUnits = sungUnits
        self.right = right
        self.hant = hant
    }
}

/// Real measurement through AppKit/CoreText. Reports the block bounds the
/// renderer will actually draw, plus the wrapped line count.
public final class AppKitTextMeasurer: CoreFFI.TextMeasuring {
    public init() {}

    public func measure(_ text: String, size: CGFloat, maxWidth: CGFloat,
                        bold: Bool, hant: Bool) -> (width: CGFloat, height: CGFloat, lines: Int) {
        let content = TextContent(string: text, size: size, bold: bold,
                                  role: bold ? .lead : .backing, right: false, hant: hant)
        let attributed = TextStyle.attributes(content, with: .white)
        let rect = attributed.boundingRect(
            with: NSSize(width: max(maxWidth, 1), height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        return (ceil(rect.width), ceil(rect.height), lineCount(attributed, width: maxWidth))
    }

    /// Convenience for checks that already hold a `TextContent`.
    public func measure(_ content: TextContent, width: CGFloat) -> CGSize {
        let measured = measure(content.string, size: content.size, maxWidth: width,
                               bold: content.bold, hant: content.hant)
        return CGSize(width: measured.width, height: measured.height)
    }

    private func lineCount(_ attributed: NSAttributedString, width: CGFloat) -> Int {
        let storage = NSTextStorage(attributedString: attributed)
        let manager = NSLayoutManager()
        let container = NSTextContainer(
            size: NSSize(width: max(width, 1), height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        manager.ensureLayout(for: container)
        var count = 0
        var index = 0
        while index < manager.numberOfGlyphs {
            var range = NSRange()
            manager.lineFragmentRect(forGlyphAt: index, effectiveRange: &range)
            index = NSMaxRange(range)
            count += 1
        }
        return max(count, 1)
    }
}

/// Deterministic stand-in for layout tests.
public final class FixedTextMeasurer: CoreFFI.TextMeasuring {
    public let glyphWidth: CGFloat

    public init(glyphWidth: CGFloat = 12) {
        self.glyphWidth = glyphWidth
    }

    public func measure(_ text: String, size: CGFloat, maxWidth: CGFloat,
                        bold: Bool, hant: Bool) -> (width: CGFloat, height: CGFloat, lines: Int) {
        let glyph = size * 0.5
        let characters = CGFloat((text as NSString).length)
        let perLine = max((max(maxWidth, 1) / glyph).rounded(.down), 1)
        let lines = max((characters / perLine).rounded(.up), 1)
        return (min(characters, perLine) * glyph, lines * size * 1.4, Int(lines))
    }
}

/// Decode the client's artwork once: a display image plus the 64x64 pixels the
/// shared core uses for palette, tones and mesh.
public enum CoverImage {
    public static func decode(_ data: Data) -> (image: NSImage?, palette: [RGB], cover: Cover?) {
        let image = NSImage(data: data)
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceThumbnailMaxPixelSize: 64,
                kCGImageSourceCreateThumbnailFromImageAlways: true,
              ] as CFDictionary) else {
            return (image, RGB.neutralPalette, nil)
        }
        let side = 64
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        guard let context = pixels.withUnsafeMutableBytes({ raw -> CGContext? in
            CGContext(data: raw.baseAddress, width: side, height: side,
                      bitsPerComponent: 8, bytesPerRow: side * 4,
                      space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }) else {
            return (image, RGB.neutralPalette, nil)
        }
        // A CGBitmapContext's first row is the image's top row; no flip here.
        context.draw(thumbnail, in: CGRect(x: 0, y: 0, width: side, height: side))
        guard let cover = Cover(rgba: pixels) else {
            return (image, RGB.neutralPalette, nil)
        }
        return (image, cover.palette.map { RGB($0) }, cover)
    }
}

/// The shared 1200x1000 field: every bubble clips its own window onto it.
public enum MeshRenderer {
    public static let fieldWidth: CGFloat = 1200
    public static let fieldHeight: CGFloat = 1000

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

    public static func draw(_ image: CGImage, rect: CGRect, mesh: CGFloat, role: Role,
                            tint: RGB, field: CGRect, bounds: CGRect, context: CGContext) {
        let scale = max(mesh, 0.5)
        let size = CGSize(width: field.width / scale, height: field.height / scale)
        let half = CGSize(width: bounds.width / 2, height: bounds.height / 2)
        let origin = CGPoint(
            x: (field.minX - rect.minX) / scale + half.width * (1 - 1 / scale),
            y: (field.minY - rect.minY) / scale + half.height * (1 - 1 / scale))
        let meshRect = CGRect(origin: origin, size: size)
        // CGImage is top-row-first while the flipped view's context grows
        // downwards; flip around the field rect so the mesh is upright.
        context.saveGState()
        context.translateBy(x: meshRect.minX, y: meshRect.maxY)
        context.scaleBy(x: 1, y: -1)
        context.draw(image, in: CGRect(x: 0, y: 0,
                                       width: meshRect.width, height: meshRect.height))
        context.restoreGState()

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
}
