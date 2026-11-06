import Foundation
import CoreGraphics

public struct Direction: Equatable, Sendable {
    public var right: Bool
    public var bottom: Bool

    public init(right: Bool = false, bottom: Bool = true) {
        self.right = right
        self.bottom = bottom
    }

    /// `area` uses the same top-left origin as the cover anchor.
    public static func at(_ point: CGPoint, area: CGRect) -> Direction {
        Direction(right: point.x > area.midX, bottom: point.y > area.midY)
    }
}

public struct Placement: Equatable, Sendable {
    /// Top-left of the reference 64pt cover, in top-left-origin screen points.
    public var anchor: CGPoint
    public var direction: Direction

    public init(anchor: CGPoint, direction: Direction) {
        self.anchor = anchor
        self.direction = direction
    }

    public var cover: CGRect {
        CGRect(x: anchor.x, y: anchor.y, width: Layout.COVER, height: Layout.COVER)
    }
}

public struct Surface: Equatable, Sendable {
    public let id: String
    public var rect: CGRect
    public var opacity: CGFloat
    public var role: Role
    public var tint: RGB
    public var mesh: CGFloat
    public var content: TextContent?

    public init(id: String, rect: CGRect, opacity: CGFloat, role: Role,
                tint: RGB = .white, mesh: CGFloat = 1, content: TextContent? = nil) {
        self.id = id
        self.rect = rect
        self.opacity = opacity
        self.role = role
        self.tint = tint
        self.mesh = mesh
        self.content = content
    }
}

public struct Scene: Equatable, Sendable {
    public var cover: CGRect
    public var surfaces: [Surface]

    public init(cover: CGRect, surfaces: [Surface] = []) {
        self.cover = cover
        self.surfaces = surfaces
    }

    public func hit(_ point: CGPoint) -> Bool {
        if rounded(cover, contains: point) { return true }
        return surfaces.contains { $0.opacity > 0.01 && rounded($0.rect, contains: point) }
    }
}

private func rounded(_ rect: CGRect, contains point: CGPoint) -> Bool {
    guard rect.contains(point) else { return false }
    let radius = min(Layout.RADIUS, rect.width / 2, rect.height / 2)
    let center = CGPoint(
        x: min(max(point.x, rect.minX + radius), rect.maxX - radius),
        y: min(max(point.y, rect.minY + radius), rect.maxY - radius))
    let dx = point.x - center.x, dy = point.y - center.y
    return dx * dx + dy * dy <= radius * radius
}

public enum Layout {
    public static let COVER: CGFloat = 64
    public static let RADIUS: CGFloat = 14
    public static let HORIZONTAL: CGFloat = 14
    public static let VERTICAL: CGFloat = 8
    public static let RELATED_GAP: CGFloat = 4
    public static let GROUP_GAP: CGFloat = 10
    public static let hold: TimeInterval = 0.240
    public static let exit: TimeInterval = 0.180
}

private func ease(_ value: CGFloat) -> CGFloat {
    let x = min(max(value, 0), 1)
    return x * x * (3 - 2 * x)
}

private struct Voice {
    let id: String
    let line: LyricLine
    let background: Bool
    let parent: String?
    let tint: RGB
    let mesh: CGFloat
}

private struct TextSpec {
    var string: String
    var size: CGFloat
    var bold: Bool
    var role: Role
    var right: Bool
    var bubbleSize: CGSize
}

private struct Prepared {
    var original: TextSpec
    var translation: TextSpec?
    var size: CGSize
}

private final class Entry {
    var prepared: Prepared
    var position: CGPoint = .zero
    var target: CGPoint = .zero
    var placed = false
    var appeared: TimeInterval
    var retired: TimeInterval?
    var opacity: CGFloat = 0

    init(prepared: Prepared, appeared: TimeInterval) {
        self.prepared = prepared
        self.appeared = appeared
    }
}

/// Pure geometry + presentation state. It never touches a window: the caller
/// reconciles the returned `Scene` against a pool of small NSWindows.
public final class LayoutEngine {
    private var lyrics: Lyrics?
    private var tones = VoiceTones.plain
    private var voices: [Voice] = []
    private var voiceByID: [String: Voice] = [:]
    private var entries: [String: Entry] = [:]
    private var width: CGFloat = 400
    private var right = false
    private var measurer: TextMeasuring = AppKitTextMeasurer()
    private var lastMs: Int?
    private var frameAt: TimeInterval = 0
    private var lastAnchor: CGPoint?

    public init() {}

    public func setDocument(_ lyrics: Lyrics, tones: VoiceTones) {
        self.lyrics = lyrics
        self.tones = tones
        voices = flatten(lyrics, tones)
        voiceByID = Dictionary(uniqueKeysWithValues: voices.map { ($0.id, $0) })
        entries = [:]
        lastMs = nil
        lastAnchor = nil
        frameAt = 0
    }

