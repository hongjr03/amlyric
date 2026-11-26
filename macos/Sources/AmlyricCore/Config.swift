import Foundation
import CoreGraphics

public enum DockEdge: String, Codable, Equatable, Sendable {
    case left
    case right
}

/// Persisted overlay placement, bubble width, UI zoom scale, edge dock state,
/// and whether the overlay hides itself while a full-screen app is in front.
public struct Config: Codable, Equatable {
    public static let minUIScale: CGFloat = 0.75
    public static let maxUIScale: CGFloat = 1.60
    public static let uiScaleStep: CGFloat = 0.05

    /// Cover top-left in AppKit's global bottom-left-origin point space.
    /// Storing a global point (rather than a screen-local one) lets the anchor
    /// move between displays without re-basing it.
    public var anchor: [CGFloat]?
    public var bubbleWidth: CGFloat
    /// Optional so that configs written before it existed keep working; a
    /// missing value means "on".
    public var hideInFullScreen: Bool?
    public var uiScale: CGFloat?
    public var docked: DockEdge?

    public var hidesInFullScreen: Bool { hideInFullScreen ?? true }
    public var effectiveUIScale: CGFloat { uiScale ?? 1.0 }

    public static let `default` = Config(anchor: nil, bubbleWidth: 400,
                                         hideInFullScreen: true,
                                         uiScale: 1.0, docked: nil)

    public static func directory() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let url = base.appendingPathComponent("amlyric", isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    public static func sanitizeUIScale(_ value: CGFloat?) -> CGFloat {
        guard let value, value.isFinite else { return 1.0 }
        let rounded = (value * 20).rounded() / 20
        return min(max(rounded, minUIScale), maxUIScale)
    }

    public static func load(url: URL? = nil) -> Config {
        let url = url ?? directory().appendingPathComponent("config.json")
        guard let data = try? Data(contentsOf: url),
              var config = try? JSONDecoder().decode(Config.self, from: data)
        else { return .default }
        if !config.bubbleWidth.isFinite { config.bubbleWidth = 400 }
        config.bubbleWidth = min(max(config.bubbleWidth, 240), 600)
        config.uiScale = config.uiScale.map { sanitizeUIScale($0) }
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
