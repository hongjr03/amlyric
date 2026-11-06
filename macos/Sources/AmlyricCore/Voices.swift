import Foundation

/// Fixed, cover-derived tone for every singer in one document.
///
/// Keeps the Windows invariants (A/B/A stability, only genuinely co-singing
/// voices need contrast, one voice keeps the plain cover mesh) without its
/// 500-line exhaustive CIEDE2000 search: OKLab + a greedy max-min assignment
/// is enough for at most eight agents.
public struct VoiceTones: Equatable, Sendable {
    fileprivate var index: [String: Int] = [:]
    fileprivate var tones: [RGB] = []
    fileprivate var mesh: [CGFloat] = []
    public var monochrome = false

    public static let plain = VoiceTones()

    public func tone(_ agents: [String]) -> (RGB, CGFloat) {
        var colour = RGB(0, 0, 0)
        var scale: CGFloat = 0
        var count: CGFloat = 0
        for agent in agents {
            guard let slot = index[agent] else { continue }
            colour = RGB(colour.r + tones[slot].r, colour.g + tones[slot].g,
                         colour.b + tones[slot].b)
            scale += mesh[slot]
            count += 1
        }
        guard count > 0 else { return (.white, 1) }
        return (RGB(colour.r / count, colour.g / count, colour.b / count), scale / count)
    }
}

public enum Voices {
    private static let maxVoices = 8
    private static let meshLadder: [CGFloat] = [1.0, 0.82, 1.22, 0.92, 1.12, 0.76, 1.32, 0.88]

    public static func build(palette: [RGB], lyrics: Lyrics) -> VoiceTones {
        let agents = agentsOf(lyrics)
        guard agents.count >= 2 else { return .plain }
        let families = hueFamilies(palette)
        let monochrome = families.isEmpty
        let candidates = candidateTones(families, monochrome: monochrome)
        let pairs = coActivePairs(lyrics, agents: agents)
        let assignment = assign(candidates, count: agents.count, pairs: pairs)
        var result = VoiceTones()
        result.index = Dictionary(uniqueKeysWithValues: agents.enumerated().map { ($0.element, $0.offset) })
        result.tones = assignment.map { candidates[$0] }
        result.mesh = monochrome
            ? agents.indices.map { meshLadder[$0 % meshLadder.count] }
            : agents.map { _ in 1 }
        result.monochrome = monochrome
        return result
    }

    private static func agentsOf(_ lyrics: Lyrics) -> [String] {
        var agents = lyrics.agents
        func walk(_ lines: [LyricLine]) {
            for line in lines {
                for agent in line.agents where !agents.contains(agent) { agents.append(agent) }
                walk(line.background)
            }
        }
        walk(lyrics.lines)
        return Array(agents.prefix(maxVoices))
    }

    private static func coActivePairs(_ lyrics: Lyrics, agents: [String]) -> [(Int, Int)] {
        var spans: [(Int, Int, [String])] = []
        func collect(_ lines: [LyricLine]) {
            for line in lines {
                spans.append((line.beginMs, line.endMs, line.agents))
                collect(line.background)
            }
        }
        collect(lyrics.lines)
        spans.sort { $0.0 < $1.0 }
        var pairs: [(Int, Int)] = []
        for i in 0..<spans.count {
            for j in (i + 1)..<spans.count where spans[j].0 < spans[i].1 {
                for a in spans[i].2 {
                    for b in spans[j].2 where a != b {
                        guard let x = agents.firstIndex(of: a), let y = agents.firstIndex(of: b) else { continue }
                        let pair = (min(x, y), max(x, y))
                        if !pairs.contains(where: { $0 == pair }) { pairs.append(pair) }
                    }
                }
            }
        }
        return pairs
    }

    private static func hueFamilies(_ palette: [RGB]) -> [CGFloat] {
        var hues: [(CGFloat, CGFloat)] = []
        var chromaTotal: CGFloat = 0
        for colour in palette {
            let lab = okLab(colour)
            let chroma = sqrt(lab.1 * lab.1 + lab.2 * lab.2)
            chromaTotal += chroma
            if chroma >= 0.012 {
                var hue = atan2(lab.2, lab.1)
                if hue < 0 { hue += .pi * 2 }
                hues.append((hue, chroma))
            }
        }
        guard chromaTotal / CGFloat(max(1, palette.count)) >= 0.012, !hues.isEmpty else { return [] }
        return hues.sorted { $0.1 > $1.1 }.prefix(4).map(\.0)
    }

