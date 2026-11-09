import Foundation
import Dispatch
import CoreGraphics
import AppKit
import CoreText
@_exported import AmlyricCore

/// One assertion suite, shared by `swift test` (XCTest, needs full Xcode) and
/// `amlyric selftest` (plain Swift, works with CommandLineTools alone).
public enum Checks {
    public struct Failure: Error, CustomStringConvertible {
        public let message: String
        public var description: String { message }
    }

    public struct Result: Equatable {
        public let name: String
        public let failure: String?
        public var passed: Bool { failure == nil }
    }

    public static func expect(_ condition: @autoclosure () -> Bool, _ message: String) throws {
        if !condition() { throw Failure(message: message) }
    }

    public static func equal<T: Equatable>(_ lhs: T, _ rhs: T, _ message: String) throws {
        if lhs != rhs { throw Failure(message: "\(message): \(lhs) != \(rhs)") }
    }

    public static func close<T: BinaryFloatingPoint>(_ lhs: T, _ rhs: T, _ message: String,
                                                     epsilon: T = 0.001) throws {
        if !(abs(lhs - rhs) <= epsilon) { throw Failure(message: "\(message): \(lhs) != \(rhs)") }
    }

    public static func need<T>(_ value: T?, _ message: String) throws -> T {
        guard let value else { throw Failure(message: message) }
        return value
    }

    public static func runAll() -> [Result] {
        cases.map { item in
            do {
                try item.run()
                return Result(name: item.name, failure: nil)
            } catch {
                return Result(name: item.name, failure: String(describing: error))
            }
        }
    }

    /// The shared core owns TTML, timing, geometry, tones and mesh; those are
    /// Rust tests now. What remains here is the macOS-only boundary: cache
    /// matching, cnID, AppKit rendering and the FFI plan integration.
    private static var cases: [(name: String, run: () throws -> Void)] { [
        ("Client cache shapes and exact identity", cacheShapes),
        ("Client cache strict metadata fallback", cacheMetadata),
        ("Client cache equivalent id falls back to verified metadata", cacheEquivalentID),
        ("Client cache rejects ambiguity and junk", cacheAmbiguity),
        ("MP4 cnID identity", mp4Identifier),
        ("Config load/save", configRoundTrip),
        ("Playback pipeline: source -> cache -> TTML -> state", playbackPipeline),
        ("AppKit text measurement and per-character highlight", textRendering),
        ("CJK keeps the requested weight through the font cascade", fontFallback),
        ("Cover artwork is upright in a flipped view", coverOrientation),
        ("Cover palette keeps the artwork's vertical order", paletteOrientation),
        ("Lyric text is vertically centred", textCentering),
        ("Mesh is dark, textured and shares one field", meshProperties),
        ("Shared mesh is upright in a flipped view", meshOrientation),
        ("Shared plan anchors and fades in all four directions", sharedLayout),
        ("Shared Rust core round trip", CoreFFICheck.run),
    ] }

    // MARK: - Client cache

