import AppKit
import CoreGraphics

/// Places the laid-out lyric string inside its bubble.
///
/// This is a separate, testable function because vertical centring is the one
/// place where AppKit's line-box metrics and what the eye sees disagree. It is
/// used by both the real bubble view and the offscreen pixel checks.
public enum TextRenderer {
    public static func draw(_ content: TextContent, tint: RGB, in bounds: CGRect) {
        let attributed = TextStyle.attributed(content, tint: tint)
        let textRect = bounds.insetBy(dx: Layout.HORIZONTAL, dy: Layout.VERTICAL)
        let measured = attributed.boundingRect(
            with: NSSize(width: textRect.width, height: CGFloat.greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        let origin = CGPoint(
            x: textRect.minX,
            y: textRect.minY + max(0, (textRect.height - measured.height) / 2))
        attributed.draw(in: NSRect(origin: origin,
                                   size: NSSize(width: textRect.width,
                                                height: textRect.height)))
    }
}
