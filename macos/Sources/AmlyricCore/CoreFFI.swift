import AppKit
import CAmlyric
import CoreGraphics
import Foundation

/// Thin Swift face of the shared Rust core. The C ABI is the contract; this
/// file only owns handles, converts the flat scene and forwards measurement.
public enum CoreFFI {
    public enum Role: String, Sendable {
        case lead
        case backing
        case translation
        case status
    }

    public struct Content: Equatable, Sendable {
        public let text: String
        public let size: CGFloat
        public let maxWidth: CGFloat
        public let bold: Bool
        public let hant: Bool
        public let right: Bool

        public init(text: String, size: CGFloat, maxWidth: CGFloat,
                    bold: Bool, hant: Bool, right: Bool) {
            self.text = text
            self.size = size
            self.maxWidth = maxWidth
            self.bold = bold
            self.hant = hant
            self.right = right
        }
    }

    public struct Surface: Equatable, Sendable {
        public let id: String
        public let rect: CGRect
        public let radius: CGFloat
        public let opacity: CGFloat
        public let role: Role
        public let tint: [Float]
        public let mesh: CGFloat
        public let voice: UInt32
        public let content: Content?

        public init(id: String, rect: CGRect, radius: CGFloat? = nil, opacity: CGFloat, role: Role,
                    tint: [Float], mesh: CGFloat, voice: UInt32, content: Content?) {
            self.id = id
            self.rect = rect
            self.radius = radius ?? Layout.surfaceRadius(size: rect.size)
            self.opacity = opacity
            self.role = role
            self.tint = tint
            self.mesh = mesh
            self.voice = voice
            self.content = content
        }
    }

    public struct Scene: Equatable, Sendable {
        public var cover: CGRect
        public var coverRadius: CGFloat
        public var surfaces: [Surface]

        public init(cover: CGRect, coverRadius: CGFloat? = nil, surfaces: [Surface]) {
            self.cover = cover
            self.coverRadius = coverRadius ?? Layout.artworkRadius(side: cover.width)
            self.surfaces = surfaces
        }
    }

    public struct Direction: Equatable, Sendable {
        public var right: Bool
        public var bottom: Bool

        public init(right: Bool = false, bottom: Bool = true) {
            self.right = right
            self.bottom = bottom
        }
    }

    public struct Placement: Equatable, Sendable {
        public var anchor: CGPoint
        public var direction: Direction

        public init(anchor: CGPoint, direction: Direction) {
            self.anchor = anchor
            self.direction = direction
        }
    }

    /// Platform text shaping. `measure` returns the widest line's advance and
    /// the wrapped line count; the box height is the shared 1.4em contract.
    public protocol TextMeasuring: AnyObject {
        func measure(_ text: String, size: CGFloat, maxWidth: CGFloat,
                     bold: Bool, hant: Bool) -> (width: CGFloat, lines: Int)
    }

    public final class Lyrics {
        let raw: OpaquePointer
        public let quality: String
        public let lineCount: Int
        public let timedUnitCount: Int

        public init?(ttml: String) {
            let bytes = Array(ttml.utf8)
            guard let raw = bytes.withUnsafeBufferPointer({
                amlyric_lyrics_parse($0.baseAddress, $0.count)
            }) else { return nil }
            self.raw = raw
            quality = amlyric_lyrics_quality(raw) == 1 ? "word" : "line"
            lineCount = Int(amlyric_lyrics_line_count(raw))
            timedUnitCount = Int(amlyric_lyrics_timed_unit_count(raw))
        }

        deinit { amlyric_lyrics_free(raw) }
    }

    public final class Cover {
        let raw: OpaquePointer

        public init?(rgba: [UInt8], width: Int = 64, height: Int = 64) {
            guard width > 0, height > 0, rgba.count == width * height * 4 else { return nil }
            guard let raw = rgba.withUnsafeBufferPointer({
                amlyric_cover_new(UInt32(width), UInt32(height), $0.baseAddress)
            }) else { return nil }
            self.raw = raw
        }

        deinit { amlyric_cover_free(raw) }
    }

    public final class Plan {
        private let raw: OpaquePointer
        public private(set) var width: CGFloat
        public private(set) var right: Bool