    private static func candidateTones(_ families: [CGFloat], monochrome: Bool) -> [RGB] {
        if monochrome {
            return (0..<maxVoices).map { okLabToRGB(l: 0.20 + 0.24 * CGFloat($0) / 7, a: 0, b: 0) }
        }
        if families.count >= 2 {
            var tones: [RGB] = []
            for hue in families.prefix(4) {
                tones.append(okLabToRGB(l: 0.32, c: 0.075, hue: hue - 0.10))
                tones.append(okLabToRGB(l: 0.41, c: 0.055, hue: hue + 0.10))
            }
            while tones.count < maxVoices {
                let index = tones.count
                tones.append(okLabToRGB(l: 0.24 + 0.20 * CGFloat(index % 4) / 3,
                                        c: 0.070, hue: families[index % families.count]))
            }
            return Array(tones.prefix(maxVoices))
        }
        return (0..<maxVoices).map { index in
            let t = CGFloat(index) / 7
            return okLabToRGB(l: 0.26 + 0.18 * t, c: 0.085 - 0.030 * t, hue: families[0])
        }
    }

    private static func assign(_ candidates: [RGB], count: Int, pairs: [(Int, Int)]) -> [Int] {
        let labs = candidates.map(okLab)
        func distance(_ a: (CGFloat, CGFloat, CGFloat), _ b: (CGFloat, CGFloat, CGFloat)) -> CGFloat {
            let dl = a.0 - b.0, da = a.1 - b.1, db = a.2 - b.2
            return sqrt(dl * dl * 4 + da * da + db * db)
        }
        var slots: [Int] = []
        for voice in 0..<min(count, candidates.count) {
            let neighbours = slots.indices.filter { slot in
                pairs.contains { $0 == (min(slot, voice), max(slot, voice)) }
            }
            let relevant = neighbours.isEmpty ? Array(slots.indices) : neighbours
            var best = 0
            var bestScore = -CGFloat.greatestFiniteMagnitude
            for candidate in candidates.indices where !slots.contains(candidate) {
                let score = relevant.isEmpty ? 0 : relevant.map { slot in
                    distance(labs[candidate], labs[slots[slot]])
                }.min() ?? 0
                if score > bestScore { bestScore = score; best = candidate }
            }
            slots.append(best)
        }
        return slots
    }

    // MARK: OKLab

    private static func linear(_ value: CGFloat) -> CGFloat {
        value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
    }

    private static func gamma(_ value: CGFloat) -> CGFloat {
        value <= 0.0031308 ? 12.92 * value : 1.055 * pow(value, 1 / 2.4) - 0.055
    }

    private static func okLab(_ colour: RGB) -> (CGFloat, CGFloat, CGFloat) {
        let r = linear(colour.r), g = linear(colour.g), b = linear(colour.b)
        func cubeRoot(_ value: CGFloat) -> CGFloat { CGFloat(cbrt(Double(value))) }
        let l = cubeRoot(0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b)
        let m = cubeRoot(0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b)
        let s = cubeRoot(0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b)
        return (0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
                1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
                0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s)
    }

    private static func okLabToRGB(l: CGFloat, a: CGFloat, b: CGFloat) -> RGB {
        okLabToRGB(l: l, c: sqrt(a * a + b * b), hue: atan2(b, a))
    }

    private static func okLabToRGB(l: CGFloat, c: CGFloat, hue: CGFloat) -> RGB {
        let a = c * cos(hue), b = c * sin(hue)
        let ll = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b
        let mm = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b
        let ss = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b
        let l3 = ll * ll * ll, m3 = mm * mm * mm, s3 = ss * ss * ss
        let r = +4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3
        let g = -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3
        let bl = -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3
        return RGB(min(max(gamma(r), 0), 1), min(max(gamma(g), 0), 1), min(max(gamma(bl), 0), 1))
    }
}