    private static func tempDirectory(_ name: String) throws -> URL {
        let url = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("amlyric-checks-\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private static func write(_ data: Data, _ name: String, in directory: URL) throws {
        try data.write(to: directory.appendingPathComponent(name))
    }

    private static let songResponse = """
    {"data":[{"id":"1601637543","type":"songs","attributes":{"name":"浓缩蓝鲸","artistName":"裘德","albumName":"最后的水族馆","durationInMillis":276791,"playParams":{"catalogId":"1601637543"}},"relationships":{"syllable-lyrics":{"data":[{"id":"1601637543","type":"syllable-lyrics","attributes":{"playParams":{"catalogId":"1601637543"},"ttmlLocalizations":"<tt><body><p begin=\\"1\\" end=\\"3\\">hello</p></body></tt>"}}]}}}]}
    """

    private static func cacheShapes() throws {
        let directory = try tempDirectory("shapes")
        defer { try? FileManager.default.removeItem(at: directory) }
        try write(Data(songResponse.utf8), "A.json", in: directory)
        let standalone = """
        {"data":[{"id":"99","type":"syllable-lyrics","attributes":{"playParams":{"catalogId":"99"},"ttml":"<tt><body><p begin=\\"1\\" end=\\"2\\">plain</p></body></tt>"}}]}
        """
        try write(Data(standalone.utf8), "B.json", in: directory)
        let cache = ClientCache(root: directory)
        try equal(cache.index(force: true).count, 2, "both response shapes indexed")
        let track = TrackDescriptor(persistentID: "p", name: "浓缩蓝鲸", artist: "裘德",
                                    album: "最后的水族馆", durationMs: 276_791,
                                    catalogID: "1601637543")
        let hit = try need(cache.asset(for: track, force: true), "exact id hit")
        try equal(hit.0.catalogID, "1601637543", "exact catalog id")
        try equal(hit.1, .catalogID, "match kind")
        try expect(hit.0.ttml.contains("hello"), "TTML body")
        try expect(CoreFFI.Lyrics(ttml: hit.0.ttml) != nil, "TTML parses in the shared core")
    }

    private static func cacheMetadata() throws {
        let directory = try tempDirectory("metadata")
        defer { try? FileManager.default.removeItem(at: directory) }
        try write(Data(songResponse.utf8), "A.json", in: directory)
        let cache = ClientCache(root: directory)
        let track = TrackDescriptor(persistentID: "p", name: "浓缩蓝鲸", artist: "裘德",
                                    album: "最后的水族馆", durationMs: 277_200,
                                    catalogID: nil)
        let hit = try need(cache.asset(for: track, force: true), "verified metadata hit")
        try equal(hit.1, .verifiedMetadata, "metadata match kind")
        let wrong = TrackDescriptor(persistentID: "p", name: "别的歌", artist: "裘德",
                                    album: "最后的水族馆", durationMs: 276_791,
                                    catalogID: nil)
        try expect(cache.asset(for: wrong, force: true) == nil, "wrong title is a miss")
    }

    private static func cacheEquivalentID() throws {
        let directory = try tempDirectory("equivalent")
        defer { try? FileManager.default.removeItem(at: directory) }
        try write(Data(songResponse.utf8), "A.json", in: directory)
        let cache = ClientCache(root: directory)
        // The client's `filter[equivalents]` response can carry another id.
        let track = TrackDescriptor(persistentID: "p", name: "浓缩蓝鲸", artist: "裘德",
                                    album: "最后的水族馆", durationMs: 276_791,
                                    catalogID: "999")
        let hit = try need(cache.asset(for: track, force: true), "equivalent id hit")
        try equal(hit.1, .verifiedMetadata, "fallback kind")
        try equal(hit.0.catalogID, "1601637543", "response id preferred")
    }

    private static func cacheAmbiguity() throws {
        let directory = try tempDirectory("ambiguity")
        defer { try? FileManager.default.removeItem(at: directory) }
        let other = songResponse.replacingOccurrences(of: "1601637543", with: "777")
        try write(Data(songResponse.utf8), "A.json", in: directory)
        try write(Data(other.utf8), "B.json", in: directory)
        try write(Data("not json at all".utf8), "C.json", in: directory)
        let cache = ClientCache(root: directory)
        let track = TrackDescriptor(persistentID: "p", name: "浓缩蓝鲸", artist: "裘德",
                                    album: "最后的水族馆", durationMs: 276_791,
                                    catalogID: nil)
        try expect(cache.asset(for: track, force: true) == nil, "ambiguous metadata is a miss")
        try equal(cache.index(force: true).count, 2, "junk file ignored")
    }

    // MARK: - MP4 identity

    private static func atom(_ kind: String, _ payload: Data) -> Data {
        var data = Data()
        var size = UInt32(8 + payload.count).bigEndian
        data.append(Data(bytes: &size, count: 4))
        data.append(Data(kind.utf8))
        data.append(payload)
        return data
    }

    private static func mp4Identifier() throws {
        var value = Data([0, 0, 0, 0x15, 0, 0, 0, 0])
        var id = UInt32(0x5f770ca7).bigEndian
        value.append(Data(bytes: &id, count: 4))
        let ilst = atom("ilst", atom("cnID", atom("data", value)))
        let meta = atom("meta", Data([0, 0, 0, 0]) + ilst)
        let file = atom("ftyp", Data()) + atom("moov", atom("udta", meta))
        let found = try need(TrackIdentifier.catalogID(in: file), "cnID atom")
        try equal(found, String(UInt32(0x5f770ca7)), "exact Adam ID")
        try expect(TrackIdentifier.catalogID(in: atom("ftyp", Data())) == nil, "no atom -> no id")
    }

    // MARK: - Config

    private static func configRoundTrip() throws {
        // Use an isolated file: a self-test must never touch the user's config.
        let directory = try tempDirectory("config")
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("config.json")
        var value = Config.default
        value.anchor = [123, 456]
        value.bubbleWidth = 333
        Config.save(value, url: url)
        let loaded = Config.load(url: url)
        try equal(loaded.anchor, [123, 456], "anchor persists")
        try equal(loaded.bubbleWidth, 333, "width persists")
    }

    // MARK: - Text

    private static func textRendering() throws {
        let content = TextContent(string: "测试 ABC 歌词", size: 29, bold: true,
                                  role: .lead, sungUnits: 3, right: false)
        let natural = TextStyle.attributes(content, with: .white).boundingRect(
            with: NSSize(width: 300, height: CGFloat.greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        try expect(natural.width > 10, "CoreText measured a real width")
        try expect(natural.height >= 29 * 1.1, "natural line height is close to the font size")
        try expect(natural.height <= 29 * 1.45, "no forced line box larger than the contract")

        let attributed = TextStyle.attributed(content, tint: .white)
        try equal(attributed.length, (content.string as NSString).length, "text unchanged")
        let first = attributed.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor
        let lastIndex = attributed.length - 1
        let last = attributed.attribute(.foregroundColor, at: lastIndex, effectiveRange: nil) as? NSColor
        try expect(first != nil && last != nil, "colours assigned")
        try expect(first?.usingColorSpace(.deviceRGB)?.redComponent
                   != last?.usingColorSpace(.deviceRGB)?.redComponent,
                   "sung and unsung text differ")
        // Only colours change between frames; metrics must stay identical.
        let measuredWithHighlight = attributed.boundingRect(
            with: NSSize(width: 300, height: CGFloat.greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        try close(measuredWithHighlight.height, natural.height,
                  "highlight does not reflow text", epsilon: 1)
    }

    /// `systemFont` falls back to PingFang *Regular* for CJK; the explicit
    /// cascade must keep the requested weight and script.
    private static func fontFallback() throws {
        func runs(_ content: TextContent) -> [String] {
            let attributed = TextStyle.attributes(content, with: .white)
            let line = CTLineCreateWithAttributedString(attributed)
            let runs = CTLineGetGlyphRuns(line) as! [CTRun]
            return runs.map { run in
                let attrs = CTRunGetAttributes(run) as NSDictionary
                return CTFontCopyPostScriptName(attrs[kCTFontAttributeName] as! CTFont) as String
            }
        }

        let simplified = TextContent(string: "测试中文", size: 29, bold: true,
                                     role: .lead, right: false)
        try expect(runs(simplified).contains { $0.contains("PingFangSC-Semibold") },
                   "simplified lead keeps semibold: \(runs(simplified))")
        // Han advance is exactly 1.0em, matching IBM Plex SC on Windows, so
        // the same Chinese line wraps at the same place on both platforms.
        let line = CTLineCreateWithAttributedString(
            TextStyle.attributes(simplified, with: .white))
        try close(CTLineGetTypographicBounds(line, nil, nil, nil), 4 * 29,
                  "Han advance is 1.0em", epsilon: 0.01)

        let regular = TextContent(string: "测试中文", size: 18, bold: false,
                                  role: .backing, right: false)
        try expect(runs(regular).contains { $0.contains("PingFangSC-Regular") },
                   "backing keeps the regular face: \(runs(regular))")

        let traditional = TextContent(string: "測試中文", size: 29, bold: true,
                                      role: .lead, right: false, hant: true)
        try expect(runs(traditional).contains { $0.contains("PingFangTC-Semibold") },
                   "traditional text picks the TC face: \(runs(traditional))")

        let latin = TextContent(string: "Hello", size: 29, bold: true,
                                role: .lead, right: false)
        try expect(runs(latin).contains { $0.contains("SF") },
                   "Latin stays on the system face: \(runs(latin))")
    }

    // MARK: - Artwork orientation

    /// Red on top, blue on bottom. Any vertical flip is unambiguous.
    private static func twoColourImage() -> NSImage {
        let image = NSImage(size: NSSize(width: 64, height: 64))
        image.lockFocus()
        NSColor.red.setFill()
        NSRect(x: 0, y: 32, width: 64, height: 32).fill()
        NSColor.blue.setFill()
        NSRect(x: 0, y: 0, width: 64, height: 32).fill()
        image.unlockFocus()
        return image
    }

    private static func twoColourPNG() throws -> Data {
        guard let tiff = twoColourImage().tiffRepresentation,
              let rep = NSBitmapImageRep(data: tiff),
              let png = rep.representation(using: .png, properties: [:]) else {
            throw Failure(message: "cannot build cover fixture")
        }
        return png
    }

    private final class CoverProbeView: NSView {
        override var isFlipped: Bool { true }
        var image: NSImage?
        override func draw(_ rect: NSRect) {
            if let image { CoverRenderer.draw(image, in: bounds) }
        }
    }

    private static func coverOrientation() throws {
        let view = CoverProbeView(frame: NSRect(x: 0, y: 0, width: 64, height: 64))
        view.image = twoColourImage()
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw Failure(message: "no offscreen bitmap")
        }
        view.cacheDisplay(in: view.bounds, to: rep)
        let w = rep.pixelsWide, h = rep.pixelsHigh
        let top = try need(rep.colorAt(x: w / 2, y: h / 6)?.usingColorSpace(.deviceRGB),
                           "top pixel")
        let bottom = try need(rep.colorAt(x: w / 2, y: h * 5 / 6)?.usingColorSpace(.deviceRGB),
                              "bottom pixel")
        try expect(top.redComponent > top.blueComponent, "cover top must stay on top")
        try expect(bottom.blueComponent > bottom.redComponent, "cover bottom must stay at bottom")
    }

    private static func paletteOrientation() throws {
        // Red above blue; the decoder and the shared palette must agree.
        var rgba = [UInt8](repeating: 255, count: 64 * 64 * 4)
        for y in 0..<64 {
            for x in 0..<64 {
                let offset = (y * 64 + x) * 4
                let top = y < 32
                rgba[offset] = top ? 255 : 0
                rgba[offset + 1] = 0
                rgba[offset + 2] = top ? 0 : 255
                rgba[offset + 3] = 255
            }
        }
        let cover = try need(CoreFFI.Cover(rgba: rgba), "cover")
        let colours = cover.palette.map { RGB($0) }
        try expect(colours[0].r > colours[0].b, "upper-left quadrant keeps the warm half")
        try expect(colours[1].r > colours[1].b, "upper-right quadrant keeps the warm half")
        try expect(colours[2].b > colours[2].r, "lower-left quadrant keeps the cool half")
        try expect(colours[3].b > colours[3].r, "lower-right quadrant keeps the cool half")
        // A 64x64 PNG round trip must produce the same orientation.
        let decoded = CoverImage.decode(try twoColourPNG())
        try expect(decoded.palette[0].r > decoded.palette[0].b, "decoded upper half is warm")
        try expect(decoded.palette[2].b > decoded.palette[2].r, "decoded lower half is cool")
    }

    // MARK: - Offscreen pixel checks for the bubble surface

    private static func whiteInkRange(_ rep: NSBitmapImageRep) -> (CGFloat, CGFloat)? {
        var minY = Int.max, maxY = -1
        for py in 0..<rep.pixelsHigh {
            for px in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB),
                      c.redComponent > 0.5, c.greenComponent > 0.5, c.blueComponent > 0.5
                else { continue }
                minY = min(minY, py)
                maxY = max(maxY, py)
                break
            }
        }
        guard maxY >= minY else { return nil }
        let scale = CGFloat(rep.pixelsHigh) / 64
        return (CGFloat(minY) / scale, CGFloat(maxY) / scale)
    }

    private final class TextProbeView: NSView {
        override var isFlipped: Bool { true }
        override func draw(_ rect: NSRect) {
            NSColor(calibratedRed: 0.08, green: 0.09, blue: 0.10, alpha: 1).setFill()
            bounds.fill()
            let content = TextContent(string: "沿着灯火穿过这座城市 ABC", size: 29,
                                      bold: true, role: .lead, sungUnits: 0, right: false)
            TextRenderer.draw(content, tint: .white, in: bounds)
        }
    }

    private static func textCentering() throws {
        let view = TextProbeView(frame: NSRect(x: 0, y: 0, width: 400, height: 64))
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw Failure(message: "no offscreen bitmap")
        }
        view.cacheDisplay(in: view.bounds, to: rep)
        let (top, bottom) = try need(whiteInkRange(rep), "no visible glyphs")
        let centre = (top + bottom) / 2
        try expect(abs(centre - 32) <= 2,
                   "glyph ink centre \(centre) must sit at the bubble centre 32")
    }

    // MARK: - Shared mesh

    private static func meshProperties() throws {
        let cover = CGRect(x: 100, y: 200, width: 64, height: 64)
        let field = MeshRenderer.fieldRect(cover: cover)
        try equal(field.width, MeshRenderer.fieldWidth, "shared field width")
        try equal(field.height, MeshRenderer.fieldHeight, "shared field height")
        try close(field.midX, cover.minX, "field centred on the cover anchor x", epsilon: 0.01)
        try close(field.midY, cover.minY, "field centred on the cover anchor y", epsilon: 0.01)

        let background = try need(CoreFFI.Background(), "background")
        var now = nowSeconds()
        for _ in 0..<40 {
            now += 0.05
            background.advance(now: now, palette: RGB.neutralPalette.map(\.floats),
                               level: 0.45, bands: nil, playing: true)
        }
        let data = try need(background.mesh(width: 64, height: 24), "mesh bytes")
        try equal(data.count, 64 * 24 * 4, "mesh dimensions")
        let image = try need(MeshRenderer.image(data, width: 64, height: 24), "mesh image")
        let rep = NSBitmapImageRep(cgImage: image)
        var low: CGFloat = 1, high: CGFloat = 0
        for y in 0..<rep.pixelsHigh {
            for x in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { continue }
                let luma = 0.2126 * c.redComponent + 0.7152 * c.greenComponent + 0.0722 * c.blueComponent
                low = min(low, luma)
                high = max(high, luma)
                try expect(luma <= 0.31, "mesh must stay in the dark text-contrast band")
            }
        }
        try expect(high - low > 0.01, "mesh must be a smooth gradient, not a flat fill")
    }