        public init?(lyrics: Lyrics, width: CGFloat, right: Bool, cover: Cover?) {
            let tones = amlyric_tones_new(cover?.raw, lyrics.raw)
            defer { amlyric_tones_free(tones) }
            guard let raw = amlyric_plan_new(
                lyrics.raw, Float(width), right ? 1 : 0, tones
            ) else { return nil }
            self.raw = raw
            self.width = width
            self.right = right
        }

        deinit { amlyric_plan_free(raw) }

        public func configure(width: CGFloat, right: Bool, measurer: TextMeasuring) {
            self.width = width
            self.right = right
            amlyric_plan_configure(
                raw, Float(width), right ? 1 : 0, measureTrampoline,
                Unmanaged.passUnretained(measurer as AnyObject).toOpaque()
            )
        }

        public func setVerticalBounds(minY: CGFloat, maxY: CGFloat) {
            amlyric_plan_set_vertical_bounds(raw, Float(minY), Float(maxY))
        }


        public func sungUnits(voice: UInt32, ms: Int) -> Double {
            amlyric_plan_sung_units(raw, voice, Double(ms))
        }

        public func update(ms: Int, now: TimeInterval, placement: Placement,
                           reduced: Bool, measurer: TextMeasuring,
                           capacity: Int = 32) -> Scene {
            var input = AmlyricUpdate()
            input.x = Float(placement.anchor.x)
            input.y = Float(placement.anchor.y)
            input.right = placement.direction.right ? 1 : 0
            input.bottom = placement.direction.bottom ? 1 : 0
            input.ms = Double(ms)
            input.now = now
            input.reduced = reduced ? 1 : 0
            var scene = AmlyricScene()
            var surfaces = [AmlyricSurface](repeating: AmlyricSurface(), count: capacity)
            let written = surfaces.withUnsafeMutableBufferPointer { buffer in
                amlyric_plan_update(
                    raw, &input, measureTrampoline,
                    Unmanaged.passUnretained(measurer as AnyObject).toOpaque(),
                    &scene, buffer.baseAddress, buffer.count
                )
            }
            let cover = CGRect(x: CGFloat(scene.cover_x), y: CGFloat(scene.cover_y),
                               width: CGFloat(scene.cover_w), height: CGFloat(scene.cover_h))
            let converted = surfaces.prefix(written).enumerated().map { index, surface in
                Self.surface(surface, fallbackID: "app:\(index)")
            }
            return Scene(cover: cover, coverRadius: CGFloat(scene.cover_radius), surfaces: converted)
        }

        private static func surface(_ raw: AmlyricSurface, fallbackID: String) -> Surface {
            let role: Role = switch raw.role {
            case UInt32(AMLYRIC_ROLE_LEAD): .lead
            case UInt32(AMLYRIC_ROLE_BACKING): .backing
            case UInt32(AMLYRIC_ROLE_TRANSLATION): .translation
            default: .status
            }
            let text = raw.text.map {
                String(decoding: UnsafeBufferPointer(start: $0, count: raw.text_len), as: UTF8.self)
            }
            let content = text.map {
                Content(text: $0, size: CGFloat(raw.text_size), maxWidth: CGFloat(raw.max_width),
                        bold: raw.bold != 0, hant: raw.hant != 0, right: raw.right != 0)
            }
            let id = raw.voice == UInt32.max
                ? fallbackID
                : "\(raw.voice):\(raw.role == UInt32(AMLYRIC_ROLE_TRANSLATION) ? "t" : "o")"
            return Surface(
                id: id,
                rect: CGRect(x: CGFloat(raw.x), y: CGFloat(raw.y),
                             width: CGFloat(raw.width), height: CGFloat(raw.height)),
                radius: CGFloat(raw.radius),
                opacity: CGFloat(raw.opacity),
                role: role,
                tint: [raw.tint.0, raw.tint.1, raw.tint.2],
                mesh: CGFloat(raw.mesh),
                voice: raw.voice,
                content: content
            )
        }
    }

    /// Sampling transform of the shared field.
    /// Floats in the packed audio contract (`[low, mid, high, flux, kick]`).
    public static let audioFloats = 5

    public final class Background {
        private let raw: OpaquePointer

        public init?() {
            guard let raw = amlyric_background_new() else { return nil }
            self.raw = raw
        }

        deinit { amlyric_background_free(raw) }

