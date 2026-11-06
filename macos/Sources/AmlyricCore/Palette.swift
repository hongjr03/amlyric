import Foundation
import AppKit
import CoreGraphics

public struct RGB: Equatable, Sendable {
    public var r: CGFloat
    public var g: CGFloat
    public var b: CGFloat

    public init(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat) {
        self.r = r
        self.g = g
        self.b = b
    }

    public static let white = RGB(1, 1, 1)
    public static let neutral = RGB(0.18, 0.20, 0.21)

    public var cgColor: CGColor {
        CGColor(red: r, green: g, blue: b, alpha: 1)
    }

    public var nsColor: NSColor { NSColor(calibratedRed: r, green: g, blue: b, alpha: 1) }
}

public enum Palette {
    public static let neutral: [RGB] = [
        RGB(0.14, 0.18, 0.21), RGB(0.19, 0.20, 0.22),
        RGB(0.13, 0.17, 0.19), RGB(0.20, 0.17, 0.18),
    ]

    /// Decodes the client's own artwork and samples four spatial averages.
    /// The Windows version did the same after a long chain of verified
    /// artwork.sqlite lookups; AppleScript hands us the image directly.
    public static func cover(from data: Data) -> (NSImage?, [RGB]) {
        let image = NSImage(data: data)
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceThumbnailMaxPixelSize: 64,
                kCGImageSourceCreateThumbnailFromImageAlways: true,
              ] as CFDictionary)
        else { return (image, Palette.neutral) }

        let size = 64
        var pixels = [UInt8](repeating: 0, count: size * size * 4)
        let colorspace = CGColorSpaceCreateDeviceRGB()
        guard let context = pixels.withUnsafeMutableBytes({ raw -> CGContext? in
            CGContext(data: raw.baseAddress, width: size, height: size,
                      bitsPerComponent: 8, bytesPerRow: size * 4,
                      space: colorspace,
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }) else { return (image, Palette.neutral) }
        // A CGBitmapContext's first row is the image's top row, which is
        // exactly the row order the quadrant loop below expects. Do NOT add
        // a CG flip here: CGContextDrawImage already maps CGImage row 0 to
        // the first buffer row. (The flipped NSView drawing path is separate.)
        context.draw(thumbnail, in: CGRect(x: 0, y: 0, width: size, height: size))

        var result = Palette.neutral
        for quadrant in 0..<4 {
            var sum = RGB(0, 0, 0)
            var weight: CGFloat = 0
            for y in 0..<size {
                for x in 0..<size {
                    if (x >= size / 2 ? 1 : 0) + (y >= size / 2 ? 2 : 0) != quadrant { continue }
                    let offset = (y * size + x) * 4
                    let r = CGFloat(pixels[offset]) / 255
                    let g = CGFloat(pixels[offset + 1]) / 255
                    let b = CGFloat(pixels[offset + 2]) / 255
                    let alpha = CGFloat(pixels[offset + 3]) / 255
                    let chroma = max(r, g, b) - min(r, g, b)
                    let w = (0.4 + chroma) * alpha
                    sum = RGB(sum.r + r * w, sum.g + g * w, sum.b + b * w)
                    weight += w
                }
            }
            guard weight > 0 else { continue }
            let mean = RGB(sum.r / weight, sum.g / weight, sum.b / weight)
            let luma = 0.2126 * mean.r + 0.7152 * mean.g + 0.0722 * mean.b
            // Keep text on a dark, nearly opaque surface even for white covers.
            // The Windows build keeps 85% of the chroma offset; macOS covers
            // are often low-saturation artwork, which made the shared mesh
            // almost flat, so keep a little more while staying in [0.045, 0.30].
            result[quadrant] = RGB(
                min(max(0.055 + 0.27 * (luma + (mean.r - luma) * 1.10), 0.045), 0.30),
                min(max(0.055 + 0.27 * (luma + (mean.g - luma) * 1.10), 0.045), 0.30),
                min(max(0.055 + 0.27 * (luma + (mean.b - luma) * 1.10), 0.045), 0.30))
        }
        return (image, result)
    }
}
