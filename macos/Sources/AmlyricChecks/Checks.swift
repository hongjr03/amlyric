import Foundation
import Dispatch
import CoreAudio
import CoreGraphics
import AppKit
@_exported import AmlyricCore

/// One assertion suite, shared by `swift test` and `amlyric selftest`.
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

    private static var cases: [(name: String, run: () throws -> Void)] { [
        ("Config load/save", configRoundTrip),
        ("Full-screen detection", fullScreenDetection),
        ("Window frames snap to points", placementIsSnapped),
        ("Spectrum maps bands, flux and kick", spectrumBands),
        ("Audio tap decodes interleaved and planar buffers", tapBufferShapes),
        ("Client cache resolves catalog lyrics", cacheShapes),
        ("MP4 cnID atom resolves catalog ID", mp4Identifier),
        ("CoreText measures and computes sung wipe", textRenderingAndWipe),
        ("Aurora field covers bubbles and stays upright", fieldTextureCoversAndOrients),
        ("Playback pipeline publishes ready state", playbackPipeline),
        ("Shared Rust core round trip", CoreFFICheck.run),
    ] }

    private static func tempDirectory(_ name: String) throws -> URL {
        let url = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("amlyric-checks-\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private static let songResponse = """
    {"data":[{"id":"1601637543","type":"songs","attributes":{"name":"浓缩蓝鲸","artistName":"裘德","albumName":"最后的水族馆","durationInMillis":276791,"playParams":{"catalogId":"1601637543"}},"relationships":{"syllable-lyrics":{"data":[{"id":"1601637543","type":"syllable-lyrics","attributes":{"playParams":{"catalogId":"1601637543"},"ttmlLocalizations":"<tt><body><p begin=\\"1\\" end=\\"3\\">hello</p></body></tt>"}}]}}}]}
    """

    private static func configRoundTrip() throws {
        let directory = try tempDirectory("config")
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("config.json")
        var value = Config.default
        value.anchor = [123, 456]
        value.bubbleWidth = 333
        value.hideInFullScreen = false
        value.uiScale = 1.25
        value.docked = .left
        Config.save(value, url: url)
        var loaded = Config.load(url: url)
        try equal(loaded.anchor, [123, 456], "anchor persists")
        try equal(loaded.bubbleWidth, 333, "width persists")
        try equal(loaded.hidesInFullScreen, false, "full-screen flag persists")
        try equal(loaded.effectiveUIScale, 1.25, "uiScale persists")
        try equal(loaded.docked, .left, "docked persists")
        try Data(#"{"anchor":[10,20],"bubbleWidth":400}"#.utf8).write(to: url)
        loaded = Config.load(url: url)
        try equal(loaded.hidesInFullScreen, true, "legacy config defaults full-screen hide on")
        try equal(loaded.effectiveUIScale, 1.0, "legacy config defaults uiScale to 1.0")
        try equal(loaded.docked, nil, "legacy config defaults docked to nil")
    }

    private static func fullScreenDetection() throws {
        let main = 1000.0 as CGFloat
        let screen = FullScreen.cgRect(CGRect(x: 0, y: 0, width: 1470, height: 956), mainHeight: main)
        let visible = FullScreen.cgRect(CGRect(x: 0, y: 52, width: 1470, height: 871), mainHeight: main)
        try expect(FullScreen.covers(screen, screen: screen), "full-screen window covers screen")
        try expect(!FullScreen.covers(visible, screen: screen), "maximised window leaves menu gap")
        try expect(!FullScreen.covers(.zero, screen: screen), "empty window never counts")
    }

    private static func placementIsSnapped() throws {
        let eased = CGRect(x: 991.4, y: 719.4, width: 383.0, height: 64.0)
        let snapped = PlacementSnap.rect(eased)
        try equal(snapped, CGRect(x: 991, y: 719, width: 383, height: 64), "snaps to whole points")
        try equal(PlacementSnap.rect(eased.offsetBy(dx: 0.05, dy: -0.05)), snapped,
                  "sub-point drift holds still")
    }

    private static func spectrumBands() throws {
        let spectrum = try need(CoreFFI.Spectrum(sampleRate: 48_000), "spectrum")
        for index in 0..<(4096 * 3) {
            let value = Float(0.5 * sin(2 * Double.pi * 750 * Double(index) / 48_000))
            spectrum.push(left: value, right: value)
        }
        var visual = spectrum.visual
        try equal(visual.count, 3, "three bands")
        try expect(visual[1] > 0.5, "750 Hz tone lands in middle band: \(visual)")
        try expect(visual[0] == 0 && visual[2] == 0, "quiet outer bands: \(visual)")
        try equal(spectrum.frame.count, CoreFFI.audioFloats, "5-float packed frame")
        try expect(spectrum.flux < 0.05 && spectrum.kick < 0.05, "steady mid tone has low flux/kick")
        spectrum.clear()
        visual = spectrum.visual
        try expect(visual.allSatisfy { $0 == 0 }, "clear zeroes bands")
    }

    private static func tapBufferShapes() throws {
        let interleaved: [Float] = [0.5, -0.5, 0.25, -0.25]
        let list = AudioBufferList.allocate(maximumBuffers: 1)
        defer { free(list.unsafeMutablePointer) }
        interleaved.withUnsafeBytes { raw in
            list[0] = AudioBuffer(mNumberChannels: 2, mDataByteSize: UInt32(raw.count),
                                  mData: UnsafeMutableRawPointer(mutating: raw.baseAddress))
        }
        let flat = MusicAudioTap.frames(from: UnsafePointer(list.unsafeMutablePointer),
                                        channels: 2, interleaved: true)
        try equal(flat.samples.count, 4, "interleaved stereo count")
        try close(Double(flat.peak), 0.5, "interleaved peak")

        let left: [Float] = [0.75, 0.5]
        let right: [Float] = [-0.25, 0.0]
        let planar = AudioBufferList.allocate(maximumBuffers: 2)
        defer { free(planar.unsafeMutablePointer) }
        left.withUnsafeBytes { raw in
            planar[0] = AudioBuffer(mNumberChannels: 1, mDataByteSize: UInt32(raw.count),
                                    mData: UnsafeMutableRawPointer(mutating: raw.baseAddress))
        }
        right.withUnsafeBytes { raw in
            planar[1] = AudioBuffer(mNumberChannels: 1, mDataByteSize: UInt32(raw.count),
                                    mData: UnsafeMutableRawPointer(mutating: raw.baseAddress))
        }
        let split = MusicAudioTap.frames(from: UnsafePointer(planar.unsafeMutablePointer),
                                         channels: 2, interleaved: false)
        try equal(split.samples, [0.75, -0.25, 0.5, 0.0], "planar interleaved output")
        try close(Double(split.peak), 0.75, "planar peak")
    }

    private static func cacheShapes() throws {
        let directory = try tempDirectory("shapes")
        defer { try? FileManager.default.removeItem(at: directory) }
        try Data(songResponse.utf8).write(to: directory.appendingPathComponent("A.json"))
        let cache = ClientCache(root: directory)
        let track = TrackDescriptor(persistentID: "p", name: "浓缩蓝鲸", artist: "裘德",
                                    album: "最后的水族馆", durationMs: 276_791, catalogID: "1601637543")
        let hit = try need(cache.asset(for: track, force: true), "exact catalog hit")
        try equal(hit.0.catalogID, "1601637543", "catalog id")
        try equal(hit.1, .catalogID, "match kind")
        try expect(CoreFFI.Lyrics(ttml: hit.0.ttml) != nil, "TTML parses in core")
    }

    private static func mp4Identifier() throws {
        func atom(_ kind: String, _ payload: Data) -> Data {
            var data = Data()
            var size = UInt32(8 + payload.count).bigEndian
            data.append(Data(bytes: &size, count: 4))
            data.append(Data(kind.utf8))
            data.append(payload)
            return data
        }
        var value = Data([0, 0, 0, 0x15, 0, 0, 0, 0])
        var id = UInt32(0x5f770ca7).bigEndian
        value.append(Data(bytes: &id, count: 4))
        let file = atom("ftyp", Data()) + atom("moov", atom("udta", atom("meta",
            Data([0, 0, 0, 0]) + atom("ilst", atom("cnID", atom("data", value))))))
        try equal(TrackIdentifier.catalogID(in: file), String(UInt32(0x5f770ca7)), "cnID extract")
        try expect(TrackIdentifier.catalogID(in: atom("ftyp", Data())) == nil, "missing cnID is nil")
    }

    private static func textRenderingAndWipe() throws {
        let content = TextContent(string: "沿着灯火慢慢走向远方", size: 29, bold: true,
                                  role: .lead, sungUnits: 3.5, right: false)
        let rect = TextStyle.attributes(content, with: .white).boundingRect(
            with: NSSize(width: 300, height: CGFloat.greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        try expect(rect.width > 20 && rect.height >= 29 * 1.1 && rect.height <= 29 * 1.45,
                   "CoreText measures realistic line box")
        let bounds = CGRect(x: 0, y: 0, width: 400, height: 64)
        try equal(TextRenderer.highlightRects(
            TextContent(string: content.string, size: 29, bold: true, role: .lead,
                        sungUnits: 0, right: false), in: bounds).count, 0, "0 sung -> no wipe")
        try equal(TextRenderer.highlightRects(
            TextContent(string: content.string, size: 29, bold: true, role: .translation,
                        sungUnits: 4, right: false), in: bounds).count, 0, "translation never wiped")
        try equal(TextRenderer.highlightRects(content, in: bounds).count, 1, "active single-line wipe")
    }

    private final class FieldProbeView: NSView {
        override var isFlipped: Bool { true }
        var image: CGImage?
        var rect: CGRect = .zero
        var field: CGRect = .zero
        override func draw(_ dirtyRect: NSRect) {
            NSColor(calibratedRed: 0.97, green: 0.97, blue: 0.97, alpha: 1).setFill()
            bounds.fill()
            guard let ctx = NSGraphicsContext.current?.cgContext, let image else { return }
            MeshRenderer.paint(fieldImage: image, rect: rect, mesh: 1, field: field,
                               role: .lead, tint: RGB(0.92, 0.62, 0.78),
                               bounds: bounds, context: ctx)
        }
    }

    private static func fieldTextureCoversAndOrients() throws {
        let cover = CGRect(x: 874, y: 541, width: Layout.COVER, height: Layout.COVER)
        let field = MeshRenderer.fieldRect(cover: cover)
        let bubble = CGRect(x: 938, y: 541, width: 383, height: 98)
        for mesh in [CGFloat(0.8), 1.0, 1.4] {
            let target = MeshRenderer.textureRect(rect: bubble, mesh: mesh, field: field)
            try expect(target.minX <= bubble.minX + 0.5 && target.maxX >= bubble.maxX - 0.5
                       && target.minY <= bubble.minY + 0.5 && target.maxY >= bubble.maxY - 0.5,
                       "sampled aurora field covers bubble for mesh \(mesh)")
        }

        // Red above blue image must stay upright in a flipped BubbleView and stay opaque.
        var pixels = [UInt8](repeating: 0, count: 64 * 64 * 4)
        let ctx = try need(pixels.withUnsafeMutableBytes { raw -> CGContext? in
            CGContext(data: raw.baseAddress, width: 64, height: 64, bitsPerComponent: 8,
                      bytesPerRow: 64 * 4, space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }, "bitmap context")
        ctx.setFillColor(NSColor.red.cgColor)
        ctx.fill(CGRect(x: 0, y: 32, width: 64, height: 32))
        ctx.setFillColor(NSColor.blue.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: 64, height: 32))
        let image = try need(ctx.makeImage(), "fixture image")

        let probe = FieldProbeView(frame: NSRect(x: 0, y: 0, width: 400, height: 64))
        probe.image = image
        probe.rect = CGRect(x: 0, y: 0, width: 400, height: 64)
        probe.field = probe.rect
        let rep = try need(probe.bitmapImageRepForCachingDisplay(in: probe.bounds), "bitmap rep")
        probe.cacheDisplay(in: probe.bounds, to: rep)
        let top = try need(rep.colorAt(x: rep.pixelsWide / 2, y: rep.pixelsHigh / 6)?
            .usingColorSpace(.deviceRGB), "top pixel")
        let bottom = try need(rep.colorAt(x: rep.pixelsWide / 2, y: rep.pixelsHigh * 5 / 6)?
            .usingColorSpace(.deviceRGB), "bottom pixel")
        try expect(top.redComponent > top.blueComponent, "field top row stays on top")
        try expect(bottom.blueComponent > bottom.redComponent, "field bottom row stays at bottom")
    }

    private final class FakeSource: MusicSource {
        let artwork = Data([0xff, 0xd8, 0xff, 0xd9])
        func isRunning() -> Bool { true }
        func fastSample() throws -> FastSample {
            FastSample(positionSeconds: 3.5, state: .playing, persistentID: "fake",
                       sampledAt: nowSeconds())
        }
        func trackInfo(persistentID: String) throws -> TrackInfo {
            let d = TrackDescriptor(persistentID: persistentID, name: "浓缩蓝鲸", artist: "裘德",
                                    album: "最后的水族馆", durationMs: 276_791, catalogID: nil)
            return TrackInfo(persistentID: persistentID, name: d.name, artist: d.artist,
                             album: d.album, durationSeconds: 276.791, fileURL: nil,
                             artworkData: artwork, descriptor: d)
        }
        func artworkData() -> Data? { artwork }
    }

    private static func playbackPipeline() throws {
        let directory = try tempDirectory("pipeline")
        defer { try? FileManager.default.removeItem(at: directory) }
        try Data(songResponse.utf8).write(to: directory.appendingPathComponent("A.json"))
        let controller = PlaybackController(source: FakeSource(),
                                            cache: ClientCache(root: directory),
                                            deliverOnMain: false)
        var published: PlaybackViewState?
        let ready = DispatchSemaphore(value: 0)
        controller.onState = { state in
            if case .ready = state.phase, published == nil {
                published = state
                ready.signal()
            }
        }
        controller.start()
        let outcome = ready.wait(timeout: .now() + 5)
        controller.stop()
        try equal(outcome, .success, "pipeline publishes ready within 5s")
        let value = try need(published, "published state")
        try equal(value.lyricMatch, .verifiedMetadata, "verified metadata match")
        try equal(value.resolvedCatalogID, "1601637543", "resolved asset id")
        try equal(value.lyrics?.lineCount, 1, "parsed lyric document")
    }
}
