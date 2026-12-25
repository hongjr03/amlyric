// Standalone check that the C ABI is usable from Swift: parse TTML, build a
// plan with a measurement callback, read a scene, a highlight, the mesh and a
// clock. Not part of the app; run via crates/ffi/README.md.
import Foundation
import CAmlyric

final class Measurer {
    func measure(_ text: String, size: Float, maxWidth: Float) -> AmlyricMetrics {
        let chars = Float(text.unicodeScalars.count)
        let glyph = size * 0.5
        let perLine = max((maxWidth / glyph).rounded(.down), 1)
        let lines = max((chars / perLine).rounded(.up), 1)
        var metrics = AmlyricMetrics()
        metrics.width = min(chars, perLine) * glyph
        metrics.lines = UInt32(lines)
        return metrics
    }
}

func measureTrampoline(_ ctx: UnsafeMutableRawPointer?, _ text: UnsafePointer<UInt8>?,
                       _ len: Int, _ size: Float, _ maxWidth: Float,
                       _ bold: Int32, _ hant: Int32) -> AmlyricMetrics {
    guard let ctx, let text else {
        var zero = AmlyricMetrics()
        zero.width = 0
        zero.lines = 0
        return zero
    }
    let measurer = Unmanaged<Measurer>.fromOpaque(ctx).takeUnretainedValue()
    let string = String(decoding: UnsafeBufferPointer(start: text, count: len), as: UTF8.self)
    return measurer.measure(string, size: size, maxWidth: maxWidth)
}

func string(_ pointer: UnsafePointer<UInt8>?, _ length: Int) -> String {
    guard let pointer, length > 0 else { return "" }
    return String(decoding: UnsafeBufferPointer(start: pointer, count: length), as: UTF8.self)
}

let ttml = #"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="4">abc def<span ttm:role="x-bg" begin="1" end="5">hum</span></p></body></tt>"#
var ttmlBytes = Array(ttml.utf8)

let lyrics: OpaquePointer? = ttmlBytes.withUnsafeBufferPointer {
    amlyric_lyrics_parse($0.baseAddress, $0.count)
}
precondition(lyrics != nil, "parse")
precondition(amlyric_lyrics_line_count(lyrics) == 1, "line count")
precondition(amlyric_lyrics_quality(lyrics) == 0, "line quality")

var rgba = [UInt8](repeating: 0, count: 64 * 64 * 4)
for i in stride(from: 0, to: rgba.count, by: 4) {
    rgba[i] = 120
    rgba[i + 1] = 60
    rgba[i + 2] = 30
    rgba[i + 3] = 255
}
let cover: OpaquePointer? = rgba.withUnsafeBufferPointer {
    amlyric_cover_new(64, 64, $0.baseAddress)
}
precondition(cover != nil, "cover")

let tones = amlyric_tones_new(cover, lyrics)
let plan = amlyric_plan_new(lyrics, 400, 0, tones)
precondition(plan != nil, "plan")
amlyric_tones_free(tones) // the plan copied the tones

let measurer = Measurer()

func update(plan: OpaquePointer?, ms: Double, now: Double) -> (AmlyricScene, [AmlyricSurface]) {
    var input = AmlyricUpdate()
    input.x = 40
    input.y = 100
    input.right = 0
    input.bottom = 1
    input.ms = ms
    input.now = now
    input.reduced = 1
    var scene = AmlyricScene()
    var surfaces = [AmlyricSurface](repeating: AmlyricSurface(), count: 8)
    let written = surfaces.withUnsafeMutableBufferPointer { buffer in
        amlyric_plan_update(plan, &input, measureTrampoline,
                            Unmanaged.passUnretained(measurer).toOpaque(),
                            &scene, buffer.baseAddress, buffer.count)
    }
    precondition(written == scene.count, "capacity")
    return (scene, Array(surfaces.prefix(written)))
}

var (scene, surfaces) = update(plan: plan, ms: 500, now: 1000)
precondition(scene.count == 1, "one lead")
precondition(scene.cover_w == 64 && scene.cover_h == 64, "cover rect")
precondition(scene.cover_radius == 14, "cover radius")
let lead = surfaces[0]
precondition(lead.role == AMLYRIC_ROLE_LEAD, "role")
precondition(lead.voice == 0, "voice")
precondition(lead.radius == 14, "lead radius")
precondition(string(lead.text, lead.text_len) == "abc def", "text")
precondition(lead.text_size == 29, "size")
precondition(lead.y == scene.cover_y, "baseline")
precondition(abs(amlyric_plan_sung_units(plan, 0, 500) - 7) < 0.001, "sung units")

surfaces = update(plan: plan, ms: 2500, now: 1001).1
precondition(surfaces.count == 2, "lead + backing")
precondition(surfaces[1].radius < surfaces[0].radius, "backing radius smaller than lead")

let background = amlyric_background_new()
var rgba128 = [UInt8](repeating: 255, count: 128 * 128 * 4)
rgba128.withUnsafeBufferPointer {
    amlyric_background_set_cover(background, $0.baseAddress, 128, 128)
}
let audio: [Float] = [0.4, 0.2, 0.1, 0.3, 0.8]
let animating = audio.withUnsafeBufferPointer {
    amlyric_background_advance(background, 1000, 0.5, $0.baseAddress, 1)
}
precondition(animating == 1, "animating")
var params = AmlyricAuroraParams()
precondition(amlyric_background_params(background, &params) == 1, "params")
let needed = amlyric_background_render(background, 8, 4, nil, 0)
precondition(needed == 8 * 4 * 4, "field size")
var field = [UInt8](repeating: 0, count: needed)
precondition(amlyric_background_render(background, 8, 4, &field, field.count) == needed, "field write")
precondition(stride(from: 3, to: field.count, by: 4).allSatisfy { field[$0] == 255 }, "opaque")

let clock = amlyric_clock_new()
let key = Array("track".utf8)
key.withUnsafeBufferPointer {
    amlyric_clock_observe(clock, 1000, 1000, 1, $0.baseAddress, $0.count, 1000)
}
precondition(amlyric_clock_tick(clock, 1000) == 1000, "clock anchor")
precondition(amlyric_clock_tick(clock, 1001) == 2000, "clock tick")

amlyric_clock_free(clock)
amlyric_background_free(background)
amlyric_plan_free(plan)
amlyric_cover_free(cover)
amlyric_lyrics_free(lyrics)

print("ffi smoke ok: \(scene.count) surface(s), mesh \(needed) bytes")
