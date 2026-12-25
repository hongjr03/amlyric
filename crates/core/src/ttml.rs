//! Apple TTML parser: preserve mixed text, real timing, agents and backing.
use super::{Line, Lyrics, Syllable};
use quick_xml::{Reader, events::Event};
use std::collections::HashMap;

/// Decimal seconds, mm:ss, hh:mm:ss, or TTML s/ms offset times.
pub fn parse_time(value: &str) -> Option<i64> {
    fn seconds(value: &str) -> Option<i64> {
        let (whole, frac) = value.split_once('.').unwrap_or((value, ""));
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || !frac.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let whole = whole.parse::<i64>().ok()?.checked_mul(1000)?;
        let mut millis = 0;
        for (i, b) in frac.bytes().take(3).enumerate() {
            millis += (b - b'0') as i64 * [100, 10, 1][i];
        }
        whole.checked_add(millis)
    }
    let value = value.trim();
    if let Some(ms) = value.strip_suffix("ms") {
        return ms.parse::<i64>().ok().filter(|ms| *ms >= 0);
    }
    let value = value.strip_suffix('s').unwrap_or(value);
    let parts: Vec<_> = value.split(':').collect();
    if parts.len() > 1 {
        if seconds(parts.last()?)? >= 60_000
            || parts[..parts.len() - 1]
                .iter()
                .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        if parts.len() == 3 && parts[1].parse::<i64>().ok()? >= 60 {
            return None;
        }
    }
    match parts.as_slice() {
        [sec] => seconds(sec),
        [min, sec] => min
            .parse::<i64>()
            .ok()?
            .checked_mul(60_000)?
            .checked_add(seconds(sec)?),
        [hour, min, sec] => hour
            .parse::<i64>()
            .ok()?
            .checked_mul(3_600_000)?
            .checked_add(min.parse::<i64>().ok()?.checked_mul(60_000)?)?
            .checked_add(seconds(sec)?),
        _ => None,
    }
    .filter(|ms| *ms >= 0)
}

#[derive(Default)]
struct Node {
    name: String,
    attrs: HashMap<String, String>,
    children: Vec<Content>,
}
enum Content {
    Text(String),
    Element(Node),
}
impl Node {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }
    fn text(&self) -> String {
        self.children
            .iter()
            .map(|child| match child {
                Content::Text(text) => text.clone(),
                Content::Element(node) => node.text(),
            })
            .collect()
    }
}

