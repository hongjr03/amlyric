import Foundation
import Dispatch
import CoreAudio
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
        ("Client cache tolerates an album edition suffix", cacheAlbumEdition),
        ("Client cache rejects ambiguity and junk", cacheAmbiguity),
        ("MP4 cnID identity", mp4Identifier),
        ("Config load/save", configRoundTrip),
        ("A full-screen app is told from a maximised window", fullScreenDetection),
        ("Window frames are snapped to whole points", placementIsSnapped),
        ("Spectrum maps samples to three bands", spectrumBands),
        ("Tap buffers are read as interleaved or planar", tapBufferShapes),
        ("Playback pipeline: source -> cache -> TTML -> state", playbackPipeline),
        ("AppKit text measurement and flat highlight colour", textRendering),
        ("Sung wipe covers the timed prefix and stops inside the active character", textWipe),
        ("CJK keeps the requested weight through the font cascade", fontFallback),
        ("Cover artwork is upright in a flipped view", coverOrientation),
        ("Cover palette keeps the artwork's vertical order", paletteOrientation),
        ("Lyric text is vertically centred", textCentering),
        ("Every wrapped row of a three-line lyric is drawn", wrappedRowsAreDrawn),
        ("The measurer and the renderer agree on the wrap", measurerAgreesWithRenderer),
        ("A stale text position does not shift the wipe", staleTextPositionDoesNotShiftTheWipe),
        ("The sung wipe lands on the text it highlights", wipeLandsOnTheText),
        ("The bubble surface stays opaque under a tint", bubbleSurfaceIsOpaque),
        ("The sampled field covers the whole bubble", fieldTextureCoversTheBubble),
        ("A settled bubble holds its text still", settledBubblesHoldStill),
        ("Dragging is absolute and does not drift", dragFollowsThePointer),
        ("Overlapping lyric lines keep separate slots", stackedLinesKeepTheirSlots),
        ("Mesh is dark, textured and shares one field", meshProperties),
        ("Shared mesh is upright in a flipped view", meshOrientation),
        ("Shared plan anchors and fades in all four directions", sharedLayout),
        ("Shared Rust core round trip", CoreFFICheck.run),
    ] }

    // MARK: - Audio

    /// The FFT is the shared core's, so the Swift side only has to hand it
    /// samples and read three bands back.
    private static func spectrumBands() throws {
        let spectrum = try need(CoreFFI.Spectrum(sampleRate: 48_000), "spectrum")
        for index in 0..<(4096 * 3) {
            let value = Float(0.5 * sin(2 * Double.pi * 750 * Double(index) / 48_000))
            spectrum.push(left: value, right: value)
        }
        var visual = spectrum.visual
        try equal(visual.count, 3, "three bands")
        try expect(visual[1] > 0.5, "the tone lands in the middle band: \(visual)")
        try expect(visual[0] == 0 && visual[2] == 0, "other bands stay quiet: \(visual)")
        // A centred tone has no width and a steady tone is not an onset.
        let width = spectrum.width
        try equal(width.count, 3, "three width shares")
        try expect(width.allSatisfy { $0 < 0.01 }, "a centred tone is narrow: \(width)")
        try expect(spectrum.frame.count == CoreFFI.audioFloats, "packed audio frame")
        try expect(spectrum.frame[6] < 0.05, "a steady tone has no flux: \(spectrum.frame[6])")
        try expect(spectrum.confidence < 0.05, "a steady tone has no beat")
        spectrum.clear()
        visual = spectrum.visual
        try expect(visual == [0, 0, 0], "clearing returns silence, not a held value")
        try expect(spectrum.width == [0, 0, 0] && spectrum.confidence == 0,
                   "clearing drops width and beat confidence too")
    }

    /// The HAL hands over interleaved or planar float32; a tap must read both.
    private static func tapBufferShapes() throws {
        let interleaved: [Float] = [0.5, -0.5, 0.25, -0.25, 0.125, -0.125]
        let list = AudioBufferList.allocate(maximumBuffers: 1)
        defer { free(list.unsafeMutablePointer) }
        interleaved.withUnsafeBytes { raw in
            list[0] = AudioBuffer(mNumberChannels: 2,
                                  mDataByteSize: UInt32(raw.count),
                                  mData: UnsafeMutableRawPointer(mutating: raw.baseAddress))
        }
        let flat = MusicAudioTap.frames(
            from: UnsafePointer(list.unsafeMutablePointer), channels: 2, interleaved: true)
        try equal(flat.samples.count, 6, "interleaved stereo stays stereo")
        try close(Double(flat.peak), 0.5, "peak of the interleaved block", epsilon: 0.001)

        let left: [Float] = [0.75, 0.5]
        let right: [Float] = [-0.25, 0.0]
        let planar = AudioBufferList.allocate(maximumBuffers: 2)
        defer { free(planar.unsafeMutablePointer) }
        left.withUnsafeBytes { raw in
            planar[0] = AudioBuffer(mNumberChannels: 1,
                                    mDataByteSize: UInt32(raw.count),
                                    mData: UnsafeMutableRawPointer(mutating: raw.baseAddress))
        }
        right.withUnsafeBytes { raw in
            planar[1] = AudioBuffer(mNumberChannels: 1,
                                    mDataByteSize: UInt32(raw.count),
                                    mData: UnsafeMutableRawPointer(mutating: raw.baseAddress))
        }
        let split = MusicAudioTap.frames(
            from: UnsafePointer(planar.unsafeMutablePointer), channels: 2, interleaved: false)
        try equal(split.samples.count, 4, "planar stereo is interleaved up")
        try equal(split.samples[0], 0.75, "left frame")
        try equal(split.samples[1], -0.25, "right frame")
        try close(Double(split.peak), 0.75, "peak of the planar block", epsilon: 0.001)
    }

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

    /// The real-world case this exists for: the library file says the album is
    /// "马拉美的星期二", the cached lyric asset for the same song says
    /// "马拉美的星期二 (Deluxe Edition)", and the file's own `cnID` is not the
    /// id the lyric asset carries. Only the edition suffix may be dropped.
    private static func cacheAlbumEdition() throws {
        let directory = try tempDirectory("edition")
        defer { try? FileManager.default.removeItem(at: directory) }
        let deluxe = """
        {"data":[{"id":"1684468961","type":"songs","attributes":{"name":"(......催眠大师) [feat. Maîtrise Saint-Marc - Les Choristes]","artistName":"吴青峰","albumName":"马拉美的星期二 (Deluxe Edition)","durationInMillis":164233,"trackNumber":3,"playParams":{"catalogId":"1684468961"}},"relationships":{"syllable-lyrics":{"data":[{"id":"1684468961","type":"syllable-lyrics","attributes":{"ttmlLocalizations":"<tt><body><p begin=\\"1\\" end=\\"3\\">hello</p></body></tt>"}}]}}}]}
        """
        try write(Data(deluxe.utf8), "A.json", in: directory)
        let cache = ClientCache(root: directory)
        let track = TrackDescriptor(
            persistentID: "p", name: "(......催眠大师) [feat. Maîtrise Saint-Marc - Les Choristes]",
            artist: "吴青峰", album: "马拉美的星期二", durationMs: 164_232,
            catalogID: "1646586423", trackNumber: 3)
        let hit = try need(cache.asset(for: track, force: true), "edition suffix tolerated")
        try equal(hit.1, .verifiedMetadata, "not an exact-id hit")
        try equal(hit.0.catalogID, "1684468961", "the cached asset's own id")
        // The same album under its plain name still matches without the suffix.
        let plain = TrackDescriptor(
            persistentID: "p", name: track.name, artist: "吴青峰",
            album: "马拉美的星期二 (Deluxe Edition)", durationMs: 164_232,
            catalogID: nil, trackNumber: 3)
        try need(cache.asset(for: plain, force: true), "both directions of the suffix")
        // Two editions of the same song: the track number breaks the tie, and
        // without a number the same ambiguity stays a miss.
        let twin = deluxe
            .replacingOccurrences(of: "1684468961", with: "1684468962")
            .replacingOccurrences(of: "\"trackNumber\":3", with: "\"trackNumber\":7")
        try write(Data(twin.utf8), "B.json", in: directory)
        let numbered = TrackDescriptor(
            persistentID: "p", name: track.name, artist: "吴青峰", album: "马拉美的星期二",
            durationMs: 164_232, catalogID: nil, trackNumber: 3)
        try equal(try need(cache.asset(for: numbered, force: true), "tie-break").0.catalogID,
                  "1684468961", "the track number picks the right edition")
        let unnumbered = TrackDescriptor(
            persistentID: "p", name: track.name, artist: "吴青峰", album: "马拉美的星期二",
            durationMs: 164_232, catalogID: nil)
        try expect(cache.asset(for: unnumbered, force: true) == nil,
                   "without a track number the two editions stay ambiguous")
        try? FileManager.default.removeItem(at: directory.appendingPathComponent("B.json"))
        // Decomposed metadata spells the same name and must match as well.
        let decomposed = "(......催眠大师) [feat. Mai\u{0302}trise Saint-Marc - Les Choristes]"
        let accented = TrackDescriptor(
            persistentID: "p", name: decomposed, artist: "吴青峰", album: "马拉美的星期二",
            durationMs: 164_232, catalogID: nil)
        try need(cache.asset(for: accented, force: true), "NFC comparison")
        // A genuinely different album is not fuzzy-matched.
        let wrongAlbum = TrackDescriptor(
            persistentID: "p", name: track.name, artist: "吴青峰", album: "完全不同的一张",
            durationMs: 164_232, catalogID: nil)
        try expect(cache.asset(for: wrongAlbum, force: true) == nil,
                   "different album stays a miss")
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

    /// A frame that only drifts by a fraction of a point must snap to *one*
    /// rect: AppKit rounds window edges itself, so a target that keeps being
    /// re-set at a fraction near .5 makes the bubble buzz by a point.
    private static func placementIsSnapped() throws {
        let eased = CGRect(x: 991.4, y: 719.4, width: 383.0, height: 64.0)
        let snapped = PlacementSnap.rect(eased)
        try equal(snapped, CGRect(x: 991, y: 719, width: 383, height: 64),
                  "a frame snaps to whole points")
        try equal(PlacementSnap.rect(eased), snapped, "snapping is idempotent")
        // The easing only moves a few thousandths of a point per frame; that
        // must not produce a second rect.
        for drift in [-0.05, -0.01, 0.0, 0.01, 0.05] {
            let nudged = eased.offsetBy(dx: CGFloat(drift), dy: CGFloat(drift))
            try equal(PlacementSnap.rect(nudged), snapped,
                      "sub-point drift snaps to the same frame")
        }
        // Whole-point steps still move.
        let stepped = eased.offsetBy(dx: 1, dy: 0)
        try equal(PlacementSnap.rect(stepped).minX - snapped.minX, 1, "a whole point moves")
    }

    /// A game covers the screen frame, menu bar included; a zoomed (maximised)
    /// window stops at the visible frame and must not hide the overlay.
    private static func fullScreenDetection() throws {
        let main = 1000.0 as CGFloat
        let screen = FullScreen.cgRect(CGRect(x: 0, y: 0, width: 1470, height: 956),
                                      mainHeight: main)
        let visible = FullScreen.cgRect(CGRect(x: 0, y: 52, width: 1470, height: 871),
                                        mainHeight: main)
        try expect(FullScreen.covers(screen, screen: screen), "a full-screen window covers it")
        try expect(!FullScreen.covers(visible, screen: screen),
                   "a maximised window does not")
        // Rounding on the outer edges is tolerated, a real menu bar is not.
        try expect(FullScreen.covers(screen.insetBy(dx: -1, dy: -1), screen: screen),
                   "one point of rounding still counts")
        let menuBar = screen.insetBy(dx: 0, dy: 30).offsetBy(dx: 0, dy: 30)
        try expect(!FullScreen.covers(menuBar, screen: screen), "a 30 pt gap does not count")
        try expect(!FullScreen.covers(.zero, screen: screen), "an empty window never counts")
    }

    private static func configRoundTrip() throws {
        // Use an isolated file: a self-test must never touch the user's config.
        let directory = try tempDirectory("config")
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("config.json")
        var value = Config.default
        value.anchor = [123, 456]
        value.bubbleWidth = 333
        value.hideInFullScreen = false
        Config.save(value, url: url)
        var loaded = Config.load(url: url)
        try equal(loaded.anchor, [123, 456], "anchor persists")
        try equal(loaded.bubbleWidth, 333, "width persists")
        try equal(loaded.hidesInFullScreen, false, "the full-screen switch persists")
        // A config written before this switch existed still loads, defaulting on.
        let legacy = #"{"anchor":[10,20],"bubbleWidth":400}"#
        try Data(legacy.utf8).write(to: url)
        loaded = Config.load(url: url)
        try equal(loaded.hidesInFullScreen, true, "an old config keeps the overlay hidden in games")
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

        // The sung wipe is a clip over a *flat* second copy: one colour per
        // string, no per-character ramp (that is what differs from Windows).
        let flat = TextStyle.attributes(content, with: .white)
        try equal(flat.length, (content.string as NSString).length, "text unchanged")
        var previous: NSColor?
        flat.enumerateAttribute(.foregroundColor, in: NSRange(location: 0, length: flat.length)) {
            value, _, _ in
            if let colour = value as? NSColor {
                try? expect(previous == nil || colour == previous, "one flat colour per string")
                previous = colour
            }
        }
        // Metrics never depend on the highlight: same box, same wrap.
        let measuredWithHighlight = flat.boundingRect(
            with: NSSize(width: 300, height: CGFloat.greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading])
        try close(measuredWithHighlight.height, natural.height,
                  "highlight does not reflow text", epsilon: 1)
    }

    /// The wipe must cover exactly the sung prefix and stop inside the active
    /// character, like the Windows `highlight_rects` clip.
    private static func textWipe() throws {
        let bounds = CGRect(x: 0, y: 0, width: 400, height: 64)
        let string = "沿着灯火慢慢走向远方"
        let units = { (sung: Double) in
            TextContent(string: string, size: 29, bold: true, role: .lead,
                        sungUnits: sung, right: false)
        }
        try equal(TextRenderer.highlightRects(units(0), in: bounds).count, 0,
                  "nothing sung, no wipe")
        try equal(TextRenderer.highlightRects(
            TextContent(string: string, size: 29, bold: true, role: .translation,
                        sungUnits: 4, right: false), in: bounds).count, 0,
                  "translations are never wiped")

        let none = TextRenderer.highlightRects(units(0), in: bounds)
        let half = TextRenderer.highlightRects(units(3.5), in: bounds)
        let all = TextRenderer.highlightRects(units(Double(string.count)), in: bounds)
        try equal(none.count, 0, "zero-length wipe")
        try expect(half.count == 1 && all.count == 1, "one line, one wipe")
        let halfWidth = half[0].width, allWidth = all[0].width
        try expect(halfWidth > 0 && halfWidth < allWidth,
                   "wipe grows with the timings: \(halfWidth) of \(allWidth)")
        // Three full Han characters plus half of the fourth (1.0em each).
        try close(halfWidth, 3.5 * 29, "wipe stops inside the active character", epsilon: 1)
        try close(allWidth, CGFloat(string.count) * 29, "full line is fully wiped", epsilon: 1)
        // Left-aligned text wipes from the left inset, never from the right.
        try close(half[0].minX, Layout.HORIZONTAL, "wipe starts at the text origin", epsilon: 1)
        try expect(half[0].height >= 29, "wipe covers the whole line box")

        // Right-aligned rows are aligned inside the widest row, so a shorter row
        // starts further right than the left-aligned one; the wipe follows it.
        let wide = CGRect(x: 0, y: 0, width: 200, height: 120)
        let uneven = "沿着灯火慢慢走向"
        let leftRows = TextRenderer.highlightRects(
            TextContent(string: uneven, size: 29, bold: true, role: .lead,
                        sungUnits: Double(uneven.count), right: false), in: wide)
        let rightRows = TextRenderer.highlightRects(
            TextContent(string: uneven, size: 29, bold: true, role: .lead,
                        sungUnits: Double(uneven.count), right: true), in: wide)
        try equal(leftRows.count, 2, "the fixture wraps")
        try equal(rightRows.count, leftRows.count, "alignment never changes the wrap")
        try expect(rightRows[1].minX > leftRows[1].minX + 1,
                   "right-aligned short row starts further right: "
                   + "\(rightRows[1].minX) vs \(leftRows[1].minX)")

        // A wrapped line gets one rect per row, and the wipe never crosses a
        // row boundary: the second row only starts filling once the first ends.
        let narrow = CGRect(x: 0, y: 0, width: 200, height: 120)
        let wrapped = TextContent(string: string, size: 29, bold: true, role: .lead,
                                  sungUnits: 0, right: false)
        let firstRow = TextRenderer.highlightRects(
            TextContent(string: wrapped.string, size: 29, bold: true, role: .lead,
                        sungUnits: 3.5, right: false), in: narrow)
        let bothRows = TextRenderer.highlightRects(
            TextContent(string: wrapped.string, size: 29, bold: true, role: .lead,
                        sungUnits: Double(string.count), right: false), in: narrow)
        try equal(firstRow.count, 1, "only the first row is being wiped")
        try equal(bothRows.count, 2, "one wipe rect per wrapped row")
        try expect(bothRows[1].minY > firstRow[0].minY + 10,
                   "wipes stay inside their own line box")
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

    private final class WrapProbeView: NSView {
        let content: TextContent
        init(frame: NSRect, content: TextContent) {
            self.content = content
            super.init(frame: frame)
        }
        required init?(coder: NSCoder) { fatalError() }
        override var isFlipped: Bool { true }
        override func draw(_ rect: NSRect) {
            NSColor(calibratedRed: 0.08, green: 0.09, blue: 0.10, alpha: 1).setFill()
            bounds.fill()
            TextRenderer.draw(content, tint: .white, in: bounds)
        }
    }

    /// The sampled window must always cover the whole bubble: a texture that
    /// stops short leaves a see-through strip where only the tint is painted.
    private static func fieldTextureCoversTheBubble() throws {
        let cover = CGRect(x: 874, y: 541, width: Layout.COVER, height: Layout.COVER)
        let field = MeshRenderer.fieldRect(cover: cover)
        let views: [CoreFFI.FieldView] = [
            .still,
            CoreFFI.FieldView(zoom: CGSize(width: 1.06, height: 1.06), drift: .zero),
            CoreFFI.FieldView(zoom: CGSize(width: 1.3, height: 1.3),
                              drift: CGSize(width: 0.1, height: -0.1)),
            CoreFFI.FieldView(zoom: CGSize(width: 1.0, height: 1.0),
                              drift: CGSize(width: 0.7, height: 0.7)),
        ]
        let rects = [
            CGRect(x: 938, y: 541, width: 383, height: 98),
            CGRect(x: 938, y: 689, width: 400, height: 98),
            CGRect(x: 1045, y: 643, width: 293, height: 36),
        ]
        for rect in rects {
            for view in views {
                for mesh in [CGFloat(1), 0.8, 1.4] {
                    let target = MeshRenderer.textureRect(rect: rect, mesh: mesh,
                                                          field: field, view: view)
                    try expect(target.minX <= rect.minX + 0.5 && target.maxX >= rect.maxX - 0.5
                               && target.minY <= rect.minY + 0.5 && target.maxY >= rect.maxY - 0.5,
                               "texture covers \(rect) but got \(target) "
                               + "for zoom \(view.zoom) drift \(view.drift) mesh \(mesh)")
                }
            }
        }
    }

    /// The bubble must be opaque and dark: the tint is a wash *over* the field,
    /// never a replacement for it. A see-through bubble shows the desktop
    /// through the lyrics, which reads as doubled text.
    private final class PaintProbeView: NSView {
        var artwork: CGImage?
        var wash: CGImage?
        var tint: RGB = .white
        var role: Role = .lead
        var surfaceOrigin: CGPoint = .zero
        override var isFlipped: Bool { true }
        override func draw(_ rect: NSRect) {
            // A bright desktop stand-in: anything showing through is visible.
            NSColor(calibratedRed: 0.97, green: 0.97, blue: 0.97, alpha: 1).setFill()
            bounds.fill()
            guard let context = NSGraphicsContext.current?.cgContext else { return }
            let path = CGPath(roundedRect: bounds, cornerWidth: Layout.RADIUS,
                              cornerHeight: Layout.RADIUS, transform: nil)
            context.saveGState()
            context.addPath(path)
            context.clip()
            let rect = CGRect(origin: surfaceOrigin, size: bounds.size)
            let field = MeshRenderer.fieldRect(cover: rect)
            MeshRenderer.paint(wash: wash, artwork: artwork, rect: rect, mesh: 1,
                               field: field, view: .still, role: role, tint: tint,
                               bounds: bounds, context: context)
            context.restoreGState()
        }
    }

    private static func bubbleSurfaceIsOpaque() throws {
        let frame = NSRect(x: 0, y: 0, width: 400, height: 98)
        let view = PaintProbeView(frame: frame)
        // A real bubble sits at a screen-local origin, not at (0, 0): the paint
        // has to rebase the shared field onto the view, or the texture lands
        // outside the bubble and only the tint remains.
        view.surfaceOrigin = CGPoint(x: 955, y: 507)
        // Two-colour field so the texture cannot be mistaken for a flat wash.
        let fieldImage = try twoColourCGImage()
        view.artwork = fieldImage
        view.wash = fieldImage
        view.tint = RGB(0.92, 0.62, 0.78)
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw Failure(message: "no offscreen bitmap")
        }
        view.cacheDisplay(in: view.bounds, to: rep)
        let scale = CGFloat(rep.pixelsHigh) / frame.height
        // Sample well inside the rounded rect, away from the corners.
        var lightest = 0.0
        var worst = ""
        for py in stride(from: Int(10 * scale), to: Int(88 * scale), by: 3) {
            for px in stride(from: Int(20 * scale), to: Int(380 * scale), by: 3) {
                guard let c = rep.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB)
                else { continue }
                let luma = 0.2126 * c.redComponent + 0.7152 * c.greenComponent
                    + 0.0722 * c.blueComponent
                if luma > lightest {
                    lightest = luma
                    worst = String(format: "%.2f at %d,%d", luma, px, py)
                }
            }
        }
        try expect(lightest < 0.5,
                   "the field shows through the tint, not the desktop (\(worst))")
    }

    /// A layer-backed window reuses its CGContext, and CoreText's pen position
    /// is not part of the saved graphics state. A stale pen shifted the bright
    /// copy sideways, which is what "two copies of the line" looked like.
    private final class PenProbeView: NSView {
        let content: TextContent
        let pen: CGPoint
        init(frame: NSRect, content: TextContent, pen: CGPoint) {
            self.content = content
            self.pen = pen
            super.init(frame: frame)
        }
        required init?(coder: NSCoder) { fatalError() }
        override var isFlipped: Bool { true }
        override func draw(_ rect: NSRect) {
            NSColor(calibratedRed: 0.08, green: 0.09, blue: 0.10, alpha: 1).setFill()
            bounds.fill()
            guard let context = NSGraphicsContext.current?.cgContext else { return }
            // No save/restore: the pen really does stay where it is left.
            context.textMatrix = .identity
            context.textPosition = pen
            TextRenderer.draw(content, tint: .white, in: bounds)
        }
    }

    private static func inkBounds(_ view: NSView) throws -> CGRect {
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw Failure(message: "no offscreen bitmap")
        }
        view.cacheDisplay(in: view.bounds, to: rep)
        let scale = CGFloat(rep.pixelsHigh) / max(view.bounds.height, 1)
        var minX = CGFloat.infinity, minY = CGFloat.infinity
        var maxX = -CGFloat.infinity, maxY = -CGFloat.infinity
        for py in 0..<rep.pixelsHigh {
            for px in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB),
                      c.redComponent > 0.5, c.greenComponent > 0.5, c.blueComponent > 0.5
                else { continue }
                minX = min(minX, CGFloat(px) / scale)
                maxX = max(maxX, CGFloat(px) / scale)
                minY = min(minY, CGFloat(py) / scale)
                maxY = max(maxY, CGFloat(py) / scale)
            }
        }
        guard maxX >= minX else { return .zero }
        return CGRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
    }

    /// The wipe is a second copy of the same text: if the two passes disagree
    /// about alignment, the copy shows up beside the original. Right-aligned
    /// rows are where the alignment shift is non-zero.
    private static func wipeLandsOnTheText() throws {
        let frame = NSRect(x: 0, y: 0, width: 384, height: 98)
        let text = "沿着灯火穿过这座城市慢慢走向远方"
        let unsung = TextContent(string: text, size: 29, bold: true, role: .lead,
                                 sungUnits: 0, right: true, maxWidth: 355)
        let sung = TextContent(string: text, size: 29, bold: true, role: .lead,
                               sungUnits: Double(text.count), right: true, maxWidth: 355)
        let plain = try inkBounds(PenProbeView(frame: frame, content: unsung, pen: .zero))
        let wiped = try inkBounds(PenProbeView(frame: frame, content: sung, pen: .zero))
        try expect(plain.width > 10, "the fixture draws something")
        // A fully sung line is entirely bright, so the ink box must not grow.
        try close(wiped.minX, plain.minX, "the wipe lands on the text", epsilon: 0.5)
        try close(wiped.maxX, plain.maxX, "the wipe lands on the text", epsilon: 0.5)
        try close(wiped.minY, plain.minY, "the wipe lands on the text", epsilon: 0.5)
        try close(wiped.maxY, plain.maxY, "the wipe lands on the text", epsilon: 0.5)
    }

    private static func staleTextPositionDoesNotShiftTheWipe() throws {
        let frame = NSRect(x: 0, y: 0, width: 400, height: 64)
        let content = TextContent(string: "沿着灯火慢慢走向远方", size: 29, bold: true,
                                  role: .lead, sungUnits: 4.5, right: false,
                                  maxWidth: 372)
        let clean = try inkBounds(PenProbeView(frame: frame, content: content, pen: .zero))
        try expect(clean.width > 10, "the fixture draws something")
        for pen in [CGPoint(x: 3, y: 0), CGPoint(x: 120, y: 40)] {
            let stale = try inkBounds(PenProbeView(frame: frame, content: content, pen: pen))
            try close(stale.minX, clean.minX, "a stale pen must not move the wipe",
                      epsilon: 0.5)
            try close(stale.maxX, clean.maxX, "a stale pen must not move the wipe",
                      epsilon: 0.5)
        }
    }

    /// The measurer sizes the box, the renderer draws into it: they must agree
    /// on the wrap for mixed CJK/Latin and space-heavy lines, or the last row
    /// ends up outside a box that was sized for fewer rows.
    private static func measurerAgreesWithRenderer() throws {
        let samples = [
            ("沿着灯火慢慢走向远方的城市", CGFloat(29), CGFloat(172)),
            ("We find our way through the quiet night", 29, 260),
            ("沿着灯火 walking through 这座城市 tonight", 29, 300),
            ("Follow the lights, slowly into the distance", 14, 190),
            ("轻轻回应，在你的身旁跟着唱下去", 18, 150),
        ]
        for (text, size, maxWidth) in samples {
            let metrics = AppKitTextMeasurer().measure(
                text, size: size, maxWidth: maxWidth, bold: size == 29, hant: false)
            let frame = NSRect(x: 0, y: 0,
                               width: ceil(metrics.width + Layout.HORIZONTAL * 2),
                               height: ceil(CGFloat(metrics.lines) * size * 1.4
                                            + Layout.VERTICAL * 2))
            let content = TextContent(string: text, size: size, bold: size == 29,
                                      role: .lead, sungUnits: 0, right: false,
                                      maxWidth: maxWidth)
            let view = WrapProbeView(frame: frame, content: content)
            let bands = try inkBands(view)
            try equal(bands, metrics.lines,
                      "\(metrics.lines) measured rows must all be drawn: \(text)")
        }
    }

    /// Distinct vertical runs of glyph ink in a rendered probe.
    private static func inkBands(_ view: NSView) throws -> Int {
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw Failure(message: "no offscreen bitmap")
        }
        view.cacheDisplay(in: view.bounds, to: rep)
        var bands = 0
        var inBand = false
        for py in 0..<rep.pixelsHigh {
            var ink = false
            for px in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB)
                else { continue }
                if c.redComponent > 0.5, c.greenComponent > 0.5, c.blueComponent > 0.5 {
                    ink = true
                    break
                }
            }
            if ink, !inBand { bands += 1 }
            inBand = ink
        }
        return bands
    }

    /// The core sizes a bubble from the wrap it measured at `maxWidth`. Laying
    /// the text out again at the window width instead is what hid the last row
    /// of a three-line lyric, so the renderer has to reproduce exactly the same
    /// wrap and draw every row it counted.
    private static func wrappedRowsAreDrawn() throws {
        let text = "沿着灯火慢慢走向远方的城市"
        let maxWidth = CGFloat(172)
        let metrics = AppKitTextMeasurer().measure(
            text, size: 29, maxWidth: maxWidth, bold: true, hant: false)
        try equal(metrics.lines, 3, "the fixture wraps into three rows")
        // Exactly the box the shared core derives from those metrics.
        let frame = NSRect(x: 0, y: 0,
                           width: ceil(metrics.width + Layout.HORIZONTAL * 2),
                           height: ceil(3 * 29 * 1.4 + Layout.VERTICAL * 2))
        let content = TextContent(string: text, size: 29, bold: true, role: .lead,
                                  sungUnits: 0, right: false, maxWidth: maxWidth)
        let view = WrapProbeView(frame: frame, content: content)
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw Failure(message: "no offscreen bitmap")
        }
        view.cacheDisplay(in: view.bounds, to: rep)

        // Count ink bands: three distinct vertical runs of glyphs means every
        // wrapped row was drawn.
        var bands = 0
        var inBand = false
        for py in 0..<rep.pixelsHigh {
            var ink = false
            for px in 0..<rep.pixelsWide {
                guard let c = rep.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB)
                else { continue }
                if c.redComponent > 0.5, c.greenComponent > 0.5, c.blueComponent > 0.5 {
                    ink = true
                    break
                }
            }
            if ink, !inBand { bands += 1 }
            inBand = ink
        }
        try equal(bands, 3, "all three rows are visible")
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
                               level: 0.45, audio: nil, playing: true)
        }
        let data = try need(background.mesh(width: MeshRenderer.meshColumns,
                                            height: MeshRenderer.meshRows), "mesh bytes")
        try equal(data.count, MeshRenderer.meshColumns * MeshRenderer.meshRows * 4,
                  "mesh dimensions")
        let image = try need(MeshRenderer.image(data, width: MeshRenderer.meshColumns,
                                                height: MeshRenderer.meshRows), "mesh image")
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
            MeshRenderer.paint(wash: image, artwork: nil, rect: self.rect, mesh: 1,
                               field: field, view: .still, role: .lead,
                               tint: .white, bounds: bounds, context: ctx)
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

    /// Two overlapping lyric lines must occupy two slots, never the same one:
    /// the daytime case is the outgoing line holding for 240 ms while the next
    /// one slides in, and a shared slot is exactly "the text jumps in place".
    private static func stackedLinesKeepTheirSlots() throws {
        let xml = #"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="3">第一条歌词在这里</p><p begin="2.5" end="6">第二条歌词也在这里</p></body></tt>"#
        let lyrics = try need(CoreFFI.Lyrics(ttml: xml), "parse")
        let measurer = AppKitTextMeasurer()
        let plan = try need(CoreFFI.Plan(lyrics: lyrics, width: 400, right: false, cover: nil),
                            "plan")
        let placement = Placement(anchor: CGPoint(x: 40, y: 300),
                                  direction: Direction(right: false, bottom: true))
        var now = 1000.0
        var ms = 2000
        var sharedSlots = 0
        var sharedVoices = 0
        for frame in 0..<200 {
            now += 1.0 / 60.0
            ms = 2000 + frame * 16
            let scene = plan.update(ms: ms, now: now, placement: placement,
                                    reduced: false, measurer: measurer)
            let leads = scene.surfaces.filter { $0.role == .lead }
            guard leads.count > 1 else { continue }
            for (a, b) in zip(leads, leads.dropFirst()) {
                // Crossing during the hold/fade is intended on both platforms;
                // sharing one window would make the bubble swap between the two
                // lines instead (what "the text jumps in place" looks like).
                if a.id == b.id { sharedSlots += 1 }
                if a.voice == b.voice { sharedVoices += 1 }
            }
        }
        try equal(sharedSlots, 0, "overlapping lines never share a window slot")
        try equal(sharedVoices, 0, "overlapping lines are different voices")
    }

    /// Dragging is absolute: the group lands where the pointer is, however many
    /// or few drag events were delivered, and never accumulates drift.
    private static func dragFollowsThePointer() throws {
        let origin = CGPoint(x: 300, y: 700)
        let start = CGPoint(x: 320, y: 690)
        let end = Drag.anchor(origin: origin, from: start, to: CGPoint(x: 520, y: 590))
        try close(end.x, 500, "one event lands the group on the pointer")
        try close(end.y, 600, "and in y")
        // The same cursor position after a dropped event still lands exactly.
        let recovered = Drag.anchor(origin: origin, from: start, to: CGPoint(x: 520, y: 590))
        try equal(recovered, end, "no accumulation between events")
        // Many small events add up to the same place.
        var last = origin
        for step in 1...20 {
            last = Drag.anchor(
                origin: origin, from: start,
                to: CGPoint(x: start.x + CGFloat(step) * 10, y: start.y - CGFloat(step) * 5))
        }
        try close(last.x, 500, "20 events, same anchor", epsilon: 0.001)
        try close(last.y, 600, "20 events, same anchor in y", epsilon: 0.001)
    }

    /// A settled bubble must not move: the text jitter people reported can only
    /// come from geometry that keeps changing after the entry animation ended.
    private static func settledBubblesHoldStill() throws {
        let xml = #"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><translation xml:lang="zh-Hans"><text for="L1">follow the lights slowly into the distance tonight</text></translation></head><body><p begin="0" end="30" itunes:key="L1">沿着灯火慢慢走向远方又穿过这座城市然后再回到这里<span ttm:role="x-bg" begin="2" end="30">轻轻回应在你的身旁</span></p></body></tt>"#
        let lyrics = try need(CoreFFI.Lyrics(ttml: xml), "parse")
        let measurer = AppKitTextMeasurer()
        let plan = try need(CoreFFI.Plan(lyrics: lyrics, width: 300, right: false, cover: nil),
                            "plan")
        let placement = Placement(anchor: CGPoint(x: 40, y: 100),
                                  direction: Direction(right: false, bottom: true))
        var now = 1000.0
        var ms = 1200
        var reference: [CoreFFI.Surface] = []
        var positions = Set<String>()
        // Let the entry slide finish first: the wobble that matters is the one
        // that survives long after the bubble has arrived.
        for _ in 0..<90 {
            now += 1.0 / 60.0
            ms += 16
            _ = plan.update(ms: ms, now: now, placement: placement,
                           reduced: false, measurer: measurer)
        }
        for frame in 0..<40 {
            now += 1.0 / 60.0
            ms += 16
            let scene = plan.update(ms: ms, now: now, placement: placement,
                                    reduced: false, measurer: measurer)
            if frame == 0 { reference = scene.surfaces; continue }
            try equal(scene.surfaces.count, reference.count, "surface count stays put")
            for (surface, settled) in zip(scene.surfaces, reference) {
                try close(surface.rect.minX, settled.rect.minX, "x stays put", epsilon: 0.01)
                try close(surface.rect.minY, settled.rect.minY, "y stays put", epsilon: 0.01)
                try close(surface.rect.width, settled.rect.width, "width stays put", epsilon: 0.01)
                try close(surface.rect.height, settled.rect.height, "height stays put",
                          epsilon: 0.01)
            }
            positions.insert("\\(scene.surfaces.map { Int($0.rect.minY * 100) })")
        }
        try equal(positions.count, 1, "one settled position, not a wobble: \\(positions.count)")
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
