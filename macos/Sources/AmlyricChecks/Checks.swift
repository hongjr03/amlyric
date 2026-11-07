import Foundation
import Dispatch
import CoreGraphics
import AppKit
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

    private static var cases: [(name: String, run: () throws -> Void)] { [
        ("TTML duet / agents / overlapping parts", ttmlDuet),
        ("TTML background independent lifetimes", ttmlBackground),
        ("TTML untimed background container", ttmlUntimedBackground),
        ("TTML background-only paragraph", ttmlBackgroundOnly),
        ("TTML preserve and trimmed ranges", ttmlPreserve),
        ("TTML mixed text, nested spans, entities", ttmlMixed),
        ("TTML word gaps do not fill", ttmlGaps),
        ("TTML empty elements", ttmlEmpty),
        ("TTML rejects malformed documents", ttmlMalformed),
        ("TTML line timing is not word timing", ttmlLineQuality),
        ("TTML backing keeps its own agent", ttmlBackingAgent),
        ("TTML translations and namespaces", ttmlTranslations),
        ("TTML time formats", ttmlTimes),
        ("TTML real word-timed document shape", ttmlRealShape),
        ("Client cache shapes and exact identity", cacheShapes),
        ("Client cache strict metadata fallback", cacheMetadata),
        ("Client cache equivalent id falls back to verified metadata", cacheEquivalentID),
        ("Client cache rejects ambiguity and junk", cacheAmbiguity),
        ("MP4 cnID identity", mp4Identifier),
        ("Playback clock interpolation and stall guard", clockBasics),
        ("Playback clock pause and seek", clockPauseSeek),
        ("Layout baseline in all four directions", layoutBaselines),
        ("Layout hold/fade/reflow", layoutHoldFade),
        ("Layout seek never replays expired bubbles", layoutSeek),
        ("Layout wrapping keeps cover fixed", layoutWrapping),
        ("Voice tones separate co-singing agents", voiceTones),
        ("Config load/save", configRoundTrip),
        ("Playback pipeline: source -> cache -> TTML -> state", playbackPipeline),
        ("AppKit text measurement and per-character highlight", textRendering),
        ("Cover artwork is upright in a flipped view", coverOrientation),
        ("Cover palette keeps the artwork's vertical order", paletteOrientation),
        ("Lyric text is vertically centred", textCentering),
        ("Mesh is dark, textured and shares one field", meshProperties),
        ("Shared mesh is upright in a flipped view", meshOrientation),
        ("Shared Rust core round trip", CoreFFICheck.run),
    ] }

    // MARK: - TTML

    private static func wrap(_ body: String) -> String {
        """
        <tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xml:lang="en"><body>\(body)</body></tt>
        """
    }

    private static func ttmlDuet() throws {
        let xml = """
        <tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="a"/><ttm:agent xml:id="b"/></metadata></head><body><div ttm:agent="a"><p begin="1" end="5">first</p></div><p begin="3" end="6" ttm:agent="b">second</p><p begin="7" end="9" ttm:agent="a b">together</p></body></tt>
        """
        let lyrics = try need(TTML.parse(xml), "parse duet")
        try expect(lyrics.activeLines(at: 500).isEmpty, "instrumental gap has no history")
        try equal(lyrics.activeLines(at: 3500).count, 2, "two voices at 3.5s")
        try equal(lyrics.activeLines(at: 5500).count, 1, "only b at 5.5s")
        try equal(lyrics.activeLines(at: 5500)[0].line.agents, ["b"], "b is singing")
        try equal(lyrics.activeLines(at: 7500)[0].line.agents, ["a", "b"], "joint line")
        try equal(lyrics.agents, ["a", "b"], "declared agent order")
    }

    private static func ttmlBackground() throws {
        let xml = """
        <tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="1" end="3" ttm:agent="a">lead<span ttm:role="x-bg" ttm:agent="b" begin="2" end="5"><span begin="2" end="5">echo</span></span></p><p begin="3" end="6" ttm:agent="a">next</p><p begin="4" end="5" ttm:role="x-bg" ttm:agent="b">harmony</p></body></tt>
        """
        let lyrics = try need(TTML.parse(xml), "parse background")
        try equal(lyrics.lines[0].text, "lead", "lead text excludes backing")
        let active = lyrics.activeLines(at: 4500)
        try equal(active.count, 3, "three active parts")
        try equal(active.filter(\.background).count, 2, "two backing parts")
        try expect(active.contains { $0.background && $0.line.text == "echo" && $0.line.agents == ["b"] },
                   "echo keeps agent b")
        try equal(lyrics.activeLines(at: 5500).count, 1, "backing can outlive parent")
    }

    private static func ttmlUntimedBackground() throws {
        let lyrics = try need(TTML.parse(wrap(
            #"<p begin="1" end="6">lead<span ttm:role="x-bg"><span begin="3" end="4">echo</span></span></p>"#)),
            "parse untimed background")
        try equal(lyrics.activeLines(at: 2000).count, 1, "lead only")
        try equal(lyrics.activeLines(at: 3500).count, 2, "lead + echo")
        try equal(lyrics.activeLines(at: 4500).count, 1, "echo ended")
    }

    private static func ttmlBackgroundOnly() throws {
        let lyrics = try need(TTML.parse(wrap(
            #"<p begin="1" end="5"><span ttm:role="x-bg"><span begin="2" end="4">echo</span></span></p>"#)),
            "parse background-only")
        try equal(lyrics.quality, .word, "word quality from backing span")
        try expect(lyrics.activeLines(at: 1500).isEmpty, "no voice before 2s")
        try equal(lyrics.activeLines(at: 2500)[0].line.text, "echo", "echo text")
        try expect(lyrics.activeLines(at: 2500)[0].background, "echo is a backing voice")
    }

    private static func ttmlPreserve() throws {
        let preserved = try need(TTML.parse(
            #"<tt xml:space="preserve"><body><p begin="1" end="3">  <span begin="1" end="2">你</span>  </p></body></tt>"#),
            "parse preserve")
        try equal(preserved.lines[0].text, "  你  ", "preserve keeps spaces")
        try equal(preserved.lines[0].parts.first?.text, "  ", "leading spaces are a part")

        let trimmed = try need(TTML.parse(wrap(
            #"<p begin="1" end="3">  <span begin="1" end="2">你</span>  </p>"#)), "parse trimmed")
        try equal(trimmed.lines[0].text, "你", "trimmed text")
        try equal(trimmed.lines[0].parts.first?.text, "你", "trimmed timed part")
        try close(trimmed.lines[0].sungUnits(at: 1500), 0.5, "half of one UTF-16 unit")
    }

    private static func ttmlMixed() throws {
        let lyrics = try need(TTML.parse(wrap(
            #"<p begin="1" end="5">Say <span begin="2" end="3">hel<b>lo</b></span> &amp; <span begin="3" end="4">你&#x597D;</span>!</p>"#)),
            "parse mixed")
        let line = lyrics.lines[0]
        try equal(line.text, "Say hello & 你好!", "mixed text and entities")
        try equal(line.parts.filter(\.timed).count, 2, "two timed spans")
        try equal(line.parts.filter(\.timed)[1].text, "你好", "timed span text")
        try close(line.sungUnits(at: 2500), 6.5, "halfway through second word")
        try close(line.sungUnits(at: 1500), 0, "before first span")
    }

    private static func ttmlGaps() throws {
        let lyrics = try need(TTML.parse(wrap(
            #"<p begin="1" end="5"><span begin="1" end="2">Hello</span> <span begin="3" end="4">world</span></p>"#)),
            "parse gaps")
        let line = lyrics.lines[0]
        try equal(line.text, "Hello world", "inter-word space survives")
        try equal(lyrics.quality, .word, "word quality")
        try close(line.sungUnits(at: 2500), 5, "gap is not filled")
        try close(line.sungUnits(at: 3500), 8.5, "half of world")
    }

    private static func ttmlEmpty() throws {
        let lyrics = try need(TTML.parse(wrap(
            #"<p begin="1" end="5"><span begin="1" end="2"/>plain<br/>text</p>"#)), "parse empty")
        try equal(lyrics.lines[0].text, "plain\ntext", "br becomes a newline")
        try expect(!lyrics.lines[0].hasWordTiming, "empty spans do not create timing")
    }

    private static func ttmlMalformed() throws {
        try expect(TTML.parse("<tt><body>") == nil, "truncated")
        try expect(TTML.parse(#"<tt><body><p begin="1" end="3">text</body></tt>"#) == nil, "mismatched")
        try expect(TTML.parse("<tt/><tt/>") == nil, "two roots")
        try expect(TTML.parse(wrap(#"<p begin="oops" end="5">text</p>"#)) == nil, "broken time")
    }

    private static func ttmlLineQuality() throws {
        let lyrics = try need(TTML.parse(wrap(#"<p begin="1" end="3">hello</p>"#)), "parse line")
        try equal(lyrics.quality, .line, "line timing is not word timing")
        try close(lyrics.lines[0].sungUnits(at: 1500), 5, "whole line lit")
        try expect(lyrics.activeLines(at: 500).isEmpty, "not active before begin")
    }

    private static func ttmlBackingAgent() throws {
        let lyrics = try need(TTML.parse(wrap(
            #"<p begin="1" end="6" ttm:agent="a">lead<span ttm:role="x-bg" ttm:agent="b"><span begin="2" end="4">echo</span></span></p>"#)),
            "parse backing agent")
        try equal(lyrics.lines[0].agents, ["a"], "lead agent")
        try equal(lyrics.lines[0].background[0].agents, ["b"], "backing agent")
    }

    private static func ttmlTranslations() throws {
        let xml = #"<t:tt xmlns:t="http://www.w3.org/ns/ttml" xml:lang="en"><head><translation xml:lang="zh-Hans"><text for="L1">你<b>好</b></text></translation></head><t:body><t:p begin="1" end="2" itunes:key="L1">hello</t:p></t:body></t:tt>"#
        let lyrics = try need(TTML.parse(xml), "parse translation")
        try equal(lyrics.lines[0].translation, "你好", "translation attached by key")
        try equal(lyrics.lang, "en+zh-Hans", "translation language recorded")
    }

    private static func ttmlTimes() throws {
        try equal(TTML.parseTime("1:19.1234"), 79123, "mm:ss.ms")
        try equal(TTML.parseTime("1:02:03.4"), 3_723_400, "h:mm:ss.ms")
        try equal(TTML.parseTime("2.5s"), 2500, "seconds suffix")
        try equal(TTML.parseTime("125ms"), 125, "milliseconds suffix")
        for bad in ["-1", "NaN", "1.xyz", "1:60", "-1:99", "99999999999999999999"] {
            try expect(TTML.parseTime(bad) == nil, "reject \(bad)")
        }
    }

    private static func ttmlRealShape() throws {
        let xml = """
        <tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" itunes:timing="Word" xml:lang="zh-Hans"><head><metadata><ttm:agent type="person" xml:id="v1"/></metadata></head><body><div begin="1:00.000" end="1:08.000" itunes:songPart="Verse"><p begin="1:00.000" end="1:05.000" itunes:key="L1" ttm:agent="v1"><span begin="1:00.000" end="1:00.500">只要</span><span begin="1:00.500" end="1:01.000">你说</span> <span begin="1:02.000" end="1:03.000">我就可以</span></p></div></body></tt>
        """
        let lyrics = try need(TTML.parse(xml), "parse real-shaped TTML")
        try equal(lyrics.quality, .word, "word quality")
        try equal(lyrics.agents, ["v1"], "agent metadata")
        try equal(lyrics.lines[0].beginMs, 60_000, "mm:ss.mmm paragraph begin")
        try equal(lyrics.lines[0].parts.filter(\.timed).count, 3, "three timed spans")
        try equal(lyrics.activeLines(at: 60_250).count, 1, "active inside line")
        try expect(lyrics.activeLines(at: 59_000).isEmpty, "inactive before line")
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
        try expect(TTML.parse(hit.0.ttml) != nil, "TTML parses")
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

    // MARK: - Clock

    private static func clockBasics() throws {
        var clock = PlaybackClock()
        let t = 1000.0
        func sample(_ ms: Int, _ playing: Bool = true) -> (Int, Bool, TimeInterval, String, TimeInterval) {
            (ms, playing, t, "k", t)
        }
        clock.observe(rawMs: 1000, playing: true, sampledAt: t, trackKey: "k", now: t)
        for i in 1...5 {
            let now = t + Double(i) * 0.5
            clock.observe(rawMs: 1000, playing: true, sampledAt: now, trackKey: "k", now: now)
        }
        try equal(clock.tick(t + 2.5), 3500, "repeated values do not pull the clock back")
        _ = sample

        var stalled = PlaybackClock()
        stalled.observe(rawMs: 1000, playing: true, sampledAt: t, trackKey: "k", now: t)
        stalled.observe(rawMs: 1000, playing: true, sampledAt: t + 30, trackKey: "k", now: t + 30)
        try equal(stalled.tick(t + 30), 4000, "3s stall guard")
        try equal(stalled.tick(t + 60), 4000, "no infinite extrapolation")
    }

    private static func clockPauseSeek() throws {
        let t = 1000.0
        var clock = PlaybackClock()
        clock.observe(rawMs: 1000, playing: true, sampledAt: t, trackKey: "k", now: t)
        clock.observe(rawMs: 1700, playing: false, sampledAt: t + 1, trackKey: "k", now: t + 1)
        try equal(clock.tick(t + 21), 1700, "pause re-anchors and freezes")
        clock.observe(rawMs: 5000, playing: true, sampledAt: t + 1, trackKey: "k", now: t + 1)
        try equal(clock.tick(t + 1), 5000, "backward seek")
        clock.observe(rawMs: 25_000, playing: true, sampledAt: t + 1, trackKey: "k", now: t + 1)
        try equal(clock.tick(t + 1), 25_000, "forward seek")
    }

    // MARK: - Layout

    private static func fixture() throws -> Lyrics {
        let xml = """
        <tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="7">主唱<span ttm:role="x-bg" begin="2" end="9">伴唱</span></p><p begin="3" end="6" ttm:agent="b">另一主唱</p><p begin="11" end="14">沿着没有名字的街道把远处的灯光带回身旁</p></body></tt>
        """
        return try need(TTML.parse(xml), "layout fixture")
    }

    private static func placement(_ right: Bool, _ bottom: Bool) -> Placement {
        Placement(anchor: CGPoint(x: right ? 850 : 40, y: bottom ? 700 : 150),
                  direction: Direction(right: right, bottom: bottom))
    }

    private static func layoutBaselines() throws {
        let lyrics = try fixture()
        let measurer = FixedTextMeasurer(glyphWidth: 12)
        for right in [false, true] {
            for bottom in [false, true] {
                let engine = LayoutEngine()
                engine.configure(width: 400, right: right, measurer: measurer)
                engine.setDocument(lyrics, tones: .plain)
                let scene = engine.update(ms: 1000, now: 0, placement: placement(right, bottom), reduced: true)
                let lead = try need(scene.surfaces.first, "lead surface")
                try equal(lead.role, .lead, "lead role")
                try equal(lead.rect.height, Layout.COVER, "single-line lead matches cover height")
                try close(lead.rect.minY, scene.cover.minY, "lead top aligned to cover top", epsilon: 0.01)
                try close(lead.rect.maxY, scene.cover.maxY, "lead bottom aligned to cover bottom", epsilon: 0.01)
                if let translation = scene.surfaces.dropFirst().first {
                    if bottom {
                        try close(translation.rect.minY - lead.rect.maxY, Layout.RELATED_GAP,
                                  "translation below original", epsilon: 0.01)
                    } else {
                        try close(lead.rect.minY - translation.rect.maxY, Layout.RELATED_GAP,
                                  "translation above original", epsilon: 0.01)
                    }
                    let a = right ? lead.rect.maxX : lead.rect.minX
                    let b = right ? translation.rect.maxX : translation.rect.minX
                    try close(a, b, "common side", epsilon: 0.01)
                }
                let later = engine.update(ms: 4000, now: 0.03,
                                          placement: placement(right, bottom), reduced: true)
                try equal(later.surfaces.filter { $0.role == .lead }.count, 2, "two leads")
                let edge = right ? later.surfaces[0].rect.maxX : later.surfaces[0].rect.minX
                for surface in later.surfaces {
                    let value = right ? surface.rect.maxX : surface.rect.minX
                    try close(value, edge, "all bubbles share one side", epsilon: 0.01)
                }
                for (index, a) in later.surfaces.enumerated() {
                    for b in later.surfaces.dropFirst(index + 1) {
                        try expect(!a.rect.intersects(b.rect), "surfaces do not overlap")
                    }
                }
            }
        }
    }

    private static func layoutHoldFade() throws {
        let lyrics = try fixture()
        let engine = LayoutEngine()
        engine.configure(width: 400, right: false, measurer: FixedTextMeasurer())
        engine.setDocument(lyrics, tones: .plain)
        let place = placement(false, true)
        _ = engine.update(ms: 5990, now: 0, placement: place, reduced: false)
        // First end frame arrives 100ms late and consumes that part of the hold.
        var scene = engine.update(ms: 6100, now: 0.11, placement: place, reduced: false)
        try equal(scene.surfaces.filter { $0.opacity == 1 }.count >= 1, true, "hold is fully opaque")
        scene = engine.update(ms: 6330, now: 0.34, placement: place, reduced: false)
        try expect(scene.surfaces.contains { $0.opacity > 0 && $0.opacity < 1 }, "fade in progress")
        scene = engine.update(ms: 6330, now: 0.44, placement: place, reduced: false)
        try expect(!scene.surfaces.contains { $0.opacity < 0.99 }, "retired slot released")

        let reducedEngine = LayoutEngine()
        reducedEngine.configure(width: 400, right: false, measurer: FixedTextMeasurer())
        reducedEngine.setDocument(lyrics, tones: .plain)
        _ = reducedEngine.update(ms: 5990, now: 0, placement: place, reduced: true)
        _ = reducedEngine.update(ms: 6100, now: 0.11, placement: place, reduced: true)
        let reducedScene = reducedEngine.update(ms: 6240, now: 0.25, placement: place, reduced: true)
        try expect(!reducedScene.surfaces.contains { $0.opacity < 0.99 },
                   "reduced motion removes immediately after hold")
    }

    private static func layoutSeek() throws {
        let lyrics = try fixture()
        let engine = LayoutEngine()
        engine.configure(width: 400, right: false, measurer: FixedTextMeasurer())
        engine.setDocument(lyrics, tones: .plain)
        let place = placement(false, true)
        _ = engine.update(ms: 4000, now: 0, placement: place, reduced: false)
        let gap = engine.update(ms: 10_000, now: 0.016, placement: place, reduced: false)
        try expect(gap.surfaces.isEmpty, "instrumental gap has no bubbles")
        let back = engine.update(ms: 1000, now: 0.032, placement: place, reduced: false)
        try expect(!back.surfaces.isEmpty, "seek back rebuilds active vocals")
        try expect(back.surfaces.allSatisfy { $0.opacity == 1 }, "no replayed fade")
    }

    private static func layoutWrapping() throws {
        let lyrics = try fixture()
        let engine = LayoutEngine()
        // Narrow width forces the long line to wrap.
        engine.configure(width: 260, right: false, measurer: FixedTextMeasurer(glyphWidth: 24))
        engine.setDocument(lyrics, tones: .plain)
        let scene = engine.update(ms: 12_000, now: 0, placement: placement(false, true), reduced: true)
        let lead = try need(scene.surfaces.first, "wrapped lead")
        try expect(lead.rect.height > Layout.COVER, "wrapped bubble is taller than cover")
        try equal(scene.cover.size.width, Layout.COVER, "cover stays 64x64")
        try equal(scene.cover.size.height, Layout.COVER, "cover stays 64x64")
        try close(lead.rect.maxY, scene.cover.maxY, "bottom baseline stays fixed", epsilon: 0.01)
    }

    // MARK: - Voices and config

    private static func voiceTones() throws {
        let xml = """
        <tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="a"/><ttm:agent xml:id="b"/></metadata></head><body><p begin="0" end="8" ttm:agent="a">lead</p><p begin="2" end="8" ttm:agent="b">second</p></body></tt>
        """
        let lyrics = try need(TTML.parse(xml), "voice fixture")
        let tones = Voices.build(palette: [RGB(0.6, 0.2, 0.1), RGB(0.1, 0.3, 0.5),
                                           RGB(0.5, 0.4, 0.1), RGB(0.1, 0.5, 0.3)], lyrics: lyrics)
        let a = tones.tone(["a"]).0
        let b = tones.tone(["b"]).0
        try expect(a != b, "co-singing agents must not share a tone")
        let single = try need(TTML.parse(wrap(#"<p begin="1" end="3">solo</p>"#)), "single fixture")
        try expect(Voices.build(palette: Palette.neutral, lyrics: single).tone(["x"]).0 == .white,
                   "one voice keeps the plain cover mesh")
    }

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

    private static func textRendering() throws {
        let content = TextContent(string: "测试 ABC 歌词", size: 29, bold: true,
                                  role: .lead, sungUnits: 3, right: false)
        let size = AppKitTextMeasurer().measure(content, width: 300)
        try expect(size.width > 10, "CoreText measured a real width")
        try expect(size.height >= 29 * 1.1, "natural line height is close to the font size")
        try expect(size.height < 29 * 1.4, "no forced 1.4x line box")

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
        try close(measuredWithHighlight.height, size.height,
                  "highlight does not reflow text", epsilon: 1)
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
        let (_, colours) = Palette.cover(from: try twoColourPNG())
        try expect(colours[0].r > colours[0].b, "upper-left quadrant keeps the warm half")
        try expect(colours[1].r > colours[1].b, "upper-right quadrant keeps the warm half")
        try expect(colours[2].b > colours[2].r, "lower-left quadrant keeps the cool half")
        try expect(colours[3].b > colours[3].r, "lower-right quadrant keeps the cool half")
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

    private static func meshProperties() throws {
        let cover = CGRect(x: 100, y: 200, width: 64, height: 64)
        let field = MeshRenderer.fieldRect(cover: cover)
        try equal(field.width, MeshRenderer.fieldWidth, "shared field width")
        try equal(field.height, MeshRenderer.fieldHeight, "shared field height")
        try close(field.midX, cover.minX, "field centred on the cover anchor x", epsilon: 0.01)
        try close(field.midY, cover.minY, "field centred on the cover anchor y", epsilon: 0.01)

        guard let image = MeshRenderer.image(palette: Palette.neutral, flow: Flow()) else {
            throw Failure(message: "mesh image not generated")
        }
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
        var surface: Surface?
        var field: CGRect = .zero
        override func draw(_ rect: NSRect) {
            guard let ctx = NSGraphicsContext.current?.cgContext,
                  let image, let surface else { return }
            MeshRenderer.draw(image, surface: surface, field: field,
                              bounds: bounds, context: ctx)
        }
    }

    private static func meshOrientation() throws {
        let rect = CGRect(x: 10, y: 20, width: 400, height: 64)
        let surface = Surface(id: "probe", rect: rect, opacity: 1, role: .lead,
                              tint: .white, mesh: 1)
        let view = MeshProbeView(frame: NSRect(x: 0, y: 0, width: rect.width, height: rect.height))
        view.image = try twoColourCGImage()
        view.surface = surface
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
        try equal(value.lyrics?.lines.count, 1, "parsed lyric document")
        try equal(value.sample?.state, .playing, "playback state published")
    }
}
