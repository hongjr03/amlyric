import Foundation

/// The current Apple Music track as reported by its **own scripting dictionary**.
/// `catalogID` comes from the track file's `cnID` atom when there is one; the
/// metadata fields are only used as a strictly verified fallback.
public struct TrackDescriptor: Equatable, Sendable {
    public var persistentID: String
    public var name: String
    public var artist: String
    public var album: String
    public var durationMs: Int
    public var catalogID: String?

    public init(persistentID: String, name: String, artist: String, album: String,
                durationMs: Int, catalogID: String?) {
        self.persistentID = persistentID
        self.name = name
        self.artist = artist
        self.album = album
        self.durationMs = durationMs
        self.catalogID = catalogID
    }
}

/// One official lyric TTML document already fetched and cached by Music.app.
public struct LyricAsset: Equatable, Sendable {
    public let catalogID: String
    public let name: String?
    public let artist: String?
    public let album: String?
    public let durationMs: Int?
    public let ttml: String
    public let modified: Date
    public let file: URL
}

public enum LyricMatch: Equatable, Sendable {
    /// The exact Adam ID from the current track's own `cnID` atom.
    case catalogID
    /// No local file: all four AppleScript metadata fields matched exactly one
    /// cached resource. Never a fuzzy search, never a title-only guess.
    case verifiedMetadata
}

/// Reads Music.app's own `NSURLCache` bodies.
///
/// Music.app caches the `syllable-lyrics` JSON responses it fetched for its
/// lyrics view under `~/Library/Caches/com.apple.Music/fsCachedData`. Each body
/// is a plain Apple Music API document containing the exact song id and TTML.
/// We only read regular files inside that directory; no network request, no
/// credential, no client UI automation, no SQLite schema dependency.
public final class ClientCache {
    public static let defaultRoot: URL = {
        // Diagnostic/testing hook only; production always reads the client's
        // own cache directory.
        if let override = ProcessInfo.processInfo.environment["AMLYRIC_CACHE_DIR"],
           !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        return FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Caches/com.apple.Music/fsCachedData", isDirectory: true)
    }()

    private static let maxFiles = 1500
    private static let maxFileBytes = 8 * 1024 * 1024
    private static let maxTTMLBytes = 4 * 1024 * 1024

    public let root: URL
    private var cachedIndex: [LyricAsset] = []
    private var indexedAt: Date = .distantPast
    private var directoryStamp: Date?

    public init(root: URL = ClientCache.defaultRoot) {
        self.root = root
    }

