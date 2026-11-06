import AppKit
import CoreGraphics

/// Draws the client's artwork upright inside a flipped `NSView`.
///
/// `NSImage.draw(in:from:operation:fraction:)` ignores the graphics context's
/// flipped state and renders the image upside-down in a flipped view. AppKit's
/// `respectFlipped:` variant accounts for it (and still handles EXIF
/// orientation from Music.app's JPEGs). Both the overlay and its tests go
/// through this one function so orientation cannot regress.
public enum CoverRenderer {
    public static func draw(_ image: NSImage, in rect: CGRect) {
        image.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1,
                   respectFlipped: true, hints: nil)
    }
}