    private static func twoColourCGImage() throws -> CGImage {
        var pixels = [UInt8](repeating: 0, count: 64 * 64 * 4)
        guard let ctx = pixels.withUnsafeMutableBytes({ raw -> CGContext? in
            CGContext(data: raw.baseAddress, width: 64, height: 64,
                      bitsPerComponent: 8, bytesPerRow: 64 * 4,
                      space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }) else {
            throw Failure(message: "cannot build mesh fixture")
        }
        // CGBitmapContext row 0 is the top row (y-up geometry): y=32..64 is
        // the upper half of the resulting CGImage.
        ctx.setFillColor(NSColor.red.cgColor)
        ctx.fill(CGRect(x: 0, y: 32, width: 64, height: 32))
        ctx.setFillColor(NSColor.blue.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: 64, height: 32))
        guard let result = ctx.makeImage() else { throw Failure(message: "no mesh image") }
        return result
    }

    private final class MeshProbeView: NSView {
        override var isFlipped: Bool { true }
        var image: CGImage?
        var rect: CGRect = .zero
        var field: CGRect = .zero
        override func draw(_ rect: NSRect) {
            guard let ctx = NSGraphicsContext.current?.cgContext, let image else { return }
            MeshRenderer.draw(image, rect: self.rect, mesh: 1, role: .lead,
                              tint: .white, field: field, bounds: bounds, context: ctx)
        }
    }

