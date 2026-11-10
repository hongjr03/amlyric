import CoreGraphics

/// Window frames have to be whole points.
///
/// AppKit rounds a borderless window's *edges* to whole points, so a frame that
/// sits on a `.5` fraction flips between two integers every time it is set —
/// the bubble appears to buzz by a point and its width alternates by one. The
/// shared layout works in fractions (it eases positions), so the platform snaps
/// once, on the way to the window server, and the drawn content stays on the
/// pixel grid instead of being resampled at a fractional offset.
public enum PlacementSnap {
    public static func rect(_ rect: CGRect) -> CGRect {
        let minX = rect.minX.rounded()
        let minY = rect.minY.rounded()
        let maxX = rect.maxX.rounded()
        let maxY = rect.maxY.rounded()
        return CGRect(x: minX, y: minY,
                      width: max(maxX - minX, 1), height: max(maxY - minY, 1))
    }
}
