import AppKit
import CoreGraphics

public enum TextStyle {
    public static func latinFont(_ content: TextContent) -> NSFont {
        NSFont.systemFont(ofSize: content.size, weight: content.bold ? .semibold : .regular)
    }

    public static func cjkFont(_ content: TextContent) -> NSFont? {
        let face = content.bold ? "Semibold" : "Regular"
        return NSFont(name: content.hant ? "PingFangTC-\(face)" : "PingFangSC-\(face)",
                      size: content.size)
    }

    /// Han, kana, CJK punctuation and full-width forms. Everything else keeps
    /// the system face, which is what Apple's own lyrics view does.
    private static func isCJK(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x2E80...0x2EFF, 0x3000...0x303F, 0x3040...0x30FF, 0x3100...0x312F,
             0x3400...0x4DBF, 0x4E00...0x9FFF, 0xF900...0xFAFF, 0xFE30...0xFE4F,
             0xFF00...0xFFEF, 0x20000...0x2FA1F:
            return true
        default:
            return false
        }
    }

    /// Assign fonts per composed character. `systemFont` falls back to
    /// `.PingFangUIDisplaySC-Regular` for CJK (losing the weight) and inherits
    /// the system UI tracking; an explicit PingFang keeps both the face and the
    /// 1.0em advance that matches the Windows build.
    private static func applyFonts(_ result: NSMutableAttributedString, _ content: TextContent) {
        let latin = latinFont(content)
        let cjk = cjkFont(content) ?? latin
        let string = content.string as NSString
        var index = 0
        while index < string.length {
            let range = string.rangeOfComposedCharacterSequence(at: index)
            let scalar = string.substring(with: range).unicodeScalars.first
            let font = scalar.map(isCJK) ?? false ? cjk : latin
            result.addAttribute(.font, value: font, range: range)
            index = NSMaxRange(range)
        }
    }

    public static func paragraph(_ content: TextContent) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.alignment = content.right ? .right : .left
        style.lineBreakMode = .byWordWrapping
        // The shared core owns the line box (1.4em per line). Adding platform
        // leading here would overflow that contract on multi-line lyrics; the
        // natural line height is 1.4em for PingFang and 1.178em for SF Pro.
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
        let result = NSMutableAttributedString(string: content.string, attributes: [
            .foregroundColor: colour,
            .paragraphStyle: paragraph(content),
        ])
        applyFonts(result, content)
        return result
    }

    public static func attributed(_ content: TextContent, tint: RGB) -> NSAttributedString {
        let dim = plain(content: content)
        let bright = bright(content: content, tint: tint)
        let result = NSMutableAttributedString(string: content.string, attributes: [
            .foregroundColor: dim,
            .paragraphStyle: paragraph(content),
        ])
        applyFonts(result, content)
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
