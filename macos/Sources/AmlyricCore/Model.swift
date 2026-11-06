import Foundation

/// Timed lyric model. Deliberately UI-independent: the same document can be
/// rendered by AppKit windows or inspected by `amlyric status`.
///
/// Ported from `crates/lyrics`, with one intentional difference: the Windows
/// model stores UTF-8 byte offsets into the line text. Swift strings are not
/// byte indexable, so a line is kept as an ordered list of `LyricPart`s and
/// highlighting is expressed in UTF-16 units. The display-level interpolation
/// within one timed span stays the same; no timing is invented.
public struct LyricPart: Equatable, Sendable {
    public let text: String
    /// `nil` for untimed text (plain text, whitespace between spans, `<br>`).
    public let beginMs: Int?
    public let endMs: Int?

    public init(text: String, beginMs: Int? = nil, endMs: Int? = nil) {
        self.text = text
        self.beginMs = beginMs
        self.endMs = endMs
    }

    public var timed: Bool { beginMs != nil && endMs != nil }
}

public struct LyricLine: Equatable, Sendable {
    public let beginMs: Int
    public let endMs: Int
    public let parts: [LyricPart]
    public let text: String
    public let translation: String?
    public let key: String
    public let agents: [String]
    public let isBackground: Bool
    public let background: [LyricLine]

    public init(
        beginMs: Int, endMs: Int, parts: [LyricPart], text: String,
        translation: String?, key: String, agents: [String],
        isBackground: Bool, background: [LyricLine]
    ) {
        self.beginMs = beginMs
        self.endMs = endMs
        self.parts = parts
        self.text = text
        self.translation = translation
        self.key = key
        self.agents = agents
        self.isBackground = isBackground
        self.background = background
    }

    public var hasWordTiming: Bool { parts.contains { $0.timed } }

    /// How many UTF-16 units of `text` are already sung, including the
    /// fractional progress through the span being sung. Matches the Windows
    /// `highlight_at` semantics: completed spans light up to their end, the
    /// active span fills gradually, gaps wait for the following span.
    public func sungUnits(at ms: Int) -> Double {
        guard hasWordTiming else {
            return ms >= beginMs ? Double(text.utf16.count) : 0
        }
        var offset = 0
        var completedEnd = 0
        for part in parts {
            let length = part.text.utf16.count
            if let begin = part.beginMs, let end = part.endMs {
                if ms < begin { return Double(completedEnd) }
                if ms < end {
                    let progress = Double(ms - begin) / Double(max(1, end - begin))
                    return Double(offset) + min(max(progress, 0), 1) * Double(length)
                }
                completedEnd = offset + length
            }
            offset += length
        }
        return Double(completedEnd)
    }
}

public struct Lyrics: Equatable, Sendable {
    public let lang: String
    /// Stable agent order: declared metadata first, then first appearance.
    public let agents: [String]
    public let lines: [LyricLine]

    public init(lang: String, agents: [String], lines: [LyricLine]) {
        self.lang = lang
        self.agents = agents
        self.lines = lines
    }

    public var quality: Quality {
        func word(_ line: LyricLine) -> Bool {
            line.hasWordTiming || line.background.contains(where: word)
        }
        return lines.contains(where: word) ? .word : .line
    }

    public var timedUnitCount: Int {
        func count(_ line: LyricLine) -> Int {
            line.parts.filter(\.timed).count
                + line.background.reduce(0) { $0 + count($1) }
        }
        return lines.reduce(0) { $0 + count($1) }
    }

    /// Every voice singing right now, with independent lifetimes. Instrumental
    /// gaps intentionally return no historical line.
    public func activeLines(at ms: Int) -> [ActiveLine] {
        var out: [ActiveLine] = []
        func visit(_ line: LyricLine, path: String, background: Bool) {
            if !line.text.isEmpty, line.beginMs <= ms, ms < line.endMs {
                out.append(ActiveLine(id: path, line: line, background: background))
            }
            for (index, bg) in line.background.enumerated() {
                visit(bg, path: "\(path).\(index)", background: true)
            }
        }
        for (index, line) in lines.enumerated() {
            visit(line, path: "\(index)", background: line.isBackground)
        }
        return out
    }
}

public struct ActiveLine: Equatable, Sendable {
    public let id: String
    public let line: LyricLine
    public let background: Bool
}

public enum Quality: String, Sendable {
    case line
    case word
}
