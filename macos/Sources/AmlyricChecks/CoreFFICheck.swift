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
                     bold: Bool, hant: Bool) -> (width: CGFloat, lines: Int) {
            let glyph = size * 0.5
            let characters = CGFloat(text.unicodeScalars.count)
            let perLine = max((maxWidth / glyph).rounded(.down), 1)
            let lines = max((characters / perLine).rounded(.up), 1)
            return (min(characters, perLine) * glyph, Int(lines))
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

        guard let plan = CoreFFI.Plan(lyrics: lyrics, width: 400, right: false, cover: cover) else {
            throw Failure(message: "plan")
        }
        plan.setVerticalBounds(minY: 14, maxY: 900)
        let measurer = FixedMeasurer()
        let placement = CoreFFI.Placement(
            anchor: CGPoint(x: 40, y: 100),
            direction: CoreFFI.Direction(right: false, bottom: true))
        let scene = plan.update(ms: 500, now: 1000, placement: placement,
                                reduced: true, measurer: measurer)
        try equal(scene.cover, CGRect(x: 40, y: 100, width: 64, height: 64), "cover rect")
        try equal(scene.coverRadius, 14, "cover radius")
        try equal(scene.surfaces.count, 1, "one lead")
        let lead = scene.surfaces[0]
        try equal(lead.role, .lead, "role")
        try equal(lead.voice, 0, "voice")
        try equal(lead.radius, 14, "lead radius")
        try equal(lead.content?.text, "abc def", "text")
        try equal(lead.content?.size, 29, "size")
        try equal(lead.rect.minY, scene.cover.minY, "baseline")
        try expect(abs(plan.sungUnits(voice: 0, ms: 500) - 7) < 0.001, "sung units")

        guard let background = CoreFFI.Background() else {
            throw Failure(message: "background")
        }
        let rgba128 = [UInt8](repeating: 255, count: 128 * 128 * 4)
        background.setCover(rgba: Data(rgba128), width: 128, height: 128)
        let animating = background.advance(now: 1000, level: 0.5,
                                           audio: [0.4, 0.2, 0.1, 0.3, 0.8], playing: true)
        try expect(animating, "background animates during cover fade / beat")
        guard let field = background.render(columns: 8, rows: 4) else {
            throw Failure(message: "field render")
        }
        try equal(field.count, 8 * 4 * 4, "field size")
        try expect(field.enumerated().allSatisfy { offset, byte in
            offset % 4 != 3 || byte == 255
        }, "field alpha opaque")
        guard let glow = background.renderCoverGlow(side: 32, hasCover: true) else {
            throw Failure(message: "cover glow render")
        }
        try equal(glow.count, 32 * 32 * 4, "cover glow size")
        try expect(stride(from: 0, to: glow.count, by: 4).allSatisfy { offset in
            let a = glow[offset + 3]
            return glow[offset] <= a && glow[offset + 1] <= a && glow[offset + 2] <= a
        }, "cover glow stays premultiplied")

        guard let clock = CoreFFI.Clock() else {
            throw Failure(message: "clock")
        }
        clock.observe(rawMs: 1000, playing: true, sampledAt: 1000, trackKey: "k", now: 1000)
        try equal(clock.tick(1000), 1000, "clock anchor")
        try equal(clock.tick(1001), 2000, "clock tick")
    }
}
