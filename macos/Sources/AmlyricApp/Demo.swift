import AppKit
import CoreGraphics
import AmlyricCore

/// Synthetic desktop fixture, equivalent to the Windows `AMLYRIC_UI_SCENE`
/// screenshot tests. No Apple Music state is read or changed.
enum Demo {
    static func state() -> PlaybackViewState {
        let xml = """
        <tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xml:lang="zh-Hans"><head><metadata><ttm:agent xml:id="v1"/><ttm:agent xml:id="v2"/></metadata></head><body>
        <p begin="0" end="8" itunes:key="L1" ttm:agent="v1"><span begin="0" end="2">沿着灯火 </span><span begin="2" end="5">穿过这座城市</span><span begin="5" end="8">慢慢走向远方</span><span ttm:role="x-bg" ttm:agent="v2" begin="2" end="8"><span begin="2" end="8">轻轻回应，在你的身旁</span></span></p>
        <p begin="2" end="8" itunes:key="L2" ttm:agent="v2"><span begin="2" end="8">We find our way through the quiet night</span></p>
        </body></tt>
        """
        var lyrics = TTML.parse(xml)
        // Synthetic translation, matching the Windows fixture scenes.
        if let first = lyrics?.lines.first {
            var lines = lyrics!.lines
            lines[0] = LyricLine(beginMs: first.beginMs, endMs: first.endMs,
                                 parts: first.parts, text: first.text,
                                 translation: "Follow the lights, slowly into the distance",
                                 key: first.key, agents: first.agents,
                                 isBackground: first.isBackground,
                                 background: first.background)
            lyrics = Lyrics(lang: lyrics!.lang, agents: lyrics!.agents, lines: lines)
        }
        let artwork = gradientCover()
        let track = TrackInfo(persistentID: "demo", name: "合成场景", artist: "amlyric",
                              album: "demo", durationSeconds: 12, fileURL: nil,
                              artworkData: artwork,
                              descriptor: TrackDescriptor(persistentID: "demo", name: "合成场景",
                                                          artist: "amlyric", album: "demo",
                                                          durationMs: 12_000, catalogID: "0"))
        let sample = FastSample(positionSeconds: 3.5, state: .paused,
                                persistentID: "demo", sampledAt: nowSeconds())
        return PlaybackViewState(phase: .ready, trackKey: "demo", sample: sample,
                                 track: track, lyrics: lyrics, lyricMatch: .catalogID,
                                 lyricSource: "demo", unavailableReason: nil)
    }

    /// Full live pipeline with a deterministic source: Apple Events are the
    /// only substitute. Everything else — cache lookup, TTML parsing, clock,
    /// layout and windows — is production code. Useful for desktop validation.
    static func makeController() -> PlaybackController {
        let directory = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("amlyric-pipeline-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let ttml = """
        <tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata" itunes:timing="Word" xml:lang="en"><head><metadata><ttm:agent xml:id="v1"/></metadata></head><body>
        <p begin="0" end="8" itunes:key="L1" ttm:agent="v1"><span begin="0" end="2">沿着灯火 </span><span begin="2" end="5">穿过这座城市</span><span begin="5" end="8">慢慢走向远方</span></p>
        <p begin="2" end="8" itunes:key="L2" ttm:agent="v1">Another voice joins the quiet night</p>
        </body></tt>
        """
        let response: [String: Any] = ["data": [[
            "id": "999000123", "type": "songs",
            "attributes": ["name": "管道场景", "artistName": "amlyric",
                            "albumName": "pipeline", "durationInMillis": 12_000,
                            "playParams": ["catalogId": "999000123"]],
            "relationships": ["syllable-lyrics": ["data": [[
                "id": "999000123", "type": "syllable-lyrics",
                "attributes": ["ttmlLocalizations": ttml],
            ]]]],
        ]]]
        if let data = try? JSONSerialization.data(withJSONObject: response) {
            try? data.write(to: directory.appendingPathComponent("response.json"))
        }
        return PlaybackController(source: PipelineSource(),
                                  cache: ClientCache(root: directory))
    }

    private final class PipelineSource: MusicSource {
        func isRunning() -> Bool { true }
        func fastSample() throws -> FastSample {
            FastSample(positionSeconds: 3.5, state: .playing, persistentID: "pipeline",
                       sampledAt: nowSeconds())
        }
        func trackInfo(persistentID: String) throws -> TrackInfo {
            let descriptor = TrackDescriptor(persistentID: persistentID, name: "管道场景",
                                             artist: "amlyric", album: "pipeline",
                                             durationMs: 12_000, catalogID: "999000123")
            return TrackInfo(persistentID: persistentID, name: descriptor.name,
                             artist: descriptor.artist, album: descriptor.album,
                             durationSeconds: 12, fileURL: nil,
                             artworkData: gradientCover(), descriptor: descriptor)
        }
        func artworkData() -> Data? { gradientCover() }
    }

    private static func gradientCover() -> Data? {
        let size = 128
        let image = NSImage(size: NSSize(width: size, height: size))
        image.lockFocus()
        for y in 0..<size {
            for x in 0..<size {
                NSColor(calibratedRed: CGFloat(50 + x) / 255,
                        green: CGFloat(35 + y) / 255,
                        blue: CGFloat(90 + x / 2) / 255, alpha: 1).setFill()
                NSRect(x: x, y: y, width: 1, height: 1).fill()
            }
        }
        image.unlockFocus()
        guard let tiff = image.tiffRepresentation,
              let rep = NSBitmapImageRep(data: tiff) else { return nil }
        return rep.representation(using: .png, properties: [:])
    }
}
