//! Apple TTML: preserve mixed text, explicit timed ranges, translations and backing vocals.
use quick_xml::{Reader, events::Event};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Syllable {
    pub begin_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// UTF-8 byte range in Line.text, including any whitespace inside the span.
    pub start_byte: usize,
    pub end_byte: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub begin_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub translation: Option<String>,
    pub key: String,
    pub syllables: Vec<Syllable>,
    pub background: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub lang: String,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Quality {
    Line,
    Word,
}

impl Lyrics {
    pub fn is_valid(&self) -> bool {
        fn line_valid(line: &Line) -> bool {
            line.begin_ms >= 0
                && line.end_ms > line.begin_ms
                && !line.text.trim().is_empty()
                && line.syllables.iter().all(|s| {
                    s.begin_ms >= line.begin_ms
                        && s.end_ms <= line.end_ms
                        && s.end_ms > s.begin_ms
                        && s.end_byte > s.start_byte
                        && line.text.get(s.start_byte..s.end_byte) == Some(s.text.as_str())
                })
                && line
                    .syllables
                    .windows(2)
                    .all(|p| p[0].end_ms <= p[1].begin_ms && p[0].end_byte <= p[1].start_byte)
                && line.background.iter().all(line_valid)
        }
        !self.lines.is_empty()
            && self.lines.iter().all(line_valid)
            && self
                .lines
                .windows(2)
                .all(|p| p[0].begin_ms <= p[1].begin_ms)
    }
    pub fn quality(&self) -> Quality {
        if self.lines.iter().any(|line| !line.syllables.is_empty()) {
            Quality::Word
        } else {
            Quality::Line
        }
    }

    /// Keep the preceding line visible through an instrumental gap.
    pub fn index_at(&self, ms: i64) -> Option<usize> {
        self.lines
            .partition_point(|line| line.begin_ms <= ms)
            .checked_sub(1)
    }
}

impl Line {
    /// Byte range currently filling and its progress. Untimed lines are lit as
    /// a whole; estimating word timing from line duration would mislabel quality.
    pub fn highlight_at(&self, ms: i64) -> (usize, usize, f32) {
        if self.syllables.is_empty() {
            return (
                0,
                self.text.len(),
                if ms >= self.begin_ms { 1.0 } else { 0.0 },
            );
        }
        let mut completed = 0;
        for syl in &self.syllables {
            if ms < syl.begin_ms {
                break;
            }
            if ms < syl.end_ms {
                let progress = (ms - syl.begin_ms) as f32 / (syl.end_ms - syl.begin_ms) as f32;
                return (syl.start_byte, syl.end_byte, progress.clamp(0.0, 1.0));
            }
            completed = syl.end_byte;
        }
        (completed, completed, 0.0)
    }
}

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
    (end > begin).then_some((begin, end))
}

