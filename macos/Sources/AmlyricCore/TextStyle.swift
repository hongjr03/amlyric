import Foundation
import AppKit
import CoreGraphics

public enum Role: Equatable, Sendable {
    case lead
    case backing
    case translation
    case status
}

/// Everything a bubble needs to lay out and draw its text. Metrics never depend
/// on `sungUnits`: only colours change between frames, so a line cannot reflow
/// while it is being sung.
public struct TextContent: Equatable, Sendable {
    public let string: String
    public let size: CGFloat
    public let bold: Bool
    public let role: Role
    public let sungUnits: Double
    public let right: Bool

    public init(string: String, size: CGFloat, bold: Bool, role: Role,
                sungUnits: Double = 0, right: Bool) {
        self.string = string
        self.size = size
        self.bold = bold
        self.role = role
        self.sungUnits = sungUnits
        self.right = right
    }
}

public protocol TextMeasuring {
    func measure(_ content: TextContent, width: CGFloat) -> CGSize
}

/// Real measurement through AppKit/CoreText. System fonts handle Latin/CJK
/// fallback and baseline alignment natively — no embedded font files and no
/// hand-tuned CJK baseline offset.
public struct AppKitTextMeasurer: TextMeasuring {
    public init() {}

    public func measure(_ content: TextContent, width: CGFloat) -> CGSize {
        let attributed = TextStyle.attributes(content, with: TextStyle.plain(content: content))
        let rect = attributed.boundingRect(
            with: NSSize(width: max(width, 1), height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        return CGSize(width: ceil(rect.width), height: ceil(rect.height))
    }
}

/// Deterministic stand-in for layout tests.
public struct FixedTextMeasurer: TextMeasuring {
    public let glyphWidth: CGFloat
    public init(glyphWidth: CGFloat = 12) { self.glyphWidth = glyphWidth }

    public func measure(_ content: TextContent, width: CGFloat) -> CGSize {
        let characters = CGFloat((content.string as NSString).length)
        let rows = max(1, (characters * glyphWidth / max(width, 1)).rounded(.up))
        return CGSize(width: min(characters * glyphWidth, width),
                      height: rows * content.size * 1.4)
    }
}

public enum TextStyle {
    public static func font(_ content: TextContent) -> NSFont {
        NSFont.systemFont(ofSize: content.size, weight: content.bold ? .semibold : .regular)
    }

    public static func paragraph(_ content: TextContent) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.alignment = content.right ? .right : .left
        style.lineBreakMode = .byWordWrapping
        // Do NOT force minimum/maximumLineHeight. A fixed line box pads the
        // space *below* the glyphs, so centring by the box pushes the visible
        // baseline several points off-centre (measured: +4.2pt at 29pt).
        // Natural font metrics plus modest spacing keep multi-line lyrics
        // readable and let CoreText align Latin/CJK baselines itself.
        style.lineSpacing = content.size * 0.18
        return style
    }

    public static func plain(content: TextContent) -> NSColor {
        switch content.role {
        case .lead: return NSColor(calibratedRed: 190 / 255, green: 204 / 255, blue: 197 / 255, alpha: 1)
        case .backing: return NSColor(calibratedRed: 174 / 255, green: 191 / 255, blue: 178 / 255, alpha: 1)
        case .translation: return NSColor(calibratedRed: 199 / 255, green: 210 / 255, blue: 201 / 255, alpha: 1)
        case .status: return NSColor(calibratedRed: 206 / 255, green: 217 / 255, blue: 211 / 255, alpha: 1)
        }
    }

    public static func bright(content: TextContent, tint: RGB) -> NSColor {
        switch content.role {
        case .lead:
            return NSColor(calibratedRed: 250 / 255 * 0.8 + tint.r * 0.2,
                           green: 246 / 255 * 0.8 + tint.g * 0.2,
                           blue: 238 / 255 * 0.8 + tint.b * 0.2, alpha: 1)
        case .backing:
            return NSColor(calibratedRed: 227 / 255, green: 236 / 255, blue: 228 / 255, alpha: 1)
        default:
            return .white
        }
    }

    /// Builds the same string every frame, colouring each composed character by
    /// how far the real TTML timing has progressed. Colour-only changes keep
    /// shaping/kerning/line breaks identical — no clip-rect geometry needed.
    public static func attributes(_ content: TextContent, with colour: NSColor) -> NSAttributedString {
        NSAttributedString(string: content.string, attributes: [
            .font: font(content),
            .foregroundColor: colour,
            .paragraphStyle: paragraph(content),
        ])
    }

    public static func attributed(_ content: TextContent, tint: RGB) -> NSAttributedString {
        let dim = plain(content: content)
        let bright = bright(content: content, tint: tint)
        let result = NSMutableAttributedString(string: content.string, attributes: [
            .font: font(content),
            .foregroundColor: dim,
            .paragraphStyle: paragraph(content),
        ])
        guard content.role == .lead || content.role == .backing else { return result }
        let ns = content.string as NSString
        var location = 0
        while location < ns.length {
            let range = ns.rangeOfComposedCharacterSequence(at: location)
            let length = Double(max(1, range.length))
            let fraction = min(max((content.sungUnits - Double(range.location)) / length, 0), 1)
            result.addAttribute(.foregroundColor, value: blend(dim, bright, fraction), range: range)
            location = NSMaxRange(range)
        }
        return result
    }

    private static func blend(_ a: NSColor, _ b: NSColor, _ t: CGFloat) -> NSColor {
        guard let a = a.usingColorSpace(.deviceRGB), let b = b.usingColorSpace(.deviceRGB) else {
            return t > 0.5 ? b : a
        }
        return NSColor(calibratedRed: a.redComponent + (b.redComponent - a.redComponent) * t,
                       green: a.greenComponent + (b.greenComponent - a.greenComponent) * t,
                       blue: a.blueComponent + (b.blueComponent - a.blueComponent) * t,
                       alpha: 1)
    }
}
