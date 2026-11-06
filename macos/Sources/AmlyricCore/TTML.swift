import Foundation

/// Apple TTML parser. Uses Foundation's `XMLParser` instead of a hand-rolled
/// byte scanner: entity handling, CDATA, namespaces and UTF-8 come from the
/// system. Behaviour mirrors `crates/lyrics/src/ttml.rs` — mixed text, real
/// word timing, agents, translations and backing vocals are preserved; broken
/// timing is rejected rather than silently rendered at t=0.
public enum TTML {

    // MARK: - Time

    /// Decimal seconds, `mm:ss`, `hh:mm:ss`, or TTML `s`/`ms` offsets.
    public static func parseTime(_ raw: String) -> Int? {
        func seconds(_ value: Substring) -> Int? {
            let pieces = value.split(separator: ".", maxSplits: 1, omittingEmptySubsequences: false)
            let whole = pieces[0]
            let frac = pieces.count == 2 ? pieces[1] : ""
            guard !whole.isEmpty,
                  whole.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }),
                  frac.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }),
                  let wholeValue = Int(whole)
            else { return nil }
            let (millis, overflow) = wholeValue.multipliedReportingOverflow(by: 1000)
            guard !overflow else { return nil }
            var fraction = 0
            let scales = [100, 10, 1]
            for (index, byte) in frac.utf8.prefix(3).enumerated() {
                fraction += Int(byte - 48) * scales[index]
            }
            let (result, addOverflow) = millis.addingReportingOverflow(fraction)
            return addOverflow ? nil : result
        }

        var value = raw.trimmingCharacters(in: .whitespaces)[...]
        if value.hasSuffix("ms") {
            let number = value.dropLast(2)
            guard number.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }), let ms = Int(number), ms >= 0 else {
                return nil
            }
            return ms
        }
        if value.hasSuffix("s") { value = value.dropLast() }
        let parts = value.split(separator: ":", omittingEmptySubsequences: false)
        guard !parts.isEmpty, parts.count <= 3, let last = parts.last, let tail = seconds(last) else {
            return nil
        }
        if parts.count > 1 {
            guard tail < 60_000 else { return nil }
            for part in parts.dropLast() {
                guard !part.isEmpty, part.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }) else { return nil }
            }
            if parts.count == 3, let minutes = Int(parts[1]), minutes >= 60 { return nil }
        }
        var result = tail
        if parts.count == 2 {
            guard let minutes = Int(parts[0]) else { return nil }
            let (scaled, overflow) = minutes.multipliedReportingOverflow(by: 60_000)
            guard !overflow else { return nil }
            let (sum, addOverflow) = scaled.addingReportingOverflow(result)
            guard !addOverflow else { return nil }
            result = sum
        } else if parts.count == 3 {
            guard let hours = Int(parts[0]), let minutes = Int(parts[1]) else { return nil }
            let (h, o1) = hours.multipliedReportingOverflow(by: 3_600_000)
            let (m, o2) = minutes.multipliedReportingOverflow(by: 60_000)
            guard !o1, !o2 else { return nil }
            let (hm, o3) = h.addingReportingOverflow(m)
            let (sum, o4) = hm.addingReportingOverflow(result)
            guard !o3, !o4 else { return nil }
            result = sum
        }
        return result >= 0 ? result : nil
    }

    // MARK: - XML tree

    private final class Node {
        let name: String
        let attrs: [String: String]
        var children: [Content] = []

        init(name: String, attrs: [String: String]) {
            self.name = localName(name)
            self.attrs = attrs
        }

        func attr(_ key: String) -> String? {
            if let exact = attrs[key] { return exact }
            for (candidate, value) in attrs where localName(candidate) == key {
                return value
            }
            return nil
        }

        var text: String {
            children.map { content in
                switch content {
                case .text(let value): return value
                case .element(let node): return node.text
                }
            }.joined()
        }
    }

    private enum Content {
        case text(String)
        case element(Node)
    }

    private static func localName(_ value: String) -> String {
        value.split(separator: ":", omittingEmptySubsequences: false).last.map(String.init) ?? value
    }

    private final class TreeBuilder: NSObject, XMLParserDelegate {
        var stack: [Node] = [Node(name: "root", attrs: [:])]
        var failed = false

        func parser(_ parser: XMLParser, didStartElement elementName: String, namespaceURI: String?,
                    qualifiedName qName: String?, attributes attributeDict: [String: String] = [:]) {
            guard !failed, stack.count < 128 else { failed = true; return }
            stack.append(Node(name: elementName, attrs: attributeDict))
        }

        func parser(_ parser: XMLParser, didEndElement elementName: String, namespaceURI: String?,
                    qualifiedName qName: String?) {
            guard !failed, stack.count > 1 else { failed = true; return }
            let node = stack.removeLast()
            stack[stack.count - 1].children.append(.element(node))
        }

        func parser(_ parser: XMLParser, foundCharacters string: String) {
            guard !failed else { return }
            stack[stack.count - 1].children.append(.text(string))
        }

        func parser(_ parser: XMLParser, foundCDATA CDATABlock: Data) {
            guard !failed, let text = String(data: CDATABlock, encoding: .utf8) else { return }
            stack[stack.count - 1].children.append(.text(text))
        }

        func parser(_ parser: XMLParser, parseErrorOccurred parseError: Error) { failed = true }
    }

    private static func document(_ xml: String) -> Node? {
        guard xml.utf8.count <= 8 * 1024 * 1024 else { return nil }
        let parser = XMLParser(data: Data(xml.utf8))
        parser.shouldProcessNamespaces = true
        parser.shouldResolveExternalEntities = false
        // NSXMLParser.delegate is weak; the builder must outlive `parse()`.
        let builder = TreeBuilder()
        parser.delegate = builder
        guard parser.parse(), !builder.failed, builder.stack.count == 1 else { return nil }
        let elements = builder.stack[0].children.compactMap { content -> Node? in
            switch content {
            case .element(let node): return node
            case .text(let text): return text.trimmingCharacters(in: .whitespaces).isEmpty ? nil : Node(name: "invalid", attrs: [:])
            }
        }
        guard elements.count == 1, elements[0].name == "tt" else { return nil }
        return elements[0]
    }

    // MARK: - Timing

    private static func bounds(_ node: Node, inherited: (Int, Int)?) -> (Int, Int)? {
        let begin: Int
        if let raw = node.attr("begin") {
            guard let value = parseTime(raw) else { return nil }
            begin = value
        } else if let inherited {
            begin = inherited.0
        } else { return nil }

        let end: Int
        if let raw = node.attr("end") {
            guard let value = parseTime(raw) else { return nil }
            end = value
        } else if let raw = node.attr("dur"), let duration = parseTime(raw) {
            let (value, overflow) = begin.addingReportingOverflow(duration)
            guard !overflow else { return nil }
            end = value
        } else if let inherited {
            end = inherited.1
        } else { return nil }
        return end > begin ? (begin, end) : nil
    }

    private static func validateTimes(_ node: Node, inherited: (Int, Int)?) -> Bool {
        let here: (Int, Int)?
        if ["begin", "end", "dur"].contains(where: { node.attr($0) != nil }) {
            guard let value = bounds(node, inherited: inherited) else { return false }
            here = value
        } else {
            here = inherited
        }
        for case .element(let child) in node.children {
            if !validateTimes(child, inherited: here) { return false }
        }
        return true
    }

    // MARK: - Lines

    private struct Draft {
        var parts: [LyricPart] = []
        var text = ""
        var background: [LyricLine] = []
    }

    private static func append(_ node: Node, timing: (Int, Int)?, draft: inout Draft,
                               lineBegin: Int, lineEnd: Int, preserve inheritedPreserve: Bool,
                               agents: [String]) -> Bool {
        let preserve = node.attr("space").map { $0 == "preserve" } ?? inheritedPreserve

        func push(_ raw: String, timing: (Int, Int)?, literal: Bool = false) {
            var fragment = ""
            if literal {
                fragment = raw
            } else {
                for character in raw {
                    if !preserve, character == " " || character == "\t" || character == "\r" || character == "\n" {
                        if !(draft.text + fragment).hasSuffix(" ") { fragment.append(" ") }
                    } else {
                        fragment.append(character)
                    }
                }
            }
            guard !fragment.isEmpty else { return }
            draft.text.append(fragment)
            let part = LyricPart(text: fragment,
                                 beginMs: timing?.0, endMs: timing?.1)
            if let last = draft.parts.last,
               last.beginMs == part.beginMs, last.endMs == part.endMs {
                draft.parts[draft.parts.count - 1] = LyricPart(
                    text: last.text + fragment,
                    beginMs: last.beginMs, endMs: last.endMs)
            } else {
                draft.parts.append(part)
            }
        }

        for content in node.children {
            switch content {
            case .text(let raw):
                push(raw, timing: timing)
            case .element(let child):
                if child.attr("role") == "x-bg" {
                    if let bg = buildLine(child, inherited: (lineBegin, lineEnd),
                                          preserve: preserve, agents: agents) {
                        draft.background.append(bg)
                    }
                } else if child.name == "br" {
                    push("\n", timing: nil, literal: true)
                } else {
                    let childTiming: (Int, Int)?
                    if ["begin", "end", "dur"].contains(where: { child.attr($0) != nil }) {
                        guard let value = bounds(child, inherited: timing ?? (lineBegin, lineEnd)) else {
                            return false
                        }
                        childTiming = value
                    } else {
                        childTiming = timing
                    }
                    if !append(child, timing: childTiming, draft: &draft,
                               lineBegin: lineBegin, lineEnd: lineEnd,
                               preserve: preserve, agents: agents) { return false }
                }
            }
        }
        return true
    }

    private static func buildLine(_ node: Node, inherited: (Int, Int)?,
                                  preserve inheritedPreserve: Bool,
                                  agents: [String]) -> LyricLine? {
        guard let (beginMs, endMs) = bounds(node, inherited: inherited) else { return nil }
        let preserve = node.attr("space").map { $0 == "preserve" } ?? inheritedPreserve
        let lineAgents = node.attr("agent").map { $0.split(whereSeparator: \.isWhitespace).map(String.init) } ?? agents
        let isBackground = node.attr("role") == "x-bg"

        var draft = Draft()
        guard append(node, timing: nil, draft: &draft, lineBegin: beginMs, lineEnd: endMs,
                     preserve: preserve, agents: lineAgents) else { return nil }

        if !preserve {
            let characters = Array(draft.text)
            let leading = characters.prefix(while: { $0.isWhitespace }).count
            let trailing = characters.reversed().prefix(while: { $0.isWhitespace }).count
            guard characters.count - trailing > leading else {
                guard !draft.background.isEmpty else { return nil }
                draft.parts = []
                draft.text = ""
                return makeLine(beginMs, endMs, draft: draft, node: node,
                                agents: lineAgents, isBackground: isBackground)
            }
            var parts = draft.parts
            var toDropFront = leading
            while toDropFront > 0, !parts.isEmpty {
                let count = min(toDropFront, parts[0].text.count)
                let trimmed = String(parts[0].text.dropFirst(count))
                toDropFront -= count
                if trimmed.isEmpty { parts.removeFirst() }
                else { parts[0] = LyricPart(text: trimmed, beginMs: parts[0].beginMs, endMs: parts[0].endMs) }
            }
            var toDropBack = trailing
            while toDropBack > 0, !parts.isEmpty {
                let index = parts.count - 1
                let count = min(toDropBack, parts[index].text.count)
                let trimmed = String(parts[index].text.dropLast(count))
                toDropBack -= count
                if trimmed.isEmpty { parts.removeLast() }
                else { parts[index] = LyricPart(text: trimmed, beginMs: parts[index].beginMs, endMs: parts[index].endMs) }
            }
            draft.parts = parts
            draft.text = parts.map(\.text).joined()
        }

        guard !draft.text.isEmpty || !draft.background.isEmpty else { return nil }
        return makeLine(beginMs, endMs, draft: draft, node: node,
                        agents: lineAgents, isBackground: isBackground)
    }

    private static func makeLine(_ beginMs: Int, _ endMs: Int, draft: Draft, node: Node,
                                 agents: [String], isBackground: Bool) -> LyricLine {
        var parts = draft.parts
        let timed = parts.filter(\.timed)
        var invalid = false
        if timed.contains(where: { $0.beginMs! < beginMs || $0.endMs! > endMs || $0.endMs! <= $0.beginMs! }) {
            invalid = true
        }
        if timed.count >= 2 {
            for index in 1..<timed.count where timed[index - 1].endMs! > timed[index].beginMs! {
                invalid = true
            }
        }
        if invalid {
            parts = parts.map { LyricPart(text: $0.text) }
        }

        var begin = beginMs
        var end = endMs
        if isBackground,
           node.attr("begin") == nil, node.attr("end") == nil, node.attr("dur") == nil,
           let first = parts.filter(\.timed).first?.beginMs,
           let last = parts.filter(\.timed).last?.endMs {
            begin = first
            end = last
        }
        return LyricLine(beginMs: begin, endMs: end, parts: parts,
                         text: parts.map(\.text).joined(),
                         translation: nil, key: node.attr("key") ?? "",
                         agents: agents, isBackground: isBackground,
                         background: draft.background)
    }

    // MARK: - Document

    public static func parse(_ xml: String) -> Lyrics? {
        guard let root = document(xml) else { return nil }

        // Translations: `<translation xml:lang="…">` containing `<text for="key">`.
        var translationSets: [(String, [String: String])] = []
        func visitTranslations(_ node: Node) {
            if node.name == "translation" {
                var map: [String: String] = [:]
                func collect(_ node: Node) {
                    if node.name == "text", let key = node.attr("for") {
                        let text = node.text.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !text.isEmpty { map[key] = text }
                    }
                    for case .element(let child) in node.children { collect(child) }
                }
                collect(node)
                translationSets.append((node.attr("lang") ?? "", map))
            } else {
                for case .element(let child) in node.children { visitTranslations(child) }
            }
        }
        visitTranslations(root)
        let chosen = translationSets
            .filter { !$0.1.isEmpty }
            .max { lhs, rhs in
                let lScore = (lhs.0.hasPrefix("zh-Hans") ? 1 : 0, lhs.1.count)
                let rScore = (rhs.0.hasPrefix("zh-Hans") ? 1 : 0, rhs.1.count)
                return lScore < rScore
            }
        let trLang = chosen?.0 ?? ""
        let translations = chosen?.1 ?? [:]

        var lines: [LyricLine] = []
        func paragraphs(_ node: Node, inBody: Bool, preserve: Bool, agents: [String]) -> Bool {
            let inBody = inBody || node.name == "body"
            let preserve = node.attr("space").map { $0 == "preserve" } ?? preserve
            let inheritedAgents = node.attr("agent")
                .map { $0.split(whereSeparator: \.isWhitespace).map(String.init) } ?? agents
            if inBody, node.name == "p" {
                guard bounds(node, inherited: nil) != nil, validateTimes(node, inherited: nil) else {
                    return false
                }
                if let line = buildLine(node, inherited: nil, preserve: preserve,
                                        agents: inheritedAgents) {
                    lines.append(applyTranslation(line, translations))
                }
            } else {
                for case .element(let child) in node.children {
                    if !paragraphs(child, inBody: inBody, preserve: preserve,
                                   agents: inheritedAgents) { return false }
                }
            }
            return true
        }
        guard paragraphs(root, inBody: false, preserve: false, agents: []), !lines.isEmpty else {
            return nil
        }
        lines.sort { $0.beginMs < $1.beginMs }
        guard lines.allSatisfy({ $0.endMs > $0.beginMs && (!($0.text.isEmpty) || !$0.background.isEmpty) }) else {
            return nil
        }

        var agents: [String] = []
        func declaredAgents(_ node: Node) {
            if node.name == "agent", let id = node.attr("id"), !agents.contains(id) {
                agents.append(id)
            }
            for case .element(let child) in node.children { declaredAgents(child) }
        }
        declaredAgents(root)
        func usedAgents(_ line: LyricLine) {
            for id in line.agents where !agents.contains(id) { agents.append(id) }
            for bg in line.background { usedAgents(bg) }
        }
        for line in lines { usedAgents(line) }

        let lang = root.attr("lang") ?? ""
        return Lyrics(lang: trLang.isEmpty ? lang : "\(lang)+\(trLang)",
                      agents: agents, lines: lines)
    }

    private static func applyTranslation(_ line: LyricLine, _ map: [String: String]) -> LyricLine {
        LyricLine(beginMs: line.beginMs, endMs: line.endMs, parts: line.parts,
                  text: line.text, translation: map[line.key], key: line.key,
                  agents: line.agents, isBackground: line.isBackground,
                  background: line.background.map { applyTranslation($0, map) })
    }
}
