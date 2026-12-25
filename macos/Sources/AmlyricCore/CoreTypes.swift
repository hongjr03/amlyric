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

    public var cgColor: CGColor { CGColor(red: r, green: g, blue: b, alpha: 1) }
    public var nsColor: NSColor { NSColor(calibratedRed: r, green: g, blue: b, alpha: 1) }
    public var floats: [Float] { [Float(r), Float(g), Float(b)] }
}

/// Layout constants and proportional radius rules shared with the Rust core;
/// the extra glow padding only matters to the platform renderer.
public enum Layout {
    public static let COVER: CGFloat = 64
    public static let COVER_GLOW_PAD: CGFloat = 26
    public static let RADIUS: CGFloat = 14
    public static let HORIZONTAL: CGFloat = 14
    public static let VERTICAL: CGFloat = 8
    public static let CORNER_RATIO: CGFloat = 0.22
    public static let RADIUS_MIN: CGFloat = 6
    public static let BUBBLE_RADIUS_MAX: CGFloat = 16
    public static let ARTWORK_RADIUS_MAX: CGFloat = 28

    public static func surfaceRadius(width: CGFloat, height: CGFloat) -> CGFloat {
        let minSide = max(min(width, height), 0)
        return min(max((minSide * CORNER_RATIO).rounded(), RADIUS_MIN), min(BUBBLE_RADIUS_MAX, minSide * 0.5))
    }

    public static func surfaceRadius(size: CGSize) -> CGFloat {
        surfaceRadius(width: size.width, height: size.height)
    }

    public static func artworkRadius(side: CGFloat) -> CGFloat {
        let clamped = max(side, 0)
        let raw = min(clamped * CORNER_RATIO, RADIUS + max(clamped - COVER, 0) * 0.065)
        return min(max(raw.rounded(), RADIUS_MIN), min(ARTWORK_RADIUS_MAX, clamped * 0.5))
    }

    public static func concentricRadius(outer: CGFloat, inset: CGFloat) -> CGFloat {
        max(outer - inset, RADIUS_MIN)
    }

    public static func innerStrokeRadius(outer: CGFloat, inset: CGFloat) -> CGFloat {
        max(outer - inset, 1)
    }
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
/// shared core uses for tone assignment, and the 128x128 RGBA image fed into
/// the beat-reactive aurora fluid field.
public enum CoverImage {
    public static let fieldSourceSide = 128

    public static func decode(_ data: Data)
        -> (image: NSImage?, cover: Cover?, rgba128: Data?) {
        let image = NSImage(data: data)
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let pixels64 = rgba(source, side: 64),
              let cover = Cover(rgba: pixels64) else {
            return (image, nil, nil)
        }
        let rgba128 = rgba(source, side: fieldSourceSide).map { Data($0) }
        return (image, cover, rgba128)
    }

    private static func rgba(_ source: CGImageSource, side: Int) -> [UInt8]? {
        guard let thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceThumbnailMaxPixelSize: side,
            kCGImageSourceCreateThumbnailFromImageAlways: true,
        ] as CFDictionary) else { return nil }
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        guard let context = pixels.withUnsafeMutableBytes({ raw -> CGContext? in
            CGContext(data: raw.baseAddress, width: side, height: side,
                      bitsPerComponent: 8, bytesPerRow: side * 4,
                      space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }) else { return nil }
        // A CGBitmapContext's first row is the image's top row; no flip here.
        context.draw(thumbnail, in: CGRect(x: 0, y: 0, width: side, height: side))
        return pixels
    }
}

/// The shared 1200x1000 field: every bubble samples its own window of the
/// single-pass beat-reactive aurora texture rendered by `amlyric-core`.
public enum MeshRenderer {
    public static let fieldWidth: CGFloat = 1200
    public static let fieldHeight: CGFloat = 1000
    public static let meshColumns = 128
    public static let meshRows = 107
    public static let coverGlowSide = 88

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

    /// Where the whole field texture has to go so that the bubble shows its
    /// window onto the shared aurora field. Mirrors the Windows `bubble.wgsl`
    /// UV mapping.
    public static func textureRect(rect: CGRect, mesh: CGFloat, field: CGRect) -> CGRect {
        let scale = max(mesh, 0.5)
        let centre = CGPoint(x: rect.midX, y: rect.midY)
        let sampled = CGRect(x: centre.x + (rect.minX - centre.x) * scale,
                             y: centre.y + (rect.minY - centre.y) * scale,
                             width: rect.width * scale, height: rect.height * scale)
        let uv = CGRect(x: (sampled.minX - field.minX) / field.width,
                        y: (sampled.minY - field.minY) / field.height,
                        width: sampled.width / field.width,
                        height: sampled.height / field.height)
        guard uv.width > 0, uv.height > 0 else { return rect }
        return CGRect(x: rect.minX - uv.minX * rect.width / uv.width,
                      y: rect.minY - uv.minY * rect.height / uv.height,
                      width: rect.width / uv.width,
                      height: rect.height / uv.height)
    }

    public static func paint(fieldImage: CGImage?, rect: CGRect, mesh: CGFloat,
                             field: CGRect, role: Role, tint: RGB,
                             bounds: CGRect, context: CGContext) {
        let bubble = CGRect(origin: .zero, size: rect.size)
        let localField = CGRect(x: field.minX - rect.minX, y: field.minY - rect.minY,
                                width: field.width, height: field.height)
        let target = textureRect(rect: bubble, mesh: mesh, field: localField)
        if let fieldImage {
            drawUpright(fieldImage, in: target, context: context)
        } else {
            context.setFillColor(NSColor(calibratedWhite: 0.08, alpha: 1).cgColor)
            context.fill(bounds)
        }
        if role == .backing || role == .translation {
            context.setFillColor(NSColor(calibratedWhite: 0, alpha: 22 / 255).cgColor)
            context.fill(bounds)
        }
        if tint != .white {
            context.setFillColor(NSColor(calibratedRed: tint.r, green: tint.g,
                                         blue: tint.b, alpha: 72 / 255).cgColor)
            context.fill(bounds)
        }
    }

    public static func drawUpright(_ image: CGImage, in target: CGRect, context: CGContext) {
        // CGImage is top-row-first while the flipped view's context grows
        // downwards; flip around the target rect so the texture is upright.
        context.saveGState()
        context.translateBy(x: target.minX, y: target.maxY)
        context.scaleBy(x: 1, y: -1)
        context.draw(image, in: CGRect(x: 0, y: 0, width: target.width, height: target.height))
        context.restoreGState()
    }
}
