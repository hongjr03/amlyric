import Foundation
import AmlyricCore

/// `amlyric cache`: structure-only audit of the client's own cached lyric
/// assets. Prints ids, names, durations and parsed structure counts — never
/// lyric text, artwork bytes, URLs with query strings or credentials.
enum CacheCommand {
    static func run() {
        let cache = ClientCache()
        let assets = cache.index(force: true)
        var rows: [[String: Any]] = []
        var seen = Set<String>()
        for asset in assets.sorted(by: { $0.modified > $1.modified }) {
            let key = asset.catalogID + "|" + asset.file.lastPathComponent
            if !seen.insert(key).inserted { continue }
            let parsed = Lyrics(ttml: asset.ttml)
            rows.append([
                "catalog_id": asset.catalogID,
                "name": asset.name as Any? ?? NSNull(),
                "duration_ms": asset.durationMs as Any? ?? NSNull(),
                "ttml_bytes": asset.ttml.utf8.count,
                "parsed": parsed != nil,
                "lines": parsed?.lineCount as Any? ?? NSNull(),
                "timed_units": parsed?.timedUnitCount as Any? ?? NSNull(),
                "quality": parsed?.quality as Any? ?? NSNull(),
                // Furigana/readings are dropped today; this flag is how a song
                // that has them can be found in the first place.
                "ruby": Self.hasRuby(asset.ttml),
            ])
        }
        let payload: [String: Any] = ["root": cache.root.path, "assets": rows]
        guard let data = try? JSONSerialization.data(withJSONObject: payload,
                                                     options: [.sortedKeys, .prettyPrinted]),
              let text = String(data: data, encoding: .utf8) else { return }
        print(text)
    }

    private static func hasRuby(_ ttml: String) -> Bool {
        ["<ruby", "<rt", "<rb", "x-ruby", "x-furigana"].contains { ttml.contains($0) }
    }
}
