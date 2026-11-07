import CoreGraphics
import Foundation
import AmlyricCore

/// Exercises the C ABI from the app's own package: parse, cover, tones, plan,
/// measurement callback, scene, highlight, mesh and clock.
enum CoreFFICheck {
    struct Failure: Error, CustomStringConvertible {
        let message: String
        var description: String { message }
    }

    private static func expect(_ condition: Bool, _ message: String) throws {
        if !condition { throw Failure(message: message) }
    }

    private static func equal<T: Equatable>(_ one: T, _ two: T, _ message: String) throws {
        if one != two { throw Failure(message: "\(message): \(one) != \(two)") }
    }

    private final class FixedMeasurer: CoreFFI.TextMeasuring {
        func measure(_ text: String, size: CGFloat, maxWidth: CGFloat,
                     bold: Bool, hant: Bool) -> (width: CGFloat, height: CGFloat, lines: Int) {
            let glyph = size * 0.5
            let characters = CGFloat(text.unicodeScalars.count)
            let perLine = max((maxWidth / glyph).rounded(.down), 1)
            let lines = max((characters / perLine).rounded(.up), 1)
            return (min(characters, perLine) * glyph, lines * size * 1.4, Int(lines))
        }
    }

    static func run() throws {
        let xml = #"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="4">abc def<span ttm:role="x-bg" begin="1" end="5">hum</span></p></body></tt>"#
        guard let lyrics = CoreFFI.Lyrics(ttml: xml) else {
            throw Failure(message: "parse")
        }
        try equal(lyrics.lineCount, 1, "line count")
        try equal(lyrics.quality, "line", "line quality")
        try equal(lyrics.timedUnitCount, 0, "no word timing")

        var rgba = [UInt8](repeating: 0, count: 64 * 64 * 4)
        for index in stride(from: 0, to: rgba.count, by: 4) {
            rgba[index] = 120
            rgba[index + 1] = 60
            rgba[index + 2] = 30
            rgba[index + 3] = 255
        }
        guard let cover = CoreFFI.Cover(rgba: rgba) else {
            throw Failure(message: "cover")
        }
        try equal(cover.palette.count, 4, "palette count")
        try expect(cover.palette.allSatisfy { $0.allSatisfy { $0 > 0 } }, "palette range")

        guard let plan = CoreFFI.Plan(lyrics: lyrics, width: 400, right: false, cover: cover) else {
            throw Failure(message: "plan")
        }
        let measurer = FixedMeasurer()
        let placement = CoreFFI.Placement(
            anchor: CGPoint(x: 40, y: 100),
            direction: CoreFFI.Direction(right: false, bottom: true))
        let scene = plan.update(ms: 500, now: 1000, placement: placement,
                                reduced: true, measurer: measurer)
        try equal(scene.cover, CGRect(x: 40, y: 100, width: 64, height: 64), "cover rect")
        try equal(scene.surfaces.count, 1, "one lead")
        let lead = scene.surfaces[0]
        try equal(lead.role, .lead, "role")
        try equal(lead.voice, 0, "voice")
        try equal(lead.content?.text, "abc def", "text")
        try equal(lead.content?.size, 29, "size")
        try equal(lead.rect.minY, scene.cover.minY, "baseline")
        try expect(abs(plan.sungUnits(voice: 0, ms: 500) - 7) < 0.001, "sung units")
        try expect(plan.activity(at: 500) > 0, "activity")

        guard let background = CoreFFI.Background() else {
            throw Failure(message: "background")
        }
        background.advance(now: 1000, palette: cover.palette, level: 0.5,
                           bands: nil, playing: true)
        guard let mesh = background.mesh(width: 8, height: 4) else {
            throw Failure(message: "mesh")
        }
        try equal(mesh.count, 8 * 4 * 4, "mesh size")
        try expect(mesh.enumerated().allSatisfy { offset, byte in
            offset % 4 == 3 ? byte == 255 : byte <= 77
        }, "mesh is dark and opaque")

        guard let clock = CoreFFI.Clock() else {
            throw Failure(message: "clock")
        }
        clock.observe(rawMs: 1000, playing: true, sampledAt: 1000, trackKey: "k", now: 1000)
        try equal(clock.tick(1000), 1000, "clock anchor")
        try equal(clock.tick(1001), 2000, "clock tick")
    }
}