    /// Bounded rescan. The directory stamp keeps a playing track from hitting
    /// the filesystem every frame; `force` is used on track changes and retries.
    public func index(force: Bool = false) -> [LyricAsset] {
        let stamp = directoryModificationDate()
        if !force, stamp == directoryStamp,
           Date().timeIntervalSince(indexedAt) < 2 { return cachedIndex }
        var result: [LyricAsset] = []
        guard let entries = try? FileManager.default.contentsOfDirectory(
            at: root,
            includingPropertiesForKeys: [.contentModificationDateKey, .fileSizeKey, .isRegularFileKey],
            options: [.skipsHiddenFiles]
        ) else {
            cachedIndex = []
            indexedAt = Date()
            directoryStamp = stamp
            return []
        }
        for url in entries.prefix(Self.maxFiles) {
            guard let values = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey, .contentModificationDateKey]),
                  values.isRegularFile == true,
                  let size = values.fileSize, size > 2, size <= Self.maxFileBytes,
                  let data = try? Data(contentsOf: url, options: [.mappedIfSafe]),
                  data.first == UInt8(ascii: "{")
            else { continue }
            let modified = values.contentModificationDate ?? .distantPast
            result.append(contentsOf: assets(in: data, file: url, modified: modified))
        }
        cachedIndex = result
        indexedAt = Date()
        directoryStamp = stamp
        return result
    }

    /// Exact-ID match first; strict four-field metadata verification second.
    /// Apple's own request uses `filter[equivalents]`, so a client response may
    /// legitimately carry a different but equivalent catalogue id than the
    /// track file. Metadata verification still covers that case, and
    /// ambiguity remains a miss — a wrong song's lyrics are worse than none.
    public func asset(for track: TrackDescriptor, force: Bool = false) -> (LyricAsset, LyricMatch)? {
        let assets = index(force: force)
        if let id = track.catalogID, !id.isEmpty {
            let hits = assets.filter { $0.catalogID == id }
            if let newest = hits.max(by: { $0.modified < $1.modified }) {
                return (newest, .catalogID)
            }
        }
        let key = normalized(track.name) + "\u{1}" + normalized(track.artist)
            + "\u{1}" + normalized(track.album)
        var ids = Set<String>()
        var candidate: LyricAsset?
        for asset in assets {
            guard let name = asset.name, let artist = asset.artist, let album = asset.album,
                  let duration = asset.durationMs,
                  normalized(name) + "\u{1}" + normalized(artist) + "\u{1}" + normalized(album) == key,
                  abs(duration - track.durationMs) <= 1500
            else { continue }
            ids.insert(asset.catalogID)
            if candidate.map({ asset.modified > $0.modified }) ?? true { candidate = asset }
        }
        guard ids.count == 1, let candidate else { return nil }
        return (candidate, .verifiedMetadata)
    }

    /// Number of cached lyric documents, for `status` diagnostics only.
    public func assetCount() -> Int { index().count }

    private func normalized(_ value: String) -> String {
        value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    private func directoryModificationDate() -> Date? {
        try? root.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
    }

    private func assets(in data: Data, file: URL, modified: Date) -> [LyricAsset] {
        guard let json = try? JSONSerialization.jsonObject(with: data),
              let root = json as? [String: Any],
              let rows = root["data"] as? [[String: Any]]
        else { return [] }
        var out: [LyricAsset] = []
        for row in rows {
            let type = row["type"] as? String ?? ""
            let attrs = row["attributes"] as? [String: Any] ?? [:]
            if type == "songs" {
                // Shape A: song resources with an included relationship.
                let relationships = row["relationships"] as? [String: Any] ?? [:]
                let relation = relationships["syllable-lyrics"] as? [String: Any] ?? [:]
                let related = relation["data"] as? [[String: Any]] ?? []
                let songAttributes = attrs
                for lyric in related {
                    guard let ttml = ttml(from: lyric["attributes"] as? [String: Any] ?? [:]) else { continue }
                    let params = songAttributes["playParams"] as? [String: Any] ?? [:]
                    let id = (lyric["id"] as? String)
                        ?? (params["catalogId"] as? String)
                        ?? (row["id"] as? String)
                    guard let id = Self.catalogID(id), !id.isEmpty else { continue }
                    out.append(LyricAsset(
                        catalogID: id,
                        name: songAttributes["name"] as? String,
                        artist: songAttributes["artistName"] as? String,
                        album: songAttributes["albumName"] as? String,
                        durationMs: Self.millis(songAttributes["durationInMillis"]),
                        ttml: ttml, modified: modified, file: file))
                }
            } else if type == "syllable-lyrics" {
                // Shape B: a standalone lyric resource (the Windows cache shape).
                guard let ttml = ttml(from: attrs) else { continue }
                let params = attrs["playParams"] as? [String: Any] ?? [:]
                let id = (params["catalogId"] as? String) ?? (row["id"] as? String)
                guard let id = Self.catalogID(id), !id.isEmpty else { continue }
                out.append(LyricAsset(catalogID: id, name: nil, artist: nil, album: nil,
                                      durationMs: nil, ttml: ttml, modified: modified, file: file))
            }
        }
        return out
    }

    private func ttml(from attrs: [String: Any]) -> String? {
        for key in ["ttml", "ttmlLocalizations"] {
            guard let value = attrs[key] else { continue }
            if let string = value as? String, string.hasPrefix("<"), string.utf8.count <= Self.maxTTMLBytes {
                return string
            }
            if let map = value as? [String: Any] {
                let preferred = ["zh-Hans", "zh-Hans-CN", "zh-Hant", "en", "en-US"]
                for language in preferred + map.keys.sorted() {
                    if let nested = map[language] {
                        if let string = nested as? String, string.hasPrefix("<") { return string }
                        if let dict = nested as? [String: Any],
                           let string = dict["ttml"] as? String, string.hasPrefix("<") { return string }
                    }
                }
            }
            if let list = value as? [[String: Any]] {
                for entry in list {
                    if let string = entry["ttml"] as? String, string.hasPrefix("<") { return string }
                }
            }
        }
        return nil
    }

    private static func catalogID(_ raw: String?) -> String? {
        guard let raw, !raw.isEmpty, raw.utf8.count <= 32,
              raw.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }) else { return nil }
        return raw
    }

    private static func millis(_ raw: Any?) -> Int? {
        if let number = raw as? NSNumber { return number.intValue }
        if let string = raw as? String { return Int(string) }
        return nil
    }
}