    public func clear() {
        lyrics = nil
        voices = []
        voiceByID = [:]
        entries = [:]
        lastMs = nil
        lastAnchor = nil
    }

    public func configure(width: CGFloat, right: Bool, measurer: TextMeasuring) {
        let changed = self.width != width || self.right != right
        self.width = width
        self.right = right
        self.measurer = measurer
        if changed {
            for (id, entry) in entries {
                guard let voice = voiceByID[id] else { continue }
                entry.prepared = prepare(voice, width: width, right: right, measurer: measurer)
            }
        }
    }

    public func activity(at ms: Int) -> CGFloat {
        guard let lyrics else { return 0 }
        var value: CGFloat = 0
        for active in lyrics.activeLines(at: ms) {
            value += active.background ? 0.12 : 0.3
        }
        return min(value, 1)
    }

    /// Advances one frame and returns the visible surfaces.
    public func update(ms: Int, now: TimeInterval,
                       placement: Placement, reduced: Bool) -> Scene {
        let scene = Scene(cover: placement.cover)
        guard let lyrics else { return scene }

        if let previous = lastAnchor {
            let delta = CGPoint(x: placement.anchor.x - previous.x,
                                y: placement.anchor.y - previous.y)
            for entry in entries.values {
                entry.position = CGPoint(x: entry.position.x + delta.x, y: entry.position.y + delta.y)
                entry.target = CGPoint(x: entry.target.x + delta.x, y: entry.target.y + delta.y)
            }
        }
        lastAnchor = placement.anchor
        let dt = frameAt == 0 ? 0 : min(max(now - frameAt, 0), 0.1)
        frameAt = now
        let seek = lastMs.map { last in
            ms < last - 100 || Double(ms - last) > Double(dt) * 1000 + 500
        } ?? false
        lastMs = ms
        if seek { entries = [:] }

        let active = Set(lyrics.activeLines(at: ms).map(\.id))
        for voice in voices where !voice.line.text.isEmpty {
            if active.contains(voice.id) {
                if entries[voice.id] == nil {
                    entries[voice.id] = Entry(
                        prepared: prepare(voice, width: width, right: right, measurer: measurer),
                        appeared: (seek || reduced) ? now - 1 : now)
                }
                entries[voice.id]?.retired = nil
            } else if let entry = entries[voice.id], entry.retired == nil {
                let lateness = min(Layout.hold + Layout.exit,
                                   Double(max(0, ms - voice.line.endMs)) / 1000)
                entry.retired = now - lateness
            }
        }
        entries = entries.filter { _, entry in
            guard let retired = entry.retired else { return true }
            return now - retired < Layout.hold + (reduced ? 0 : Layout.exit)
        }

        let ordered = order()
        let response: CGFloat = (seek || reduced) ? 1 : 1 - exp(-CGFloat(dt) * 20)
        let cover = placement.cover
        let edge = right ? cover.minX - Layout.HORIZONTAL : cover.maxX + Layout.HORIZONTAL
        let baseline = placement.anchor.y + (placement.direction.bottom ? Layout.COVER : 0)
        var cursor: CGFloat?
        var surfaces: [Surface] = []

        for (slot, id) in ordered.enumerated() {
            guard let entry = entries[id], let voice = voiceByID[id] else { continue }
            let prepared = entry.prepared
            let size = prepared.size
            let x = right ? edge - size.width : edge
            let translationHeight = prepared.translation.map { $0.bubbleSize.height + Layout.RELATED_GAP } ?? 0
            let y: CGFloat
            if let cursor {
                y = placement.direction.bottom ? cursor - size.height : cursor
            } else if placement.direction.bottom {
                y = baseline - prepared.original.bubbleSize.height
            } else {
                y = baseline - translationHeight
            }
            entry.target = CGPoint(x: x, y: y)

            let leave: CGFloat = entry.retired.map { retired in
                ease(CGFloat(max(0, now - retired - Layout.hold)) / CGFloat(Layout.exit))
            } ?? 0
            entry.target.y += (placement.direction.bottom ? -9 : 9) * leave
            if !entry.placed {
                entry.position = CGPoint(x: entry.target.x + (right ? 14 : -14), y: entry.target.y)
                entry.placed = true
            }
            if seek || reduced {
                entry.position = entry.target
            } else {
                entry.position = CGPoint(
                    x: entry.position.x + (entry.target.x - entry.position.x) * response,
                    y: entry.position.y + (entry.target.y - entry.position.y) * response)
            }
            entry.opacity = entry.retired == nil
                ? ease(CGFloat(now - entry.appeared) / 0.24)
                : 1 - leave

            let original = prepared.original
            let originalX = right ? size.width - original.bubbleSize.width : 0
            let originalY = placement.direction.bottom ? 0 : translationHeight
            let originalRect = CGRect(origin: CGPoint(x: entry.position.x + originalX,
                                                      y: entry.position.y + originalY),
                                      size: original.bubbleSize)
            surfaces.append(Surface(
                id: "\(id):original", rect: originalRect, opacity: entry.opacity,
                role: voice.background ? .backing : .lead,
                tint: voice.tint, mesh: voice.mesh,
                content: TextContent(string: original.string, size: original.size,
                                     bold: original.bold, role: voice.background ? .backing : .lead,
                                     sungUnits: voice.line.sungUnits(at: ms), right: right)))

            if let translation = prepared.translation {
                let tx = right ? size.width - translation.bubbleSize.width : 0
                let ty = placement.direction.bottom
                    ? original.bubbleSize.height + Layout.RELATED_GAP : 0
                surfaces.append(Surface(
                    id: "\(id):translation",
                    rect: CGRect(origin: CGPoint(x: entry.position.x + tx,
                                                 y: entry.position.y + ty),
                                 size: translation.bubbleSize),
                    opacity: entry.opacity, role: .translation,
                    tint: voice.tint, mesh: voice.mesh,
                    content: TextContent(string: translation.string, size: translation.size,
                                         bold: false, role: .translation, right: right)))
            }

            let next = ordered.dropFirst(slot + 1).first.flatMap { voiceByID[$0] }
            let related = next.map { nextVoice in
                nextVoice.parent == id || (voice.parent != nil && voice.parent == nextVoice.parent)
            } ?? false
            let gap = related ? Layout.RELATED_GAP : Layout.GROUP_GAP
            cursor = placement.direction.bottom ? y - gap : y + size.height + gap
        }
        return Scene(cover: cover, surfaces: surfaces)
    }

