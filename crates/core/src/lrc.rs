//! Platform-neutral LRC parser (standard line-timed and enhanced word-timed).
use crate::{Line, Lyrics, Syllable};

const LAST_LINE_FALLBACK_MS: i64 = 5_000;

struct RawRow {
    begin_ms: i64,
    text: String,
    syllables: Vec<Syllable>,
}

fn parse_timestamp(tag: &str) -> Option<i64> {
    let (min_s, rest) = tag.split_once(':')?;
    if min_s.is_empty() || !min_s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let minutes: i64 = min_s.parse().ok()?;
    let (sec_s, frac_s) = match rest.split_once('.') {
        Some(pair) => pair,
        None => match rest.split_once(':') {
            Some(pair) => pair,
            None => (rest, ""),
        },
    };
    if sec_s.is_empty() || sec_s.len() > 2 || !sec_s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds: i64 = sec_s.parse().ok()?;
    let millis = if frac_s.is_empty() {
        0
    } else {
        if !frac_s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut digits = [b'0'; 3];
        for (i, b) in frac_s.bytes().take(3).enumerate() {
            digits[i] = b;
        }
        std::str::from_utf8(&digits).ok()?.parse::<i64>().ok()?
    };
    minutes
        .checked_mul(60_000)?
        .checked_add(seconds.checked_mul(1_000)?)?
        .checked_add(millis)
}

/// Parses enhanced `<mm:ss.xx>` inline word timestamps within a single LRC line.
fn parse_inline_syllables(line_begin_ms: i64, body: &str) -> (String, Vec<Syllable>) {
    if !body.contains('<') {
        return (body.trim().to_string(), Vec::new());
    }
    let mut text = String::new();
    let mut segments: Vec<(i64, usize, usize)> = Vec::new();
    let mut cur_time = line_begin_ms;
    let mut rest = body;
    let mut found_tag = false;

    while let Some(open) = rest.find('<') {
        let before = &rest[..open];
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('>') else {
            break;
        };
        let tag = &after_open[..close];
        if let Some(ts) = parse_timestamp(tag) {
            found_tag = true;
            if !before.is_empty() {
                let start = text.len();
                text.push_str(before);
                let end = text.len();
                segments.push((cur_time.max(line_begin_ms), start, end));
            }
            cur_time = ts.max(cur_time);
            rest = &after_open[close + 1..];
        } else {
            let chunk = &rest[..open + 1 + close + 1];
            let start = text.len();
            text.push_str(chunk);
            let end = text.len();
            segments.push((cur_time.max(line_begin_ms), start, end));
            rest = &after_open[close + 1..];
        }
    }

    if !found_tag {
        return (body.trim().to_string(), Vec::new());
    }
    if !rest.is_empty() {
        let start = text.len();
        text.push_str(rest);
        let end = text.len();
        segments.push((cur_time.max(line_begin_ms), start, end));
    }

    // Trim leading/trailing whitespace while keeping syllable byte ranges valid.
    let leading = text.len() - text.trim_start().len();
    let trimmed_end = text.trim_end().len();
    if leading >= trimmed_end {
        return (String::new(), Vec::new());
    }
    let clean = text[leading..trimmed_end].to_string();

    let mut syllables = Vec::with_capacity(segments.len());
    for (idx, (begin_ms, s, e)) in segments.iter().enumerate() {
        let start_byte = s.saturating_sub(leading).min(clean.len());
        let end_byte = e.saturating_sub(leading).min(clean.len());
        if end_byte <= start_byte {
            continue;
        }
        let next_begin = segments
            .get(idx + 1)
            .map(|(t, _, _)| *t)
            .unwrap_or(*begin_ms);
        let end_ms = next_begin.max(*begin_ms);
        syllables.push(Syllable {
            begin_ms: *begin_ms,
            end_ms,
            text: clean[start_byte..end_byte].to_string(),
            start_byte,
            end_byte,
        });
    }
    (clean, syllables)
}