fn build_line(node: &Node, inherited: Option<(i64, i64)>, preserve: bool) -> Option<Line> {
    let (begin_ms, end_ms) = bounds(node, inherited)?;
    let mut line = Line {
        begin_ms,
        end_ms,
        text: String::new(),
        translation: None,
        key: node.attr("itunes:key").unwrap_or("").into(),
        syllables: vec![],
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
                Content::Element(child) if child.attr("ttm:role") == Some("x-bg") => {
                    if let Some(bg) =
                        build_line(child, Some((line.begin_ms, line.end_ms)), preserve)
                    {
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
            return None;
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
    if line.text.is_empty() {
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
    Some(line)
}

pub fn parse(xml: &str) -> Option<Lyrics> {
    let root = document(xml)?;
    let mut translations = Vec::<(String, HashMap<String, String>)>::new();
    fn visit_translations(node: &Node, out: &mut Vec<(String, HashMap<String, String>)>) {
        if node.name == "translation" {
            let mut map = HashMap::new();
            fn texts(node: &Node, map: &mut HashMap<String, String>) {
                if node.name == "text"
                    && let Some(key) = node.attr("for")
                {
                    let text = node.text();
                    if !text.trim().is_empty() {
                        map.insert(key.into(), text.trim().into());
                    }
                }
                for child in &node.children {
                    if let Content::Element(child) = child {
                        texts(child, map);
                    }
                }
            }
            texts(node, &mut map);
            out.push((node.attr("xml:lang").unwrap_or("").into(), map));
        } else {
            for child in &node.children {
                if let Content::Element(child) = child {
                    visit_translations(child, out);
                }
            }
        }
    }
    visit_translations(&root, &mut translations);
    let chosen = translations
        .into_iter()
        .filter(|(_, m)| !m.is_empty())
        .max_by_key(|(l, m)| (l.starts_with("zh-Hans"), m.len()));
    let (tr_lang, tr_map) = chosen.unwrap_or_default();
    let mut lines = vec![];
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
    fn paragraphs(node: &Node, in_body: bool, preserve: bool, out: &mut Vec<Line>) -> Option<()> {
        let in_body = in_body || node.name == "body";
        let preserve = node
            .attr("xml:space")
            .map(|s| s == "preserve")
            .unwrap_or(preserve);
        if in_body && node.name == "p" {
            // Reject broken timing instead of silently turning a paragraph into t=0.
            bounds(node, None)?;
            validate_times(node, None)?;
            if let Some(line) = build_line(node, None, preserve) {
                out.push(line);
            }
        } else {
            for child in &node.children {
                if let Content::Element(child) = child {
                    paragraphs(child, in_body, preserve, out)?;
                }
            }
        }
        Some(())
    }
    paragraphs(&root, false, false, &mut lines)?;
    if lines.is_empty() {
        return None;
    }
    for line in &mut lines {
        line.translation = tr_map.get(&line.key).cloned();
    }
    lines.sort_by_key(|line| line.begin_ms);
    let lang = root.attr("xml:lang").unwrap_or("");
    let lyrics = Lyrics {
        lang: if tr_lang.is_empty() {
            lang.into()
        } else {
            format!("{lang}+{tr_lang}")
        },
        lines,
    };
    lyrics.is_valid().then_some(lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wrap(body: &str) -> String {
        format!(
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xml:lang="en"><body>{body}</body></tt>"#
        )
    }
    #[test]
    fn inherited_preserve_and_trimmed_utf8_ranges() {
        let xml = r#"<tt xml:space="preserve"><body><p begin="1" end="3">  <span begin="1" end="2">你</span>  </p></body></tt>"#;
        let l = parse(xml).unwrap();
        assert_eq!(l.lines[0].text, "  你  ");
        assert_eq!(l.lines[0].syllables[0].start_byte, 2);
        let l = parse(&wrap(
            r#"<p begin="1" end="3">  <span begin="1" end="2">你</span>  </p>"#,
        ))
        .unwrap();
        assert_eq!(l.lines[0].text, "你");
        assert_eq!(l.lines[0].syllables[0].start_byte, 0);
        assert!(l.is_valid());
    }
    #[test]
    fn mixed_text_nested_spans_and_entities_keep_order() {
        let l=parse(&wrap(r#"<p begin="1" end="5">Say <span begin="2" end="3">hel<b>lo</b></span> &amp; <span begin="3" end="4">你&#x597D;</span>!</p>"#)).unwrap();
        let line = &l.lines[0];
        assert_eq!(line.text, "Say hello & 你好!");
        assert_eq!(line.syllables.len(), 2);
        assert_eq!(
            &line.text[line.syllables[1].start_byte..line.syllables[1].end_byte],
            "你好"
        );
        assert_eq!(line.highlight_at(2500), (4, 9, 0.5));
        assert_eq!(line.highlight_at(1500), (0, 0, 0.0));
    }
    #[test]
    fn whitespace_between_words_survives_and_gaps_do_not_fill() {
        let l=parse(&wrap(r#"<p begin="1" end="5"><span begin="1" end="2">Hello</span> <span begin="3" end="4">world</span></p>"#)).unwrap();
        assert_eq!(l.lines[0].text, "Hello world");
        assert_eq!(l.lines[0].highlight_at(2500), (5, 5, 0.0));
        assert_eq!(l.lines[0].highlight_at(3500), (6, 11, 0.5));
        assert_eq!(l.quality(), Quality::Word);
    }
    #[test]
    fn empty_elements_do_not_steal_following_text() {
        let l = parse(&wrap(
            r#"<p begin="1" end="5"><span begin="1" end="2"/>plain<br/>text</p>"#,
        ))
        .unwrap();
        assert_eq!(l.lines[0].text, "plain\ntext");
        assert!(l.lines[0].syllables.is_empty());
    }
    #[test]
    fn malformed_or_truncated_documents_are_rejected() {
        for bad in [
            "<tt><body>",
            "<tt><body><p begin=\"1\" end=\"3\">text</body></tt>",
            "<tt/><tt/>",
        ] {
            assert!(parse(bad).is_none());
        }
        assert!(parse(&wrap(r#"<p begin="oops" end="5">text</p>"#)).is_none());
    }
    #[test]
    fn line_timing_is_not_word_timing() {
        let l = parse(&wrap(r#"<p begin="1" end="3">hello</p>"#)).unwrap();
        assert_eq!(l.quality(), Quality::Line);
        assert_eq!(l.lines[0].highlight_at(1500), (0, 5, 1.0));
        assert_eq!(l.index_at(500), None);
    }
    #[test]
    fn backing_vocals_are_separate_from_the_lead() {
        let l=parse(&wrap(r#"<p begin="1" end="5">lead<span ttm:role="x-bg"><span begin="2" end="3">(echo)</span></span></p>"#)).unwrap();
        assert_eq!(l.lines[0].text, "lead");
        assert_eq!(l.lines[0].background[0].text, "(echo)");
    }
    #[test]
    fn translations_and_namespaced_elements() {
        let xml = r#"<t:tt xmlns:t="http://www.w3.org/ns/ttml" xml:lang="en"><head><translation xml:lang="zh-Hans"><text for="L1">你<b>好</b></text></translation></head><t:body><t:p begin="1" end="2" itunes:key="L1">hello</t:p></t:body></t:tt>"#;
        let l = parse(xml).unwrap();
        assert_eq!(l.lines[0].translation.as_deref(), Some("你好"));
        assert_eq!(l.lang, "en+zh-Hans");
    }
    #[test]
    fn times_and_invalid_times() {
        assert_eq!(parse_time("1:19.1234"), Some(79123));
        assert_eq!(parse_time("1:02:03.4"), Some(3723400));
        assert_eq!(parse_time("2.5s"), Some(2500));
        assert_eq!(parse_time("125ms"), Some(125));
        for bad in [
            "-1",
            "NaN",
            "1.xyz",
            "1:60",
            "-1:99",
            "99999999999999999999",
        ] {
            assert_eq!(parse_time(bad), None);
        }
    }
}
