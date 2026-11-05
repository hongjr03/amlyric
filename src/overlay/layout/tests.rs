use super::*;
fn context(run: impl FnOnce(&Painter)) {
    let ctx = egui::Context::default();
    crate::overlay::fonts::install(&ctx);
    let mut run = Some(run);
    let mut out = ctx.run_ui(Default::default(), |ui| run.take().unwrap()(ui.painter()));
    out.textures_delta.clear();
}
#[test]
fn short_text_anchors_left_or_right_never_center() {
    let r = Rect::from_min_size(Pos2::new(100.0, 0.0), Vec2::new(500.0, 40.0));
    assert_eq!(anchored_x(r, 70.0, false), 100.0);
    assert_eq!(anchored_x(r, 70.0, true), 530.0);
}
#[test]
fn line_only_pan_holds_ends_without_fabricating_word_time() {
    let lyrics =
        crate::lyrics::parse(r#"<tt><body><p begin="1" end="11">long line</p></body></tt>"#)
            .unwrap();
    let line = &lyrics.lines[0];
    assert_eq!(timeline_progress(line, 1000), 0.0);
    assert_eq!(timeline_progress(line, 11000), 1.0);
    assert!((timeline_progress(line, 6000) - 0.5).abs() < 0.001);
}
#[test]
fn distant_overlap_never_shrinks_normal_lead_and_translation() {
    let mut lyrics=crate::lyrics::parse(r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="3">正常主唱</p><p begin="4" end="9">long lead</p><p begin="5" end="8" ttm:agent="b">overlap</p><p begin="6" end="7" ttm:role="x-bg">backing</p></body></tt>"#).unwrap();
    for line in &mut lyrics.lines {
        line.translation = Some("translated text".into());
    }
    context(|p| {
        let mut plan = Plan::build(p, Arc::new(lyrics), Vec2::new(536.0, 112.0));
        plan.prepare(p, 1000);
        assert_eq!(plan.display.density, 0.0);
        assert_eq!(plan.display.entries.len(), 1);
        let original = plan.display.entries[0].original.size();
        plan.prepare(p, 6500);
        assert_eq!(plan.display.entries.len(), 3);
        assert_eq!(plan.display.density, 1.0);
        assert_eq!(plan.vertical_offset(6000), 0.0);
        assert!(plan.vertical_offset(7000) > 0.0);
        for e in &plan.display.entries {
            if !plan.voices[e.index].background {
                assert_eq!(e.original.job.sections[0].format.font_id.size, 29.0);
            }
            assert_eq!(e.original.rows.len(), 1);
            assert!(!e.original.elided);
        }
        plan.prepare(p, 1000);
        assert_eq!(plan.display.density, 0.0);
        assert_eq!(plan.display.entries[0].original.size(), original);
    });
}
#[test]
fn backing_entering_never_changes_lead_font_or_dominates_it() {
    let lyrics=crate::lyrics::parse(r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="10">主唱保持字号<span ttm:role="x-bg" begin="3" end="7">伴唱进入</span></p></body></tt>"#).unwrap();
    context(|p| {
        let mut plan = Plan::build(p, Arc::new(lyrics), Vec2::new(536.0, 112.0));
        for ms in [1000, 4000, 8000, 4000] {
            plan.prepare(p, ms);
            for entry in &plan.display.entries {
                let font = entry.original.job.sections[0].format.font_id.size;
                if plan.voices[entry.index].background {
                    assert!(font <= 21.0);
                } else {
                    assert_eq!(font, 29.0);
                }
            }
            assert!(plan.display.height <= 112.0 - plan.display.padding * 2.0 + 0.1);
        }
    });
}
#[test]
fn many_current_voices_stay_separate_and_all_text_scrolls_to_the_end() {
    let xml = format!(
        "<tt><body><p begin=\"0\" end=\"10\">{}</p><p begin=\"1\" end=\"9\">second</p><p begin=\"2\" end=\"8\">third</p></body></tt>",
        "long text ".repeat(40)
    );
    context(|p| {
        let mut plan = Plan::build(
            p,
            Arc::new(crate::lyrics::parse(&xml).unwrap()),
            Vec2::new(420.0, 112.0),
        );
        plan.prepare(p, 4000);
        assert_eq!(plan.display.entries.len(), 3);
        assert!(plan.display.height <= 112.0 - plan.display.padding * 2.0 + 0.1);
        let e = &plan.display.entries[0];
        let v = &plan.voices[e.index];
        assert_eq!(e.original.job.text, v.line.text);
        let width = 304.0;
        assert_eq!(offset(&v.line, &e.original, width, 0, true), 0.0);
        assert!(
            (offset(&v.line, &e.original, width, 10000, true) - (e.original.size().x - width))
                .abs()
                < 0.1
        );
    });
}
#[test]
fn word_scroll_holds_gaps_and_is_seek_deterministic() {
    let xml = format!(
        "<tt><body><p begin=\"0\" end=\"10\"><span begin=\"0\" end=\"2\">{}</span><span begin=\"5\" end=\"9\">{}</span></p></body></tt>",
        "first words ".repeat(10),
        "final words ".repeat(10)
    );
    context(|p| {
        let mut plan = Plan::build(
            p,
            Arc::new(crate::lyrics::parse(&xml).unwrap()),
            Vec2::new(680.0, 220.0),
        );
        plan.prepare(p, 1000);
        let e = &plan.display.entries[0];
        let v = &plan.voices[e.index];
        let at = |ms| offset(&v.line, &e.original, 400.0, ms, true);
        assert_eq!(at(0), 0.0);
        assert_eq!(at(2500), at(4500));
        assert!(at(8000) > at(1000));
        let saved = at(1000);
        let _ = at(9000);
        assert_eq!(at(1000), saved);
        assert!((at(9000) - (e.original.size().x - 400.0)).abs() < 0.1);
    });
}
#[test]
fn single_lead_translation_uses_full_font_in_short_window() {
    let mut lyrics =
        crate::lyrics::parse(r#"<tt><body><p begin="0" end="10">当前主唱</p></body></tt>"#)
            .unwrap();
    lyrics.lines[0].translation = Some("Current translation".into());
    context(|p| {
        let mut plan = Plan::build(p, Arc::new(lyrics), Vec2::new(536.0, 112.0));
        plan.prepare(p, 1000);
        assert_eq!(plan.display.entries.len(), 1);
        assert_eq!(plan.display.density, 0.0);
        assert_eq!(
            plan.display.entries[0].original.job.sections[0]
                .format
                .font_id
                .size,
            29.0
        );
        assert!(plan.display.height <= 72.0);
    });
}
