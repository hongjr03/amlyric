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
        public let opacity: CGFloat
        public let role: Role
        public let tint: [Float]
        public let mesh: CGFloat
        public let voice: UInt32
        public let content: Content?

        public init(id: String, rect: CGRect, opacity: CGFloat, role: Role,
                    tint: [Float], mesh: CGFloat, voice: UInt32, content: Content?) {
            self.id = id
            self.rect = rect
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
        public var surfaces: [Surface]

        public init(cover: CGRect, surfaces: [Surface]) {
            self.cover = cover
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
        /// Four spatial swatches, each RGB in 0...1.
        public let palette: [[Float]]

        public init?(rgba: [UInt8], width: Int = 64, height: Int = 64) {
            guard width > 0, height > 0, rgba.count == width * height * 4 else { return nil }
            guard let raw = rgba.withUnsafeBufferPointer({
                amlyric_cover_new(UInt32(width), UInt32(height), $0.baseAddress)
            }) else { return nil }
            self.raw = raw
            var flat = [Float](repeating: 0, count: 12)
            flat.withUnsafeMutableBufferPointer { amlyric_cover_palette(raw, $0.baseAddress) }
            palette = stride(from: 0, to: 12, by: 3).map {
                [flat[$0], flat[$0 + 1], flat[$0 + 2]]
            }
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
            return Scene(cover: cover, surfaces: converted)
        }

        private static func surface(_ raw: AmlyricSurface, fallbackID: String) -> Surface {
            let role: Role = switch Int(raw.role) {
            case AMLYRIC_ROLE_LEAD: .lead
            case AMLYRIC_ROLE_BACKING: .backing
            case AMLYRIC_ROLE_TRANSLATION: .translation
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
                : "\(raw.voice):\(raw.role == AMLYRIC_ROLE_TRANSLATION ? "t" : "o")"
            return Surface(
                id: id,
                rect: CGRect(x: CGFloat(raw.x), y: CGFloat(raw.y),
                             width: CGFloat(raw.width), height: CGFloat(raw.height)),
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
    /// Floats in the packed audio contract (`amlyric_core::background::Audio`).
    public static let audioFloats = 13

    public struct FieldView: Equatable, Sendable {
        public let zoom: CGSize
        public let drift: CGSize

        public init(zoom: CGSize, drift: CGSize) {
            self.zoom = zoom
            self.drift = drift
        }

        public static let still = FieldView(zoom: CGSize(width: 1, height: 1), drift: .zero)
    }

    /// Blurred, cover-fitted artwork as the shared field texture: the same
    /// `artwork_field` the Windows overlay uploads, so the two backgrounds are
    /// made from the same bytes.
    public static func artworkField(source: Data, width: Int, height: Int,
                                    columns: Int = CoverImage.fieldColumns,
                                    rows: Int = CoverImage.fieldRows) -> Data? {
        guard width > 1, height > 1, columns > 1, rows > 1,
              source.count >= width * height * 4 else { return nil }
        let needed = source.withUnsafeBytes { raw -> Int in
            amlyric_artwork_field(raw.bindMemory(to: UInt8.self).baseAddress,
                                  UInt32(width), UInt32(height),
                                  UInt32(columns), UInt32(rows), nil, 0)
        }
        guard needed > 0 else { return nil }
        var bytes = [UInt8](repeating: 0, count: needed)
        let written = source.withUnsafeBytes { raw -> Int in
            bytes.withUnsafeMutableBufferPointer { out in
                amlyric_artwork_field(raw.bindMemory(to: UInt8.self).baseAddress,
                                      UInt32(width), UInt32(height),
                                      UInt32(columns), UInt32(rows),
                                      out.baseAddress, out.count)
            }
        }
        guard written == needed else { return nil }
        return Data(bytes)
    }

    public final class Background {
        private let raw: OpaquePointer

        public init?() {
            guard let raw = amlyric_background_new() else { return nil }
            self.raw = raw
        }

        deinit { amlyric_background_free(raw) }

        /// `audio` is the thirteen packed floats of `background::Audio`, or nil
        /// when the platform captures nothing.
        public func advance(now: TimeInterval, palette: [[Float]], level: CGFloat,
                            audio: [Float]?, playing: Bool) {
            var flat = palette.flatMap { $0 }
            if flat.count < 12 { flat += [Float](repeating: 0, count: 12 - flat.count) }
            flat.withUnsafeMutableBufferPointer { paletteBuffer in
                if let audio, audio.count >= CoreFFI.audioFloats {
                    audio.withUnsafeBufferPointer { audioBuffer in
                        amlyric_background_advance(
                            raw, now, paletteBuffer.baseAddress, Float(level),
                            audioBuffer.baseAddress, playing ? 1 : 0
                        )
                    }
                } else {
                    amlyric_background_advance(
                        raw, now, paletteBuffer.baseAddress, Float(level), nil, playing ? 1 : 0
                    )
                }
            }
        }

        /// Zoom and drift every bubble applies to its sampled window of the
        /// field. Windows samples with the same transform, so both platforms
        /// move identically.
        public func view() -> FieldView {
            var values = [Float](repeating: 0, count: 4)
            let written = values.withUnsafeMutableBufferPointer {
                amlyric_background_view(raw, $0.baseAddress)
            }
            guard written == 4 else { return .still }
            return FieldView(zoom: CGSize(width: CGFloat(values[0]), height: CGFloat(values[1])),
                             drift: CGSize(width: CGFloat(values[2]), height: CGFloat(values[3])))
        }

        /// RGBA bytes for the shared mesh field.
        public func mesh(width: Int, height: Int) -> Data? {
            let needed = amlyric_background_mesh(
                raw, UInt32(width), UInt32(height), nil, 0
            )
            guard needed > 0 else { return nil }
            var bytes = [UInt8](repeating: 0, count: needed)
            let written = bytes.withUnsafeMutableBufferPointer {
                amlyric_background_mesh(raw, UInt32(width), UInt32(height),
                                        $0.baseAddress, $0.count)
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