fn document(xml: &str) -> Option<Node> {
    if xml.len() > 8 * 1024 * 1024 {
        return None;
    }
    let mut reader = Reader::from_str(xml);
    let mut stack = vec![Node::default()];
    loop {
        let event = reader.read_event().ok()?;
        let empty = matches!(&event, Event::Empty(_));
        match event {
            Event::Start(event) | Event::Empty(event) => {
                let mut node = Node {
                    name: event.local_name().as_ref().to_string(),
                    ..Node::default()
                };
                for attr in event.attributes() {
                    let attr = attr.ok()?;
                    let key = attr.key.as_ref().to_string();
                    node.attrs.insert(
                        key,
                        attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .ok()?
                            .into_owned(),
                    );
                }
                if empty {
                    stack.last_mut()?.children.push(Content::Element(node));
                } else {
                    stack.push(node);
                }
                if stack.len() > 128 {
                    return None;
                }
            }
            Event::End(_) => {
                if stack.len() <= 1 {
                    return None;
                }
                let node = stack.pop()?;
                stack.last_mut()?.children.push(Content::Element(node));
            }
            Event::Text(text) => stack
                .last_mut()?
                .children
                .push(Content::Text(text.xml10_content().into_owned())),
            Event::CData(text) => stack
                .last_mut()?
                .children
                .push(Content::Text(text.xml10_content().into_owned())),
            Event::GeneralRef(reference) => {
                let text = if let Some(c) = reference.resolve_char_ref().ok()? {
                    c.to_string()
                } else {
                    quick_xml::escape::resolve_predefined_entity(
                        reference.xml10_content().as_ref(),
                    )?
                    .to_string()
                };
                stack.last_mut()?.children.push(Content::Text(text));
            }
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return None;
    }
    let mut roots = stack
        .pop()?
        .children
        .into_iter()
        .filter_map(|child| match child {
            Content::Element(node) => Some(node),
            Content::Text(text) if text.trim().is_empty() => None,
            _ => Some(Node::default()),
        });
    let root = roots.next()?;
    (root.name == "tt" && roots.next().is_none()).then_some(root)
}

fn bounds(node: &Node, inherited: Option<(i64, i64)>) -> Option<(i64, i64)> {
    let begin = match node.attr("begin") {
        Some(t) => parse_time(t)?,
        None => inherited?.0,
    };
    let end = match (node.attr("end"), node.attr("dur")) {
        (Some(t), _) => parse_time(t)?,
        (None, Some(t)) => begin.checked_add(parse_time(t)?)?,
        _ => inherited?.1,
    };
    // A zero-length span is legal: hand-timed lyrics use it for a syllable the
    // client's own timeline gives no duration. Only a backwards span is broken.
    (end >= begin).then_some((begin, end))
}

fn build_line(
    node: &Node,
    inherited: Option<(i64, i64)>,
    preserve: bool,
    agents: &[String],
) -> Option<Line> {
    let (begin_ms, end_ms) = bounds(node, inherited)?;
    let mut line = Line {
        begin_ms,
        end_ms,
        text: String::new(),
        translation: None,
        key: node.attr("itunes:key").unwrap_or("").into(),
        agents: node
            .attr("ttm:agent")
            .map(|ids| ids.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_else(|| agents.to_vec()),
        syllables: vec![],
        is_background: node.attr("ttm:role") == Some("x-bg"),
        background: vec![],
    };
    fn append(
        node: &Node,
        timing: Option<(i64, i64)>,
        line: &mut Line,
        preserve: bool,
    ) -> Option<()> {
        let preserve = node
            .attr("xml:space")
            .map(|s| s == "preserve")
            .unwrap_or(preserve);
        for child in &node.children {
            match child {
                // Ruby readings (`<rt>`, `<rp>`, or an `x-ruby` span) annotate
                // the base text; appending them would duplicate the line as
                // "漢字かんじ". They are dropped until the renderer can place
                // them above the base text.
                Content::Element(child) if is_reading(child) => {}
                Content::Text(raw) => {
                    let start = line.text.len();
                    for c in raw.chars() {
                        if !preserve && matches!(c, ' ' | '\t' | '\r' | '\n') {
                            if !line.text.ends_with(' ') {
                                line.text.push(' ');
                            }
                        } else {
                            line.text.push(c);
                        }
                    }
                    if let Some((begin_ms, end_ms)) = timing
                        && start < line.text.len()
                    {
                        if let Some(last) = line.syllables.last_mut()
                            && last.begin_ms == begin_ms
                            && last.end_ms == end_ms
                            && last.end_byte == start
                        {
                            last.text.push_str(&line.text[start..]);
                            last.end_byte = line.text.len();
                        } else {
                            line.syllables.push(Syllable {
                                begin_ms,
                                end_ms,
                                text: line.text[start..].into(),
                                start_byte: start,
                                end_byte: line.text.len(),
                            });
                        }
                    }
                }
                Content::Element(child) if child.attr("ttm:role") == Some("x-translation") => {
                    let text = child.text();
                    let text = text.trim();
                    if !text.is_empty() {
                        // A Chinese translation wins over other languages, matching
                        // the head-level `<translation>` choice.
                        let chinese = child
                            .attr("xml:lang")
                            .is_some_and(|lang| lang.starts_with("zh"));
                        if chinese || line.translation.is_none() {
                            line.translation = Some(text.to_string());
                        }
                    }
                }
                Content::Element(child) if child.attr("ttm:role") == Some("x-roman") => {}
                Content::Element(child) if child.attr("ttm:role") == Some("x-bg") => {
                    if let Some(bg) = build_line(
                        child,
                        Some((line.begin_ms, line.end_ms)),
                        preserve,
                        &line.agents,
                    ) {
                        line.background.push(bg);
                    }
                }
                Content::Element(child) if child.name == "br" => line.text.push('\n'),
                Content::Element(child) => {
                    let timing = if child.attr("begin").is_some()
                        || child.attr("end").is_some()
                        || child.attr("dur").is_some()
                    {
                        Some(bounds(
                            child,
                            timing.or(Some((line.begin_ms, line.end_ms))),
                        )?)
                    } else {
                        timing
                    };
                    append(child, timing, line, preserve)?;
                }
            }
        }
        Some(())
    }
    let preserve = node
        .attr("xml:space")
        .map(|s| s == "preserve")
        .unwrap_or(preserve);
    append(node, None, &mut line, preserve)?;
    if !preserve {
        let start = line.text.len() - line.text.trim_start().len();
        let end = line.text.trim_end().len();
        if end <= start {
            if line.background.is_empty() {
                return None;
            }
            line.text.clear();
            line.syllables.clear();
            return Some(line);
        }
        line.text = line.text[start..end].to_string();
        line.syllables.retain_mut(|s| {
            s.start_byte = s.start_byte.max(start).saturating_sub(start);
            s.end_byte = s.end_byte.min(end).saturating_sub(start);
            if s.end_byte <= s.start_byte {
                return false;
            }
            s.text = line.text[s.start_byte..s.end_byte].into();
            true
        });
    }
    if line.text.is_empty() && line.background.is_empty() {
        return None;
    }
    // Non-monotonic/overlapping leaf spans are preserved as text, never advertised
    // as a sequential word timeline the renderer cannot faithfully display.
    if line
        .syllables
        .windows(2)
        .any(|pair| pair[0].end_ms > pair[1].begin_ms)
        || line
            .syllables
            .iter()
            .any(|s| s.begin_ms < line.begin_ms || s.end_ms > line.end_ms)
    {
        line.syllables.clear();
    }
    if line.is_background
        && node.attr("begin").is_none()
        && node.attr("end").is_none()
        && node.attr("dur").is_none()
        && let (Some(first), Some(last)) = (line.syllables.first(), line.syllables.last())
    {
        line.begin_ms = first.begin_ms;
        line.end_ms = last.end_ms;
    }
    Some(line)
}

/// One `<text for="...">` entry: the line's own translation plus the
/// translations of the backing spans nested in it, in document order.
#[derive(Default)]
struct HeadTranslation {
    text: String,
    backgrounds: Vec<String>,
}

/// Apple wraps a backing vocal in a matched bracket pair: "(My baby)". The
/// role already carries that meaning, so the brackets are dropped — and the
/// syllable byte ranges move with the text so the karaoke wipe stays aligned.
fn strip_outer_brackets(line: &mut Line) {
    const PAIRS: [(char, char); 4] = [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')];
    let Some((_, first)) = line.text.char_indices().next() else {
        return;
    };
    let Some((last_start, last)) = line.text.char_indices().last() else {
        return;
    };
    if last_start == 0
        || !PAIRS
            .iter()
            .any(|(open, close)| *open == first && *close == last)
    {
        return;
    }
    let head = first.len_utf8();
    let text = line.text[head..last_start].to_string();
    if text.trim().is_empty() {
        return;
    }
    if let Some(translation) = line.translation.as_mut() {
        let mut chars = translation.char_indices();
        if let (Some((_, open)), Some((close_at, close))) =
            (chars.next(), translation.char_indices().last())
            && close_at > 0
            && PAIRS.iter().any(|(o, c)| *o == open && *c == close)
            && !translation[open.len_utf8()..close_at].trim().is_empty()
        {
            *translation = translation[open.len_utf8()..close_at].to_string();
        }
    }
    let length = text.len();
    for syllable in &mut line.syllables {
        syllable.start_byte = syllable.start_byte.saturating_sub(head).min(length);
        syllable.end_byte = syllable.end_byte.saturating_sub(head).min(length);
        syllable.text = text[syllable.start_byte..syllable.end_byte].into();
    }
    line.syllables.retain(|syllable| !syllable.text.is_empty());
    line.text = text;
}

/// Ruby/annotation markup whose text is a *reading*, not part of the line.
fn is_reading(node: &Node) -> bool {
    if node.name == "rt" || node.name == "rp" {
        return true;
    }
    matches!(
        node.attr("ttm:role"),
        Some("x-ruby" | "x-furigana" | "x-rubi")
    )
}

/// Re-time the original syllables onto the variant text. Simplified and
/// Traditional lyrics align character-for-character, so each word keeps its
/// timing while its byte offsets move.
fn remap_syllables(original: &str, variant: &str, syllables: &[Syllable]) -> Option<Vec<Syllable>> {
    if original.chars().count() != variant.chars().count() {
        return None;
    }
    let mut orig_byte_to_char: HashMap<usize, usize> = original
        .char_indices()
        .enumerate()
        .map(|(char_idx, (byte_idx, _))| (byte_idx, char_idx))
        .collect();
    let total_chars = orig_byte_to_char.len();
    orig_byte_to_char.insert(original.len(), total_chars);

    let mut variant_char_to_byte: Vec<usize> = variant.char_indices().map(|(b, _)| b).collect();
    variant_char_to_byte.push(variant.len());

    let mut remapped = Vec::with_capacity(syllables.len());
    for syl in syllables {
        let start_char = *orig_byte_to_char.get(&syl.start_byte)?;
        let end_char = *orig_byte_to_char.get(&syl.end_byte)?;
        let start_byte = *variant_char_to_byte.get(start_char)?;
        let end_byte = *variant_char_to_byte.get(end_char)?;
        if end_byte <= start_byte {
            return None;
        }
        remapped.push(Syllable {
            begin_ms: syl.begin_ms,
            end_ms: syl.end_ms,
            text: variant[start_byte..end_byte].into(),
            start_byte,
            end_byte,
        });
    }
    Some(remapped)
}

/// Swap a line's display text with a parsed replacement variant while
/// keeping the best faithful timing:
/// 1. Variant word timing wins when present.
/// 2. Otherwise remap original syllables character-for-character (retrying
///    without outer brackets for backing vocals).
/// 3. If alignment fails, clear syllables to degrade safely to line-timed.
fn swap_text(line: &mut Line, variant: &Line) -> bool {
    if variant.text.is_empty() && variant.background.is_empty() {
        return false;
    }
    if !variant.text.is_empty() {
        if !variant.syllables.is_empty() {
            line.text = variant.text.clone();
            line.syllables = variant.syllables.clone();
        } else if !line.syllables.is_empty() {
            let remapped =
                remap_syllables(&line.text, &variant.text, &line.syllables).or_else(|| {
                    if !line.is_background {
                        return None;
                    }
                    let mut unbracketed = line.clone();
                    strip_outer_brackets(&mut unbracketed);
                    if unbracketed.text == line.text {
                        return None;
                    }
                    remap_syllables(&unbracketed.text, &variant.text, &unbracketed.syllables)
                });
            line.text = variant.text.clone();
            match remapped {
                Some(syllables) => line.syllables = syllables,
                None => line.syllables.clear(),
            }
        } else {
            line.text = variant.text.clone();
        }
    }
    for (bg, var_bg) in line.background.iter_mut().zip(&variant.background) {
        swap_text(bg, var_bg);
    }
    true
}

/// Parse one `<translation type="replacement"><text>` node and apply it to `line`.
/// Nested backing voices are swapped alongside. Returns `false` when the variant
/// carries no usable text, leaving the original line untouched.
fn apply_replacement(line: &mut Line, text_node: &Node) -> bool {
    let Some(variant) = build_line(
        text_node,
        Some((line.begin_ms, line.end_ms)),
        false,
        &line.agents,
    ) else {
        return false;
    };
    swap_text(line, &variant)
}

pub fn parse(xml: &str) -> Option<Lyrics> {
    let root = document(xml)?;
    let mut translations = Vec::<(String, HashMap<String, HeadTranslation>)>::new();
    let mut replacements = Vec::<(String, Vec<&Node>)>::new();
    fn visit_translations<'a>(
        node: &'a Node,
        out_translations: &mut Vec<(String, HashMap<String, HeadTranslation>)>,
        out_replacements: &mut Vec<(String, Vec<&'a Node>)>,
    ) {
        if node.name == "translation" {
            let lang = node.attr("xml:lang").unwrap_or("").into();
            if node.attr("type") == Some("replacement") {
                let mut text_nodes = Vec::new();
                fn collect_texts<'b>(node: &'b Node, out: &mut Vec<&'b Node>) {
                    if node.name == "text" {
                        out.push(node);
                        return;
                    }
                    for child in &node.children {
                        if let Content::Element(child) = child {
                            collect_texts(child, out);
                        }
                    }
                }
                collect_texts(node, &mut text_nodes);
                out_replacements.push((lang, text_nodes));
            } else {
                let mut map = HashMap::new();
                fn texts(node: &Node, map: &mut HashMap<String, HeadTranslation>) {
                    if node.name == "text"
                        && let Some(key) = node.attr("for")
                    {
                        let mut entry = HeadTranslation::default();
                        fn walk(node: &Node, entry: &mut HeadTranslation) {
                            for child in &node.children {
                                match child {
                                    Content::Text(text) => entry.text.push_str(text),
                                    // Apple puts the backing translation inside the
                                    // main line's text; it belongs to the backing
                                    // voice, which gets its own bubble.
                                    Content::Element(child)
                                        if child.attr("ttm:role") == Some("x-bg") =>
                                    {
                                        let text = child.text();
                                        let text = text.trim();
                                        if !text.is_empty() {
                                            entry.backgrounds.push(text.to_string());
                                        }
                                    }
                                    Content::Element(child) => walk(child, entry),
                                }
                            }
                        }
                        walk(node, &mut entry);
                        entry.text = entry.text.trim().to_string();
                        if !entry.text.is_empty() || !entry.backgrounds.is_empty() {
                            map.insert(key.into(), entry);
                        }
                    }
                    for child in &node.children {
                        if let Content::Element(child) = child {
                            texts(child, map);
                        }
                    }
                }
                texts(node, &mut map);
                out_translations.push((lang, map));
            }
        } else {
            for child in &node.children {
                if let Content::Element(child) = child {
                    visit_translations(child, out_translations, out_replacements);
                }
            }
        }
    }
    visit_translations(&root, &mut translations, &mut replacements);
    let chosen = translations
        .into_iter()
        .filter(|(_, m)| !m.is_empty())
        .max_by_key(|(l, m)| {
            (
                l.starts_with("zh-Hans"),
                l.starts_with("zh-Hant"),
                l.starts_with("zh"),
                m.len(),
            )
        });
    let (tr_lang, tr_map) = chosen.unwrap_or_default();
    let chosen_replacement = replacements
        .into_iter()
        .filter(|(_, texts)| !texts.is_empty())
        .max_by_key(|(l, texts)| {
            (
                l.starts_with("zh-Hans"),
                l.starts_with("zh-Hant"),
                l.starts_with("zh"),
                texts.len(),
            )
        });
    let mut indexed_lines = vec![];
    fn validate_times(node: &Node, inherited: Option<(i64, i64)>) -> Option<()> {
        let here = if ["begin", "end", "dur"]
            .iter()
            .any(|key| node.attr(key).is_some())
        {
            Some(bounds(node, inherited)?)
        } else {
            inherited
        };
        for child in &node.children {
            if let Content::Element(child) = child {
                validate_times(child, here)?;
            }
        }
        Some(())
    }
    fn paragraphs(
        node: &Node,
        in_body: bool,
        preserve: bool,
        agents: &[String],
        seen_paragraphs: &mut usize,
        out: &mut Vec<(usize, Line)>,
    ) -> Option<()> {
        let in_body = in_body || node.name == "body";
        let preserve = node
            .attr("xml:space")
            .map(|s| s == "preserve")
            .unwrap_or(preserve);
        let inherited_agents: Vec<String> = node
            .attr("ttm:agent")
            .map(|ids| ids.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_else(|| agents.to_vec());
        if in_body && node.name == "p" {
            // Reject broken timing instead of silently turning a paragraph into t=0.
            bounds(node, None)?;
            validate_times(node, None)?;
            let paragraph_index = *seen_paragraphs;
            *seen_paragraphs += 1;
            if let Some(line) = build_line(node, None, preserve, &inherited_agents) {
                out.push((paragraph_index, line));
            }
        } else {
            for child in &node.children {
                if let Content::Element(child) = child {
                    paragraphs(
                        child,
                        in_body,
                        preserve,
                        &inherited_agents,
                        seen_paragraphs,
                        out,
                    )?;
                }
            }
        }
        Some(())
    }
    let mut seen_paragraphs = 0usize;
    paragraphs(
        &root,
        false,
        false,
        &[],
        &mut seen_paragraphs,
        &mut indexed_lines,
    )?;
    if indexed_lines.is_empty() {
        return None;
    }

    // Apply `type="replacement"` before sorting lines and before stripping
    // brackets, so line order matches the document and replaced backing vocals
    // go through the same simplification pass.
    let mut replaced_any = false;
    let mut rep_lang = String::new();
    if let Some((lang, rep_texts)) = chosen_replacement {
        rep_lang = lang;
        if rep_texts.len() == seen_paragraphs {
            for (p_idx, line) in &mut indexed_lines {
                if let Some(text_node) = rep_texts.get(*p_idx)
                    && apply_replacement(line, text_node)
                {
                    replaced_any = true;
                }
            }
        } else if rep_texts.len() == indexed_lines.len() {
            for ((_, line), text_node) in indexed_lines.iter_mut().zip(&rep_texts) {
                if apply_replacement(line, text_node) {
                    replaced_any = true;
                }
            }
        } else {
            let mut by_key = HashMap::new();
            for text_node in rep_texts {
                if let Some(key) = text_node.attr("for")
                    && !key.is_empty()
                {
                    by_key.insert(key, text_node);
                }
            }
            for (_, line) in &mut indexed_lines {
                if !line.key.is_empty()
                    && let Some(text_node) = by_key.get(line.key.as_str())
                    && apply_replacement(line, text_node)
                {
                    replaced_any = true;
                }
            }
        }
    }
    let mut lines: Vec<Line> = indexed_lines.into_iter().map(|(_, line)| line).collect();
    fn translate(line: &mut Line, translations: &HashMap<String, HeadTranslation>) {
        // A head-level translation wins; an inline `x-translation` fills the gap.
        if let Some(entry) = translations.get(&line.key) {
            if !entry.text.is_empty() {
                line.translation = Some(entry.text.clone());
            }
            for (background, text) in line.background.iter_mut().zip(&entry.backgrounds) {
                if background.translation.is_none() {
                    background.translation = Some(text.clone());
                }
            }
        }
        for bg in &mut line.background {
            translate(bg, translations);
        }
    }
    for line in &mut lines {
        translate(line, &tr_map);
    }
    lines.sort_by_key(|line| line.begin_ms);
    let base_lang = if replaced_any && !rep_lang.is_empty() {
        rep_lang.as_str()
    } else {
        root.attr("xml:lang").unwrap_or("")
    };
    let mut agents = Vec::new();
    fn agent_order(node: &Node, agents: &mut Vec<String>) {
        if node.name == "agent"
            && let Some(id) = node.attr("xml:id")
            && !agents.iter().any(|value| value == id)
        {
            agents.push(id.to_owned());
        }
        for child in &node.children {
            if let Content::Element(child) = child {
                agent_order(child, agents);
            }
        }
    }
    fn used_agents(line: &Line, agents: &mut Vec<String>) {
        for id in &line.agents {
            if !agents.contains(id) {
                agents.push(id.clone());
            }
        }
        for bg in &line.background {
            used_agents(bg, agents);
        }
    }
    agent_order(&root, &mut agents);
    for line in &lines {
        used_agents(line, &mut agents);
    }
    // Done once the document is complete, so a translated backing line gets the
    // same treatment as its original.
    fn simplify(line: &mut Line) {
        for background in &mut line.background {
            simplify(background);
            strip_outer_brackets(background);
        }
    }
    for line in &mut lines {
        simplify(line);
    }
    let lyrics = Lyrics {
        agents,
        lang: if tr_lang.is_empty() {
            base_lang.into()
        } else {
            format!("{base_lang}+{tr_lang}")
        },
        lines,
    };
    lyrics.is_valid().then_some(lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_word_timing_chinese_priority_ruby_and_backing_brackets() {
        let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="ja">
            <head><metadata>
                <ttm:agent xml:id="v1"/><ttm:agent xml:id="v2"/>
                <iTunesMetadata><translations>
                    <translation xml:lang="en"><text for="L1">English</text></translation>
                    <translation xml:lang="zh-Hant"><text for="L1">繁中<span ttm:role="x-bg">（伴唱）</span></text></translation>
                    <translation xml:lang="zh-Hans"><text for="L1">简中<span ttm:role="x-bg">(和声)</span></text></translation>
                </translations></iTunesMetadata>
            </metadata></head>
            <body><p begin="1.0s" end="5.0s" itunes:key="L1" ttm:agent="v1">
                <span begin="1s" end="3s">漢字<rt>かんじ</rt></span><span begin="3s" end="5s"> world</span>
                <span ttm:role="x-bg" ttm:agent="v2" begin="2s" end="4s">(oh)</span>
            </p></body></tt>"#;
        let lyrics = parse(xml).expect("valid ttml");
        assert_eq!(lyrics.agents, vec!["v1", "v2"]);
        let line = &lyrics.lines[0];
        assert_eq!(line.text, "漢字 world");
        assert_eq!(line.translation.as_deref(), Some("简中"));
        assert_eq!(line.syllables.len(), 2);
        assert_eq!(line.background[0].text, "oh");
        assert_eq!(line.background[0].translation.as_deref(), Some("和声"));
    }

    #[test]
    fn rejects_invalid_or_backwards_timing() {
        let bad = r#"<tt><body><p begin="4s" end="2s">oops</p></body></tt>"#;
        assert!(parse(bad).is_none());
        let zero_span = r#"<tt><body><p begin="1s" end="3s"><span begin="2s" end="2s">hi</span></p></body></tt>"#;
        assert!(parse(zero_span).is_some());
    }

    #[test]
    fn replacement_swaps_script_and_retimes_syllables() {
        let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans">
                    <text for="L1">蓝天白云<span ttm:role="x-bg">微风</span></text>
                </translation>
            </translations></iTunesMetadata></metadata></head>
            <body><p begin="0s" end="6s" itunes:key="L1">
                <span begin="0s" end="2s">藍天</span><span begin="2s" end="4s">白雲</span>
                <span ttm:role="x-bg" begin="4s" end="6s">(<span begin="4s" end="5s">微</span><span begin="5s" end="6s">風</span>)</span>
            </p></body></tt>"#;
        let lyrics = parse(xml).expect("valid replacement ttml");
        assert_eq!(lyrics.lang, "zh-Hans");
        let line = &lyrics.lines[0];
        assert_eq!(line.text, "蓝天白云");
        assert_eq!(line.translation, None);
        assert_eq!(line.syllables.len(), 2);
        assert_eq!(line.syllables[0].text, "蓝天");
        assert_eq!(line.syllables[0].begin_ms, 0);
        assert_eq!(line.syllables[0].end_ms, 2_000);
        assert_eq!(line.syllables[1].text, "白云");
        assert_eq!(line.syllables[1].start_byte, "蓝天".len());
        assert_eq!(line.background[0].text, "微风");
        assert_eq!(line.background[0].syllables.len(), 2);
        assert_eq!(line.background[0].syllables[0].text, "微");
        assert_eq!(line.background[0].syllables[1].text, "风");
    }

    #[test]
    fn replacement_with_word_timing_wins_over_remap() {
        let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans">
                    <text for="L1"><span begin="0s" end="1s">你</span><span begin="1s" end="4s">好世界</span></text>
                </translation>
            </translations></iTunesMetadata></metadata></head>
            <body><p begin="0s" end="4s" itunes:key="L1">
                <span begin="0s" end="2s">妳好</span><span begin="2s" end="4s">世界</span>
            </p></body></tt>"#;
        let lyrics = parse(xml).expect("valid replacement with word timing");
        let line = &lyrics.lines[0];
        assert_eq!(line.text, "你好世界");
        assert_eq!(line.syllables.len(), 2);
        assert_eq!(line.syllables[0].text, "你");
        assert_eq!(line.syllables[0].end_ms, 1_000);
        assert_eq!(line.syllables[1].text, "好世界");
        assert_eq!(line.syllables[1].begin_ms, 1_000);
    }

    #[test]
    fn unalignable_replacement_renders_line_timed() {
        let xml = r#"<tt xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans">
                    <text for="L1">完全不同长度的替换歌词</text>
                </translation>
            </translations></iTunesMetadata></metadata></head>
            <body><p begin="0s" end="4s" itunes:key="L1">
                <span begin="0s" end="2s">短</span><span begin="2s" end="4s">句</span>
            </p></body></tt>"#;
        let lyrics = parse(xml).expect("valid unalignable replacement");
        let line = &lyrics.lines[0];
        assert_eq!(line.text, "完全不同长度的替换歌词");
        assert!(line.syllables.is_empty());
        assert_eq!(line.translation, None);
    }

    #[test]
    fn replacement_is_not_advertised_as_translation() {
        let only_rep = r#"<tt xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans"><text for="L1">简体歌词</text></translation>
            </translations></iTunesMetadata></metadata></head>
            <body><p begin="0s" end="4s" itunes:key="L1">繁體歌詞</p></body></tt>"#;
        let lyrics = parse(only_rep).expect("replacement only");
        assert_eq!(lyrics.lang, "zh-Hans");
        assert_eq!(lyrics.lines[0].text, "简体歌词");
        assert_eq!(lyrics.lines[0].translation, None);

        let rep_and_sub = r#"<tt xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans"><text for="L1">简体歌词</text></translation>
                <translation type="subtitle" xml:lang="en"><text for="L1">English subtitle</text></translation>
            </translations></iTunesMetadata></metadata></head>
            <body><p begin="0s" end="4s" itunes:key="L1">繁體歌詞</p></body></tt>"#;
        let lyrics = parse(rep_and_sub).expect("replacement and subtitle");
        assert_eq!(lyrics.lang, "zh-Hans+en");
        assert_eq!(lyrics.lines[0].text, "简体歌词");
        assert_eq!(
            lyrics.lines[0].translation.as_deref(),
            Some("English subtitle")
        );
    }

    #[test]
    fn replacement_aligns_by_line_order_not_key() {
        let xml = r#"<tt xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans">
                    <text for="A">第一行简</text>
                    <text for="B">第二行简</text>
                </translation>
            </translations></iTunesMetadata></metadata></head>
            <body>
                <p begin="0s" end="2s" itunes:key="L1">第一行繁</p>
                <p begin="2s" end="4s" itunes:key="L2">第二行繁</p>
            </body></tt>"#;
        let lyrics = parse(xml).expect("order alignment");
        assert_eq!(lyrics.lines[0].text, "第一行简");
        assert_eq!(lyrics.lines[1].text, "第二行简");
    }

    #[test]
    fn replacement_order_survives_paragraphs_that_build_no_line() {
        let with_placeholder = r#"<tt xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans">
                    <text for="L0"></text>
                    <text for="L1">第一行简</text>
                    <text for="L2">第二行简</text>
                </translation>
            </translations></iTunesMetadata></metadata></head>
            <body>
                <p begin="0s" end="1s" itunes:key="L0">   </p>
                <p begin="1s" end="3s" itunes:key="L1">第一行繁</p>
                <p begin="3s" end="5s" itunes:key="L2">第二行繁</p>
            </body></tt>"#;
        let lyrics = parse(with_placeholder).expect("placeholder empty paragraph");
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].text, "第一行简");
        assert_eq!(lyrics.lines[1].text, "第二行简");

        let omitted_empty = r#"<tt xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xml:lang="zh-Hant">
            <head><metadata><iTunesMetadata><translations>
                <translation type="replacement" xml:lang="zh-Hans">
                    <text for="L1">第一行简</text>
                    <text for="L2">第二行简</text>
                </translation>
            </translations></iTunesMetadata></metadata></head>
            <body>
                <p begin="0s" end="1s" itunes:key="L0">   </p>
                <p begin="1s" end="3s" itunes:key="L1">第一行繁</p>
                <p begin="3s" end="5s" itunes:key="L2">第二行繁</p>
            </body></tt>"#;
        let lyrics = parse(omitted_empty).expect("omitted empty paragraph");
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].text, "第一行简");
        assert_eq!(lyrics.lines[1].text, "第二行简");
    }
}