    private func order() -> [String] {
        var leads = entries.keys.filter { voiceByID[$0]?.background == false }
        leads.sort { lhs, rhs in
            let l = voiceByID[lhs]?.line.beginMs ?? 0
            let r = voiceByID[rhs]?.line.beginMs ?? 0
            return l == r ? lhs > rhs : l > r
        }
        var ordered: [String] = []
        for lead in leads {
            ordered.append(lead)
            ordered.append(contentsOf: entries.keys.filter { voiceByID[$0]?.parent == lead }
                .sorted())
        }
        for id in entries.keys.sorted() where !ordered.contains(id) { ordered.append(id) }
        return ordered
    }

    private func prepare(_ voice: Voice, width: CGFloat, right: Bool,
                         measurer: TextMeasuring) -> Prepared {
        let line = voice.line
        let contentWidth = max(160, width - Layout.HORIZONTAL * 2)
        let originalSize: CGFloat = voice.background ? 18 : 29
        let translationSize: CGFloat = voice.background ? 12 : 14
        let originalRole: Role = voice.background ? .backing : .lead

        let originalContent = TextContent(string: line.text, size: originalSize,
                                          bold: !voice.background, role: originalRole,
                                          right: right)
        let originalMeasured = measurer.measure(originalContent, width: contentWidth)
        let originalBubble = CGSize(
            width: ceil(originalMeasured.width + Layout.HORIZONTAL * 2),
            height: ceil(max(originalMeasured.height + Layout.VERTICAL * 2,
                            voice.background ? 0 : Layout.COVER)))

        var translation: TextSpec?
        if let text = line.translation, !text.isEmpty {
            let content = TextContent(string: text, size: translationSize,
                                      bold: false, role: .translation, right: right)
            let measured = measurer.measure(content, width: contentWidth)
            translation = TextSpec(string: text, size: translationSize, bold: false,
                                   role: .translation, right: right,
                                   bubbleSize: CGSize(width: ceil(measured.width + Layout.HORIZONTAL * 2),
                                                      height: ceil(measured.height + Layout.VERTICAL * 2)))
        }
        let height = originalBubble.height
            + (translation.map { $0.bubbleSize.height + Layout.RELATED_GAP } ?? 0)
        return Prepared(
            original: TextSpec(string: line.text, size: originalSize,
                               bold: !voice.background, role: originalRole,
                               right: right, bubbleSize: originalBubble),
            translation: translation,
            size: CGSize(width: max(originalBubble.width, translation?.bubbleSize.width ?? 0),
                         height: height))
    }

    private func flatten(_ lyrics: Lyrics, _ tones: VoiceTones) -> [Voice] {
        var out: [Voice] = []
        func collect(_ lines: [LyricLine], prefix: String?, parent: String?,
                     inheritedBackground: Bool) {
            for (index, line) in lines.enumerated() {
                let id = prefix.map { "\($0).\(index)" } ?? "\(index)"
                let background = inheritedBackground || line.isBackground
                let (tint, mesh) = tones.tone(line.agents)
                out.append(Voice(id: id, line: line, background: background,
                                 parent: parent, tint: tint, mesh: mesh))
                collect(line.background, prefix: id,
                        parent: background ? parent : id,
                        inheritedBackground: true)
            }
        }
        collect(lyrics.lines, prefix: nil, parent: nil, inheritedBackground: false)
        return out
    }
}
