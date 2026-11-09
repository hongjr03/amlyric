use super::*;
use crate::parse;

/// Deterministic metrics: no fonts, no GPU, same on every host. Wrapping is
/// character-counted so the geometry is reproducible in the parity fixtures.
/// Only the advance width and line count matter; height is the shared contract.
struct Fixed;
impl TextEngine for Fixed {
    fn measure(&self, content: &TextContent) -> TextMetrics {
        let glyph = content.size * 0.5;
        let per_line = (content.max_width / glyph).floor().max(1.0);
        let chars = content.text.chars().count() as f32;
        let lines = (chars / per_line).ceil().max(1.0) as usize;
        TextMetrics {
            width: chars.min(per_line) * glyph,
            lines,
        }
    }
}

fn doc() -> Arc<Lyrics> {
    Arc::new(
        parse(
            r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="4">abc def<span ttm:role="x-bg" begin="1" end="5">hum</span></p><p begin="2" end="6">ghi</p></body></tt>"#,
        )
        .unwrap(),
    )
}

fn place(right: bool, bottom: bool) -> Placement {
    Placement {
        anchor: Pos2::new(
            if right { 800.0 } else { 40.0 },
            if bottom { 600.0 } else { 100.0 },
        ),
        direction: Direction { right, bottom },
    }
}

#[test]
fn the_original_meets_the_cover_on_its_own_edge_in_all_four_directions() {
    for right in [false, true] {
        for bottom in [false, true] {
            let mut plan = Plan::build(doc(), 400.0, right, None);
            let scene = plan.update(&Fixed, 500, Instant::now(), place(right, bottom), true);
            assert_eq!(scene.cover, place(right, bottom).cover());
            let lead = scene
                .surfaces
                .iter()
                .find(|s| s.role == Role::Lead)
                .unwrap();
            // One short line: the bubble is exactly as tall as the cover.
            assert_eq!(lead.rect.height(), COVER);
            if bottom {
                assert_eq!(lead.rect.top(), scene.cover.top());
            } else {
                assert_eq!(lead.rect.bottom(), scene.cover.bottom());
            }
            if right {
                assert_eq!(lead.rect.right(), scene.cover.left() - HORIZONTAL);
            } else {
                assert_eq!(lead.rect.left(), scene.cover.right() + HORIZONTAL);
            }
        }
    }
}

#[test]
fn translation_keeps_the_related_gap_on_the_growing_side() {
    let xml = r#"<tt><body><p begin="0" end="4">abc</p></body></tt>"#;
    let mut lyrics = parse(xml).unwrap();
    lyrics.lines[0].translation = Some("translated".into());
    for bottom in [false, true] {
        let mut plan = Plan::build(Arc::new(lyrics.clone()), 400.0, false, None);
        let scene = plan.update(&Fixed, 500, Instant::now(), place(false, bottom), true);
        let lead = &scene.surfaces[0];
        let tr = &scene.surfaces[1];
        assert_eq!(lead.role, Role::Lead);
        assert_eq!(tr.role, Role::Translation);
        if bottom {
            assert_eq!(tr.rect.top() - lead.rect.bottom(), RELATED_GAP);
        } else {
            assert_eq!(lead.rect.top() - tr.rect.bottom(), RELATED_GAP);
        }
        assert_eq!(tr.rect.left(), lead.rect.left());
    }
}

#[test]
fn finished_voice_holds_at_full_opacity_then_fades_and_releases_its_slot() {
    let start = Instant::now();
    let single = Arc::new(parse(r#"<tt><body><p begin="0" end="4">abc</p></body></tt>"#).unwrap());
    let mut plan = Plan::build(single, 400.0, false, None);
    let at = |ms: u64| start + Duration::from_millis(ms);
    let scene = plan.update(&Fixed, 3990, at(0), place(false, true), true);
    assert_eq!(scene.surfaces.len(), 1);
    let scene = plan.update(&Fixed, 4000, at(10), place(false, true), false);
    assert_eq!(scene.surfaces.len(), 1);
    assert_eq!(scene.surfaces[0].opacity, 1.0);
    let scene = plan.update(&Fixed, 4200, at(200), place(false, true), false);
    assert_eq!(scene.surfaces[0].opacity, 1.0);
    let scene = plan.update(&Fixed, 4300, at(300), place(false, true), false);
    assert!(scene.surfaces[0].opacity < 1.0 && scene.surfaces[0].opacity > 0.0);
    let scene = plan.update(&Fixed, 4430, at(430), place(false, true), false);
    assert!(scene.surfaces.is_empty());
}

#[test]
fn a_seek_keeps_only_voices_that_are_singing_now() {
    let start = Instant::now();
    let mut plan = Plan::build(doc(), 400.0, false, None);
    let scene = plan.update(&Fixed, 3500, start, place(false, true), true);
    assert_eq!(scene.surfaces.len(), 3, "two leads and one backing");
    let scene = plan.update(
        &Fixed,
        9000,
        start + Duration::from_millis(16),
        place(false, true),
        false,
    );
    assert!(scene.surfaces.is_empty());
    let scene = plan.update(
        &Fixed,
        500,
        start + Duration::from_millis(32),
        place(false, true),
        false,
    );
    assert_eq!(scene.surfaces.len(), 1, "only the first lead is active");
    assert_eq!(scene.surfaces[0].opacity, 1.0);
}

#[test]
fn a_backing_voice_keeps_its_own_translation() {
    let lyrics = Arc::new(
        parse(
            r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="4">lead<span ttm:role="x-bg" begin="1" end="5"><span begin="1" end="2">hum</span><span ttm:role="x-translation" xml:lang="zh-CN">哼</span></span><span ttm:role="x-translation" xml:lang="zh-CN">主唱</span></p></body></tt>"#,
        )
        .unwrap(),
    );
    let mut plan = Plan::build(lyrics, 400.0, false, None);
    let scene = plan.update(&Fixed, 1500, Instant::now(), place(false, false), true);
    let text = |surface: &Surface| surface.content.as_ref().map(|c| c.text.to_string());
    let lead = scene
        .surfaces
        .iter()
        .find(|s| s.role == Role::Lead)
        .unwrap();
    let backing = scene
        .surfaces
        .iter()
        .find(|s| s.role == Role::Backing)
        .unwrap();
    assert_eq!(text(lead).as_deref(), Some("lead"));
    assert_eq!(text(backing).as_deref(), Some("hum"));
    let translations: Vec<_> = scene
        .surfaces
        .iter()
        .filter(|s| s.role == Role::Translation)
        .collect();
    assert_eq!(translations.len(), 2);
    for surface in translations {
        let expected = if surface.voice == lead.voice {
            "主唱"
        } else {
            "哼"
        };
        assert_eq!(
            surface.voice,
            Some(if expected == "主唱" {
                lead.voice.unwrap()
            } else {
                backing.voice.unwrap()
            })
        );
        assert_eq!(text(surface).as_deref(), Some(expected));
    }
}