    private static func meshOrientation() throws {
        let rect = CGRect(x: 0, y: 0, width: 400, height: 64)
        let view = MeshProbeView(frame: NSRect(x: 0, y: 0, width: rect.width, height: rect.height))
        view.image = try twoColourCGImage()
        view.rect = rect
        view.field = rect // the field coincides exactly with this bubble
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw Failure(message: "no offscreen bitmap")
        }
        view.cacheDisplay(in: view.bounds, to: rep)
        func isRed(_ x: Int, _ y: Int) throws -> Bool {
            let c = try need(rep.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB), "pixel")
            return c.redComponent > c.blueComponent
        }
        let w = rep.pixelsWide, h = rep.pixelsHigh
        let topIsRed = try isRed(w / 2, h / 6)
        let bottomIsRed = try isRed(w / 2, h * 5 / 6)
        try expect(topIsRed, "mesh top row must stay on top")
        try expect(!bottomIsRed, "mesh bottom row must stay at bottom")
    }

    // MARK: - Shared plan through the FFI

    private static func sharedLayout() throws {
        let xml = #"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="7">主唱<span ttm:role="x-bg" begin="2" end="9">伴唱</span></p></body></tt>"#
        let lyrics = try need(CoreFFI.Lyrics(ttml: xml), "parse")
        let measurer = FixedTextMeasurer()
        for right in [false, true] {
            for bottom in [false, true] {
                let plan = try need(CoreFFI.Plan(lyrics: lyrics, width: 400,
                                                 right: right, cover: nil), "plan")
                let placement = Placement(
                    anchor: CGPoint(x: right ? 800 : 40, y: bottom ? 600 : 100),
                    direction: Direction(right: right, bottom: bottom))
                let scene = plan.update(ms: 500, now: 1000, placement: placement,
                                        reduced: true, measurer: measurer)
                try equal(scene.cover.width, Layout.COVER, "cover width")
                let lead = try need(scene.surfaces.first { $0.role == .lead }, "lead")
                if bottom {
                    try close(lead.rect.minY, scene.cover.minY, "top edge meets the cover")
                } else {
                    try close(lead.rect.maxY, scene.cover.maxY, "bottom edge meets the cover")
                }
                if right {
                    try close(lead.rect.maxX, scene.cover.minX - Layout.HORIZONTAL, "right edge")
                } else {
                    try close(lead.rect.minX, scene.cover.maxX + Layout.HORIZONTAL, "left edge")
                }
            }
        }

        let single = try need(
            CoreFFI.Lyrics(ttml: #"<tt><body><p begin="0" end="4">abc</p></body></tt>"#),
            "single fixture")
        let plan = try need(CoreFFI.Plan(lyrics: single, width: 400, right: false, cover: nil),
                            "single plan")
        let place = Placement(anchor: CGPoint(x: 40, y: 100),
                              direction: Direction(right: false, bottom: true))
        _ = plan.update(ms: 3990, now: 1000, placement: place, reduced: true, measurer: measurer)
        var scene = plan.update(ms: 4000, now: 1000.01, placement: place,
                                reduced: false, measurer: measurer)
        try equal(scene.surfaces.count, 1, "holding")
        try equal(scene.surfaces[0].opacity, 1, "full opacity during the hold")
        scene = plan.update(ms: 4300, now: 1000.30, placement: place,
                            reduced: false, measurer: measurer)
        try expect(scene.surfaces[0].opacity < 1 && scene.surfaces[0].opacity > 0, "fading")
        scene = plan.update(ms: 4430, now: 1000.43, placement: place,
                            reduced: false, measurer: measurer)
        try expect(scene.surfaces.isEmpty, "released after the fade")
    }

    // MARK: - End-to-end pipeline (no windows, no Music.app)

    private final class FakeSource: MusicSource {
        let artwork = Data([0xff, 0xd8, 0xff, 0xd9])
        func isRunning() -> Bool { true }
        func fastSample() throws -> FastSample {
            FastSample(positionSeconds: 3.5, state: .playing, persistentID: "fake",
                       sampledAt: nowSeconds())
        }
        func trackInfo(persistentID: String) throws -> TrackInfo {
            let descriptor = TrackDescriptor(persistentID: persistentID, name: "浓缩蓝鲸",
                                             artist: "裘德", album: "最后的水族馆",
                                             durationMs: 276_791, catalogID: nil)
            return TrackInfo(persistentID: persistentID, name: descriptor.name,
                             artist: descriptor.artist, album: descriptor.album,
                             durationSeconds: 276.791, fileURL: nil,
                             artworkData: artwork, descriptor: descriptor)
        }
        func artworkData() -> Data? { artwork }
    }

    private static func playbackPipeline() throws {
        let directory = try tempDirectory("pipeline")
        defer { try? FileManager.default.removeItem(at: directory) }
        try write(Data(songResponse.utf8), "A.json", in: directory)
        let controller = PlaybackController(source: FakeSource(),
                                            cache: ClientCache(root: directory),
                                            deliverOnMain: false)
        let lock = NSLock()
        var published: PlaybackViewState?
        let ready = DispatchSemaphore(value: 0)
        controller.onState = { state in
            if case .ready = state.phase {
                lock.lock()
                if published == nil { published = state }
                lock.unlock()
                ready.signal()
            }
        }
        controller.start()
        let outcome = ready.wait(timeout: .now() + 5)
        controller.stop()
        try equal(outcome, .success, "pipeline publishes ready within 5s")
        lock.lock()
        let state = published
        lock.unlock()
        let value = try need(state, "published state")
        try equal(value.lyricMatch, .verifiedMetadata, "strict metadata match")
        try equal(value.resolvedCatalogID, "1601637543", "asset id resolved")
        try expect(value.track?.artworkData != nil, "artwork carried through")
        try equal(value.lyrics?.lineCount, 1, "parsed lyric document")
        try equal(value.sample?.state, .playing, "playback state published")
    }
}
