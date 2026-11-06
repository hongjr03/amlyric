import Foundation
import AppKit
import CoreGraphics

/// The cover-coloured flowing mesh behind the bubbles.
///
/// Ported from `crates/../background.rs`, not approximated with radial
/// gradients: four rotated anisotropic Gaussians are **weighted-averaged**
/// (not added), the sample coordinates are sine-warped, and the result is
/// clamped into the same dark band that keeps white lyrics readable. One
/// texture covers a single 1200x1000 field shared by every bubble, so
/// neighbouring bubbles see a continuous background instead of each getting
/// its own set of colour blobs.
public enum MeshRenderer {
    public static let fieldWidth: CGFloat = 1200
    public static let fieldHeight: CGFloat = 1000

    /// Windows centres the field on `placement.anchor`, i.e. the cover's
    /// top-left corner, not its centre. Keeping that exact origin makes the
    /// UV slice each bubble sees identical to the reference build.
    public static func fieldRect(cover: CGRect) -> CGRect {
        CGRect(x: cover.minX - fieldWidth / 2,
               y: cover.minY - fieldHeight / 2,
               width: fieldWidth, height: fieldHeight)
    }

    /// Generates the whole field as a small texture; CoreGraphics scales it
    /// bilinearly when each bubble clips its own window onto it.
    public static func image(palette: [RGB], flow: Flow,
                             width: Int = 128, height: Int = 48) -> CGImage? {
        guard width > 1, height > 1, !palette.isEmpty else { return nil }
        let parameters = flow.meshParameters
        let centres: [CGPoint] = (0..<4).map { flow.center($0) }
        var pixels = [UInt8](repeating: 0, count: width * height * 4)

        for y in 0..<height {
            for x in 0..<width {
                let u = CGFloat(x) / CGFloat(width - 1)
                let v = CGFloat(y) / CGFloat(height - 1)
                let warpedU = u
                    + (0.018 + parameters.variation * 0.02)
                    * sin(v * .pi * 2 + parameters.phase * 0.8 + parameters.turn)
                let warpedV = v
                    + (0.035 + parameters.impulse * 0.03)
                    * sin(u * .pi * 2 * 1.3 - parameters.phase * 0.65)
                var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0
                var total: CGFloat = 0
                for index in 0..<4 {
                    let centre = centres[index]
                    let dx = warpedU - centre.x
                    let dy = warpedV - centre.y
                    let angle = parameters.turn * 0.3 + CGFloat(index) * 0.7
                    let a = dx * cos(angle) - dy * sin(angle)
                    let b = dx * sin(angle) + dy * cos(angle)
                    let spread = 6 + 1.4 * sin(parameters.phase * 0.35 + CGFloat(index))
                        + parameters.body * 1.2 - parameters.impulse
                    let weight = exp(-(a * a * 1.2 + b * b * 0.65) * spread)
                    total += weight
                    let colour = palette[index % palette.count]
                    red += colour.r * weight
                    green += colour.g * weight
                    blue += colour.b * weight
                }
                let divisor = max(total, 0.0001)
                let offset = (y * width + x) * 4
                pixels[offset] = byte(clamp(red / divisor))
                pixels[offset + 1] = byte(clamp(green / divisor))
                pixels[offset + 2] = byte(clamp(blue / divisor))
                pixels[offset + 3] = 255
            }
        }
        return pixels.withUnsafeMutableBytes { raw -> CGImage? in
            CGContext(data: raw.baseAddress, width: width, height: height,
                      bitsPerComponent: 8, bytesPerRow: width * 4,
                      space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?
                .makeImage()
        }
    }

    private static func clamp(_ value: CGFloat) -> CGFloat {
        min(max(value, 0.035), 0.30)
    }

    private static func byte(_ value: CGFloat) -> UInt8 {
        UInt8(min(max(value * 255, 0), 255))
    }

    /// Draws the shared field clipped to this bubble. `bounds` is the bubble's
    /// own flipped-view bounds; `surface.rect` is its position in layout space.
    /// `mesh` scales sampling frequency around the bubble centre (the
    /// near-monochrome voice texture, not a symbol).
    public static func draw(_ image: CGImage, surface: Surface, field: CGRect,
                            bounds: CGRect, context: CGContext) {
        let scale = max(surface.mesh, 0.5)
        let size = CGSize(width: field.width / scale, height: field.height / scale)
        let half = CGSize(width: bounds.width / 2, height: bounds.height / 2)
        let origin = CGPoint(
            x: (field.minX - surface.rect.minX) / scale + half.width * (1 - 1 / scale),
            y: (field.minY - surface.rect.minY) / scale + half.height * (1 - 1 / scale))
        let meshRect = CGRect(origin: origin, size: size)
        // CGImage is top-row-first while the flipped view's context grows
        // downwards; flip around the field rect so the mesh is upright.
        context.saveGState()
        context.translateBy(x: meshRect.minX, y: meshRect.maxY)
        context.scaleBy(x: 1, y: -1)
        context.draw(image, in: CGRect(x: 0, y: 0,
                                       width: meshRect.width, height: meshRect.height))
        context.restoreGState()

        if surface.role != .lead {
            context.setFillColor(NSColor(calibratedWhite: 0, alpha: 22 / 255).cgColor)
            context.fill(bounds)
        }
        if surface.tint != .white {
            let tint = surface.tint
            context.setFillColor(NSColor(calibratedRed: tint.r, green: tint.g,
                                         blue: tint.b, alpha: 92 / 255).cgColor)
            context.fill(bounds)
        }
    }
}
