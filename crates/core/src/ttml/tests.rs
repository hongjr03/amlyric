use super::*;
use crate::Quality;
fn wrap(body: &str) -> String {
    format!(
        r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xml:lang="en"><body>{body}</body></tt>"#
    )
}
#[test]
fn duet_agents_and_overlapping_parts_keep_independent_lifetimes() {
    let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="a"/><ttm:agent xml:id="b"/></metadata></head><body><div ttm:agent="a"><p begin="1" end="5">first</p></div><p begin="3" end="6" ttm:agent="b">second</p><p begin="7" end="9" ttm:agent="a b">together</p></body></tt>"#;
    let lyrics = parse(xml).unwrap();
    assert!(lyrics.active_lines(500).is_empty());
    let both = lyrics.active_lines(3500);
    assert_eq!(both.len(), 2);
    assert_eq!(lyrics.agent_lane(both[0].0), 0);
    assert_eq!(lyrics.agent_lane(both[1].0), 1);
    let second = lyrics.active_lines(5500);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].0.agents, ["b"]);
    assert_eq!(lyrics.active_lines(7500)[0].0.agents, ["a", "b"]);
}
#[test]
fn background_follows_its_own_timing_after_parent_and_at_paragraph_level() {
    let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="1" end="3" ttm:agent="a">lead<span ttm:role="x-bg" ttm:agent="b" begin="2" end="5"><span begin="2" end="5">echo</span></span></p><p begin="3" end="6" ttm:agent="a">next</p><p begin="4" end="5" ttm:role="x-bg" ttm:agent="b">harmony</p></body></tt>"#;
    let lyrics = parse(xml).unwrap();
    assert_eq!(lyrics.lines[0].text, "lead");
    let active = lyrics.active_lines(4500);
    assert_eq!(active.len(), 3);
    assert_eq!(active.iter().filter(|(_, bg)| *bg).count(), 2);
    assert!(
        active
            .iter()
            .any(|(line, bg)| *bg && line.text == "echo" && line.agents == ["b"])
    );
    let active = lyrics.active_lines(5500);
    assert_eq!(active.len(), 1);
    assert!(!active[0].1);
}
#[test]
fn untimed_background_container_uses_its_timed_span_extent() {
    let lyrics = parse(&wrap(r#"<p begin="1" end="6">lead<span ttm:role="x-bg"><span begin="3" end="4">echo</span></span></p>"#)).unwrap();
    assert_eq!(lyrics.active_lines(2000).len(), 1);
    assert_eq!(lyrics.active_lines(3500).len(), 2);
    assert_eq!(lyrics.active_lines(4500).len(), 1);
}
#[test]
fn background_only_paragraph_keeps_its_voice() {
    let lyrics=parse(&wrap(r#"<p begin="1" end="5"><span ttm:role="x-bg"><span begin="2" end="4">echo</span></span></p>"#)).unwrap();
    assert_eq!(lyrics.quality(), Quality::Word);
    assert!(lyrics.active_lines(1500).is_empty());
    let active = lyrics.active_lines(2500);
    assert_eq!(active.len(), 1);
    assert!(active[0].1);
    assert_eq!(active[0].0.text, "echo");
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
    assert!(l.active_lines(500).is_empty());
}
#[test]
fn backing_span_with_its_own_agent_keeps_that_agent() {
    let l = parse(&wrap(
        r#"<p begin="1" end="6" ttm:agent="a">lead<span ttm:role="x-bg" ttm:agent="b"><span begin="2" end="4">echo</span></span></p>"#,
    ))
    .unwrap();
    assert_eq!(l.lines[0].agents, ["a"]);
    assert_eq!(l.lines[0].background[0].agents, ["b"]);
}
#[test]
fn duet_fixture_shape_keeps_backing_agent_after_timed_lead_spans() {
    let l = parse(r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="a"/><ttm:agent xml:id="b"/></metadata></head><body><p begin="0" end="8" ttm:agent="a"><span begin="0" end="2">one </span><span begin="2" end="7">two</span><span ttm:role="x-bg" ttm:agent="b" begin="2" end="8"><span begin="2" end="8">echo</span></span></p><p begin="2" end="8" ttm:agent="b">second</p></body></tt>"#).unwrap();
    assert_eq!(l.lines[0].agents, ["a"]);
    assert_eq!(l.lines[0].background.len(), 1);
    assert_eq!(
        l.lines[0].background[0].agents,
        ["b"],
        "{:?}",
        l.lines[0].background[0]
    );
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

#[test]
fn inline_translation_and_romanization_never_become_lyric_text() {
    let xml = wrap(
        r#"<p begin="1" end="5" ttm:agent="v1"><span begin="1" end="2">君</span><span begin="2" end="3">の</span><span ttm:role="x-translation" xml:lang="en">your</span><span ttm:role="x-translation" xml:lang="zh-CN">你的</span><span ttm:role="x-roman" xml:lang="ja-Latn">kimi no</span></p>"#,
    );
    let lyrics = parse(&xml).unwrap();
    let line = &lyrics.lines[0];
    assert_eq!(line.text, "君の");
    assert_eq!(line.translation.as_deref(), Some("你的"));
    assert_eq!(line.syllables.len(), 2);
    assert_eq!(lyrics.quality(), Quality::Word);
}

#[test]
fn translation_inside_a_backing_span_stays_with_the_backing_line() {
    let xml = wrap(
        r#"<p begin="1" end="5">lead<span ttm:role="x-bg" begin="2" end="4"><span begin="2" end="4">echo</span><span ttm:role="x-translation" xml:lang="zh-CN">回声</span></span></p>"#,
    );
    let lyrics = parse(&xml).unwrap();
    assert_eq!(lyrics.lines[0].text, "lead");
    assert!(lyrics.lines[0].translation.is_none());
    let backing = &lyrics.lines[0].background[0];
    assert_eq!(backing.text, "echo");
    assert_eq!(backing.translation.as_deref(), Some("回声"));
}

#[test]
fn zero_length_syllable_keeps_the_document_and_its_word_timeline() {
    // Hand-timed lyrics occasionally give a syllable no duration.
    let xml = wrap(
        r#"<p begin="1" end="5"><span begin="1" end="1">You</span><span begin="1" end="2">can</span><span begin="2" end="5">go</span></p>"#,
    );
    let lyrics = parse(&xml).unwrap();
    let line = &lyrics.lines[0];
    assert_eq!(line.text, "Youcango");
    assert_eq!(line.syllables.len(), 3);
    assert_eq!(line.syllables[0].begin_ms, line.syllables[0].end_ms);
    assert_eq!(lyrics.quality(), Quality::Word);
    // A zero-length syllable is never "in progress", so no division by zero: it
    // is simply completed as soon as the next syllable starts.
    assert_eq!(line.highlight_at(500), (0, 0, 0.0));
    assert_eq!(line.highlight_at(999), (0, 0, 0.0));
    assert_eq!(line.highlight_at(1000), (3, 6, 0.0));
    assert_eq!(line.highlight_at(5000), (8, 8, 0.0));
}

#[test]
fn backwards_span_is_still_rejected() {
    let xml = wrap(r#"<p begin="1" end="5"><span begin="3" end="2">x</span></p>"#);
    assert!(parse(&xml).is_none());
}

#[test]
fn head_translation_moves_its_backing_part_to_the_backing_line() {
    // Apple nests the backing translation inside the main line's text.
    let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xml:lang="en"><head><translations><translation xml:lang="zh-Hans"><text for="L1">我只是不想改变心意 <span ttm:role="x-bg">(心意)</span></text><text for="L2"><span ttm:role="x-bg">(只有伴唱)</span></text></translation></translations></head><body><p begin="1" end="4" itunes:key="L1">mind, mind<span ttm:role="x-bg"><span begin="2" end="3">(mind)</span></span></p><p begin="5" end="8" itunes:key="L2">plain<span ttm:role="x-bg"><span begin="6" end="7">(echo)</span></span></p></body></tt>"#;
    let lyrics = parse(xml).unwrap();
    let first = &lyrics.lines[0];
    assert_eq!(first.text, "mind, mind");
    assert_eq!(first.translation.as_deref(), Some("我只是不想改变心意"));
    assert_eq!(first.background[0].text, "mind");
    assert_eq!(first.background[0].translation.as_deref(), Some("心意"));
    // A translation that is only a backing part leaves the line untranslated.
    let second = &lyrics.lines[1];
    assert_eq!(second.translation, None);
    assert_eq!(
        second.background[0].translation.as_deref(),
        Some("只有伴唱")
    );
}

#[test]
fn ruby_readings_are_not_glued_into_the_line() {
    // Japanese lyrics annotate kanji with a reading. Whatever shape it takes,
    // the reading must never be appended to the line as "漢字かんじ".
    let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body>
<p begin="0" end="4"><ruby>漢字<rt>かんじ</rt><rp>(</rp></ruby>を<span ttm:role="x-ruby">よ</span>読む</p>
</body></tt>"#;
    let lyrics = parse(xml).expect("parses");
    assert_eq!(lyrics.lines[0].text, "漢字を読む");
}

#[test]
fn a_backing_vocal_drops_its_redundant_brackets() {
    // Shape taken from the client's own cache: the brackets are attached to the
    // first and last syllable of the backing span.
    let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body>
<p begin="58.611" end="63.683" ttm:agent="v1"><span begin="58.611" end="59.210">Test</span> <span begin="59.210" end="59.597">drive</span><span ttm:role="x-bg"><span begin="62.208" end="62.515">(My</span> <span begin="62.515" end="63.683">baby)</span></span></p>
</body></tt>"#;
    let lyrics = parse(xml).expect("parses");
    let background = &lyrics.lines[0].background[0];
    assert_eq!(background.text, "My baby");
    assert_eq!(background.syllables[0].begin_ms, 62_208);
    assert_eq!(background.syllables[1].end_ms, 63_683);
    // The wipe indexes into the stripped text, so the ranges have to match it.
    assert_eq!(background.syllables[0].text, "My");
    assert_eq!(background.syllables[1].text, "baby");
    assert_eq!(background.syllables[1].end_byte, background.text.len());
}

#[test]
fn brackets_that_are_not_a_matched_pair_are_kept() {
    let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body>
<p begin="0" end="4"><span ttm:role="x-bg">(unclosed</span></p>
<p begin="4" end="8">(lead line)</p>
</body></tt>"#;
    let lyrics = parse(xml).expect("parses");
    assert_eq!(lyrics.lines[0].background[0].text, "(unclosed");
    // Only backing vocals are re-styled; a lead line keeps its own brackets.
    assert_eq!(lyrics.lines[1].text, "(lead line)");
}