        /// Supply a decoded 128x128 RGBA artwork image to blur and crossfade into,
        /// or nil to fade cleanly back to the neutral backdrop.
        public func setCover(rgba: Data?, width: Int = CoverImage.fieldSourceSide,
                             height: Int = CoverImage.fieldSourceSide) {
            guard let rgba, width > 0, height > 0, rgba.count >= width * height * 4 else {
                amlyric_background_set_cover(raw, nil, 0, 0)
                return
            }
            rgba.withUnsafeBytes { rawBytes in
                amlyric_background_set_cover(
                    raw,
                    rawBytes.bindMemory(to: UInt8.self).baseAddress,
                    UInt32(width),
                    UInt32(height)
                )
            }
        }

        /// Advance the beat-reactive fluid state. Returns true while motion or crossfade is active.
        @discardableResult
        public func advance(now: TimeInterval, level: CGFloat, audio: [Float]?, playing: Bool) -> Bool {
            let animating: Int32 = if let audio, audio.count >= CoreFFI.audioFloats {
                audio.withUnsafeBufferPointer { audioBuffer in
                    amlyric_background_advance(
                        raw, now, Float(level), audioBuffer.baseAddress, playing ? 1 : 0
                    )
                }
            } else {
                amlyric_background_advance(raw, now, Float(level), nil, playing ? 1 : 0)
            }
            return animating != 0
        }

        /// RGBA bytes for the shared fluid field.
        public func render(columns: Int = MeshRenderer.meshColumns,
                           rows: Int = MeshRenderer.meshRows) -> Data? {
            let needed = amlyric_background_render(
                raw, UInt32(columns), UInt32(rows), nil, 0
            )
            guard needed > 0 else { return nil }
            var bytes = [UInt8](repeating: 0, count: needed)
            let written = bytes.withUnsafeMutableBufferPointer {
                amlyric_background_render(raw, UInt32(columns), UInt32(rows),
                                          $0.baseAddress, $0.count)
            }
            guard written == needed else { return nil }
            return Data(bytes)
        }

        /// Centered 2D Gaussian album-cover backlight (`side × side` premultiplied RGBA bytes).
        public func renderCoverGlow(side: Int = MeshRenderer.coverGlowSide,
                                    hasCover: Bool) -> Data? {
            let needed = amlyric_background_render_cover_glow(
                raw, UInt32(side), hasCover ? 1 : 0, nil, 0
            )
            guard needed > 0 else { return nil }
            var bytes = [UInt8](repeating: 0, count: needed)
            let written = bytes.withUnsafeMutableBufferPointer {
                amlyric_background_render_cover_glow(
                    raw, UInt32(side), hasCover ? 1 : 0, $0.baseAddress, $0.count
                )
            }
            guard written == needed else { return nil }
            return Data(bytes)
        }
    }

    public final class Clock {
        private let raw: OpaquePointer

        public init?() {
            guard let raw = amlyric_clock_new() else { return nil }
            self.raw = raw
        }

        deinit { amlyric_clock_free(raw) }

        public func reset() { amlyric_clock_reset(raw) }

        public func observe(rawMs: Int, playing: Bool, sampledAt: TimeInterval,
                            trackKey: String, now: TimeInterval) {
            let key = Array(trackKey.utf8)
            key.withUnsafeBufferPointer {
                amlyric_clock_observe(raw, Int64(rawMs), sampledAt, playing ? 1 : 0,
                                      $0.baseAddress, $0.count, now)
            }
        }

        public func tick(_ now: TimeInterval) -> Int {
            Int(amlyric_clock_tick(raw, now))
        }
    }
}

private func measureTrampoline(
    _ ctx: UnsafeMutableRawPointer?, _ text: UnsafePointer<UInt8>?, _ len: Int,
    _ size: Float, _ maxWidth: Float, _ bold: Int32, _ hant: Int32
) -> AmlyricMetrics {
    var metrics = AmlyricMetrics()
    guard let ctx, let text,
          let measurer = Unmanaged<AnyObject>.fromOpaque(ctx)
            .takeUnretainedValue() as? CoreFFI.TextMeasuring
    else { return metrics }
    let string = String(decoding: UnsafeBufferPointer(start: text, count: len), as: UTF8.self)
    let measured = measurer.measure(string, size: CGFloat(size), maxWidth: CGFloat(maxWidth),
                                    bold: bold != 0, hant: hant != 0)
    metrics.width = Float(measured.width)
    metrics.lines = UInt32(max(0, measured.lines))
    return metrics
}
