import Foundation
import CoreGraphics

/// Only three things are persisted: the cover anchor, the bubble width, and
/// whether the overlay hides itself while a full-screen app (a game) is in
/// front. The Windows build also kept a legacy fixed-window origin/height
/// migration; there is no such window on macOS, so there is nothing to migrate.
public struct Config: Codable, Equatable {
    /// Cover top-left in AppKit's global bottom-left-origin point space.
    /// Storing a global point (rather than a screen-local one) lets the anchor
    /// move between displays without re-basing it.
    public var anchor: [CGFloat]?
    public var bubbleWidth: CGFloat
    /// Optional so that configs written before it existed keep working; a
    /// missing value means "on".
    public var hideInFullScreen: Bool?

    public var hidesInFullScreen: Bool { hideInFullScreen ?? true }

    public static let `default` = Config(anchor: nil, bubbleWidth: 400,
                                         hideInFullScreen: true)

    public static func directory() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let url = base.appendingPathComponent("amlyric", isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    public static func load(url: URL? = nil) -> Config {
        let url = url ?? directory().appendingPathComponent("config.json")
        guard let data = try? Data(contentsOf: url),
              var config = try? JSONDecoder().decode(Config.self, from: data)
        else { return .default }
        if !config.bubbleWidth.isFinite { config.bubbleWidth = 400 }
        config.bubbleWidth = min(max(config.bubbleWidth, 240), 600)
        config.anchor = config.anchor.flatMap { pair in
            guard pair.count == 2, pair.allSatisfy(\.isFinite) else { return nil }
            return pair
        }
        return config
    }

    public static func save(_ config: Config, url: URL? = nil) {
        let url = url ?? directory().appendingPathComponent("config.json")
        guard let data = try? JSONEncoder().encode(config) else { return }
        try? data.write(to: url, options: .atomic)
    }
}