/// Parses standard or enhanced LRC text into the shared [`Lyrics`] model.
pub fn parse(input: &str) -> Option<Lyrics> {
    let mut rows: Vec<RawRow> = Vec::new();
    for raw_line in input.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut rest = trimmed;
        let mut timestamps = Vec::new();
        while let Some(after_open) = rest.strip_prefix('[') {
            let Some(close) = after_open.find(']') else {
                break;
            };
            let tag = &after_open[..close];
            let Some(ms) = parse_timestamp(tag) else {
                break;
            };
            timestamps.push(ms);
            rest = &after_open[close + 1..];
        }
        if timestamps.is_empty() {
            continue;
        }
        let body = rest.trim();
        if body.is_empty() {
            continue;
        }
        for begin_ms in timestamps {
            let (text, syllables) = parse_inline_syllables(begin_ms, body);
            if text.is_empty() {
                continue;
            }
            rows.push(RawRow {
                begin_ms,
                text,
                syllables,
            });
        }
    }
    if rows.is_empty() {
        return None;
    }

    rows.sort_by_key(|r| r.begin_ms);

    // Collapse adjacent rows sharing the exact same timestamp into bilingual
    // (original, translation) pairs.
    let mut lines: Vec<Line> = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let row = &rows[i];
        let mut translation = None;
        let mut next_idx = i + 1;
        if let Some(next) = rows.get(i + 1)
            && next.begin_ms == row.begin_ms
            && next.text != row.text
        {
            translation = Some(next.text.clone());
            next_idx = i + 2;
        }
        let end_ms = rows
            .get(next_idx)
            .map(|n| n.begin_ms)
            .filter(|t| *t > row.begin_ms)
            .unwrap_or_else(|| {
                let last_syl = row.syllables.last().map_or(row.begin_ms, |s| s.end_ms);
                last_syl.max(row.begin_ms) + LAST_LINE_FALLBACK_MS
            });
        let end_ms = row
            .syllables
            .last()
            .map_or(end_ms, |s| end_ms.max(s.end_ms))
            .max(row.begin_ms + 1);

        let mut syllables = row.syllables.clone();
        if let Some(last) = syllables.last_mut()
            && last.end_ms <= last.begin_ms
        {
            last.end_ms = end_ms;
        }

        lines.push(Line {
            begin_ms: row.begin_ms,
            end_ms,
            text: row.text.clone(),
            translation,
            key: format!("lrc:{}:{}", row.begin_ms, i),
            agents: Vec::new(),
            syllables,
            is_background: false,
            background: Vec::new(),
        });
        i = next_idx;
    }

    let lyrics = Lyrics {
        lang: String::new(),
        agents: Vec::new(),
        lines,
    };
    lyrics.is_valid().then_some(lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Quality;

    #[test]
    fn parses_standard_bilingual_and_enhanced_lrc() {
        let std_lrc = r#"
[ti:Sample]
[ar:Artist]
[00:10.50]Hello world
[00:10.50]你好世界
[00:15.00][00:25.250]Chorus line
"#;
        let lyrics = parse(std_lrc).unwrap();
        assert_eq!(lyrics.quality(), Quality::Line);
        assert_eq!(lyrics.lines.len(), 3);
        assert_eq!(lyrics.lines[0].begin_ms, 10_500);
        assert_eq!(lyrics.lines[0].end_ms, 15_000);
        assert_eq!(lyrics.lines[0].text, "Hello world");
        assert_eq!(lyrics.lines[0].translation.as_deref(), Some("你好世界"));
        assert_eq!(lyrics.lines[1].begin_ms, 15_000);
        assert_eq!(lyrics.lines[2].begin_ms, 25_250);
        assert_eq!(lyrics.lines[2].end_ms, 30_250);

        let enhanced = "[00:01.00]<00:01.00>Hel<00:01.50>lo <00:02.00>world";
        let word_lyrics = parse(enhanced).unwrap();
        assert_eq!(word_lyrics.quality(), Quality::Word);
        assert_eq!(word_lyrics.lines[0].syllables.len(), 3);
        assert_eq!(word_lyrics.lines[0].syllables[0].text, "Hel");
        assert_eq!(word_lyrics.lines[0].syllables[0].begin_ms, 1_000);
        assert_eq!(word_lyrics.lines[0].syllables[0].end_ms, 1_500);
        assert_eq!(word_lyrics.lines[0].syllables[2].text, "world");
        assert!(word_lyrics.lines[0].syllables[2].end_ms > 2_000);

        assert!(parse("[ti:Metadata only]").is_none());
    }
}
