use super::*;
use crate::lyrics::Lyrics;
use std::time::{Duration, Instant};
fn context(run: impl FnOnce(&Painter)) {
    let ctx = egui::Context::default();
    crate::overlay::fonts::install(&ctx);
    let mut run = Some(run);
    let mut out = ctx.run_ui(Default::default(), |ui| run.take().unwrap()(ui.painter()));
    out.textures_delta.clear();
}
fn fixture() -> Arc<Lyrics> {
    let mut lyrics=crate::lyrics::parse(r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="7">主唱<span ttm:role="x-bg" begin="2" end="9">伴唱</span></p><p begin="3" end="6" ttm:agent="b">另一主唱</p><p begin="11" end="14">沿着没有名字的街道把远处的灯光带回身旁</p></body></tt>"#).unwrap();
    lyrics.lines[0].translation = Some("Translation follows the original".into());
    Arc::new(lyrics)
}
fn placement(right: bool, bottom: bool) -> Placement {
    Placement {
        anchor: Pos2::new(
            if right { 850.0 } else { 40.0 },
            if bottom { 700.0 } else { 150.0 },
        ),
        direction: Direction { right, bottom },
    }
}
#[test]
fn baseline_equal_height_and_common_edges_in_all_four_directions() {
    context(|p| {
        for right in [false, true] {
            for bottom in [false, true] {
                let mut plan = Plan::build(fixture(), 400.0, right, None);
                let now = Instant::now();
                let scene =
                    plan.update(&EguiText::new(p), 1000, now, placement(right, bottom), true);
                let lead = &scene.surfaces[0];
                let tr = &scene.surfaces[1];
                assert_eq!(lead.role, Role::Lead);
                assert_eq!(lead.rect.height(), scene.cover.height());
                assert_eq!(lead.rect.top(), scene.cover.top());
                assert_eq!(lead.rect.bottom(), scene.cover.bottom());
                if bottom {
                    assert_eq!(tr.rect.top() - lead.rect.bottom(), RELATED_GAP);
                } else {
                    assert_eq!(lead.rect.top() - tr.rect.bottom(), RELATED_GAP);
                }
                let edge = |r: Rect| if right { r.right() } else { r.left() };
                assert!((edge(lead.rect) - edge(tr.rect)).abs() < 0.01);
                let scene = plan.update(
                    &EguiText::new(p),
                    4000,
                    now + Duration::from_millis(30),
                    placement(right, bottom),
                    true,
                );
                assert_eq!(
                    scene
                        .surfaces
                        .iter()
                        .filter(|s| s.role == Role::Lead)
                        .count(),
                    2
                );
                assert!(
                    scene
                        .surfaces
                        .iter()
                        .all(|s| (edge(s.rect) - edge(scene.surfaces[0].rect)).abs() < 0.01)
                );
                for (i, a) in scene.surfaces.iter().enumerate() {
                    for b in scene.surfaces.iter().skip(i + 1) {
                        assert!(!a.rect.intersects(b.rect));
                    }
                }
            }
        }
    });
}
#[test]
fn accompaniment_never_resizes_main_text_and_can_outlive_its_parent() {
    context(|p| {
        let mut plan = Plan::build(fixture(), 400.0, false, None);
        let now = Instant::now();
        plan.update(&EguiText::new(p), 1000, now, placement(false, true), true);
        let original = plan.entry(0).unwrap().prepared.original.size;
        for (step, ms) in [2500, 4000, 6500, 7500, 9500, 4000].into_iter().enumerate() {
            let scene = plan.update(
                &EguiText::new(p),
                ms,
                now + Duration::from_secs(step as u64 + 1),
                placement(false, true),
                true,
            );
            for (i, e) in plan.iter() {
                if !plan.is_background(i) {
                    assert_eq!(e.prepared.original.content.size, 29.0);
                }
                if i == 0 {
                    assert_eq!(e.prepared.original.size, original);
                }
            }
            if ms == 7500 {
                assert_eq!(scene.surfaces.len(), 1);
                assert_eq!(scene.surfaces[0].role, Role::Backing);
            }
            if ms == 9500 {
                assert!(scene.surfaces.is_empty());
            }
        }
    });
}
#[test]
fn wrapped_original_stays_complete_above_fixed_single_line_cover_baseline() {
    context(|p| {
        let mut plan = Plan::build(fixture(), 260.0, false, None);
        let scene = plan.update(
            &EguiText::new(p),
            12000,
            Instant::now(),
            placement(false, true),
            true,
        );
        let (_, entry) = plan.iter().next().unwrap();
        let original = &entry.prepared.original;
        assert!(original.lines > 1);
        assert_eq!(
            &*original.content.text,
            plan.voice(3).unwrap().text.as_str()
        );
        assert_eq!(original.content.size, 29.0);
        assert_eq!(scene.cover.size(), Vec2::splat(COVER));
        assert!(original.size.y > COVER);
        assert!(scene.surfaces[0].rect.top() < scene.cover.top());
        assert_eq!(scene.surfaces[0].rect.bottom(), scene.cover.bottom());
    });
}
#[test]
fn reflow_is_continuous_and_retiring_entries_hold_their_slot_until_faded() {
    context(|p| {
        let mut plan = Plan::build(fixture(), 400.0, false, None);
        let start = Instant::now();
        let place = placement(false, true);
        plan.update(&EguiText::new(p), 2900, start, place, true);
        let before = plan.entry(0).unwrap().position;
        plan.update(
            &EguiText::new(p),
            3020,
            start + Duration::from_millis(120),
            place,
            false,
        );
        let first = &plan.entry(0).unwrap();
        assert_ne!(first.position, first.target);
        assert!((first.position.y - before.y).abs() < (first.target.y - before.y).abs());
        plan.update(
            &EguiText::new(p),
            5990,
            start + Duration::from_millis(200),
            place,
            true,
        );
        plan.update(
            &EguiText::new(p),
            6001,
            start + Duration::from_millis(220),
            place,
            false,
        );
        assert!(plan.entry(2).is_some());
        plan.update(
            &EguiText::new(p),
            6080,
            start + Duration::from_millis(300),
            place,
            false,
        );
        assert_eq!(plan.entry(2).unwrap().opacity, 1.0);
        plan.update(
            &EguiText::new(p),
            6320,
            start + Duration::from_millis(540),
            place,
            false,
        );
        assert!(plan.entry(2).unwrap().opacity > 0.0 && plan.entry(2).unwrap().opacity < 1.0);
        plan.update(
            &EguiText::new(p),
            6420,
            start + Duration::from_millis(640),
            place,
            false,
        );
        assert!(!plan.entry(2).is_some());
        let lead = &plan.entry(0).unwrap();
        assert_ne!(lead.position, lead.target);
    });
}
#[test]
fn hold_ends_on_schedule_with_reduced_motion_and_does_not_delay_other_voices() {
    context(|p| {
        for reduced in [false, true] {
            let mut plan = Plan::build(fixture(), 400.0, false, None);
            let start = Instant::now();
            let place = placement(false, true);
            plan.update(&EguiText::new(p), 5990, start, place, true);
            // The first end frame arrives 100 ms late; it consumes that part of the hold.
            plan.update(
                &EguiText::new(p),
                6100,
                start + Duration::from_millis(110),
                place,
                reduced,
            );
            assert_eq!(plan.entry(2).unwrap().opacity, 1.0);
            plan.update(
                &EguiText::new(p),
                6239,
                start + Duration::from_millis(249),
                place,
                reduced,
            );
            assert_eq!(plan.entry(2).unwrap().opacity, 1.0);
            plan.update(
                &EguiText::new(p),
                6240,
                start + Duration::from_millis(250),
                place,
                reduced,
            );
            assert_eq!(plan.entry(2).is_some(), !reduced);
            if !reduced {
                plan.update(
                    &EguiText::new(p),
                    6330,
                    start + Duration::from_millis(340),
                    place,
                    reduced,
                );
                assert!((plan.entry(2).unwrap().opacity - 0.5).abs() < 0.01);
                // Paused playback does not resurrect an expired bubble; exit motion can settle.
                plan.update(
                    &EguiText::new(p),
                    6330,
                    start + Duration::from_millis(440),
                    place,
                    reduced,
                );
                assert!(!plan.entry(2).is_some());
            }
            assert!(plan.entry(0).is_some());
            assert!(plan.entry(1).is_some());
        }
        let mut plan = Plan::build(fixture(), 400.0, false, None);
        let start = Instant::now();
        let place = placement(false, true);
        plan.update(&EguiText::new(p), 6900, start, place, true);
        plan.update(
            &EguiText::new(p),
            7100,
            start + Duration::from_millis(200),
            place,
            false,
        );
        assert!(plan.entry(0).is_some()); // parent is holding
        assert!(plan.entry(1).is_some()); // backing continues singing
        plan.update(
            &EguiText::new(p),
            7500,
            start + Duration::from_millis(600),
            place,
            false,
        );
        assert!(!plan.entry(0).is_some());
        assert!(plan.entry(1).is_some());
    });
}
#[test]
fn next_line_enters_on_its_ttml_start_while_previous_line_holds() {
    context(|p| {
        let lyrics = Arc::new(crate::lyrics::parse(
            r#"<tt><body><p begin="0" end="1">First</p><p begin="1" end="2">Next</p></body></tt>"#,
        ).unwrap());
        let mut plan = Plan::build(lyrics, 400.0, false, None);
        let start = Instant::now();
        let place = placement(false, true);
        plan.update(&EguiText::new(p), 990, start, place, true);
        plan.update(
            &EguiText::new(p),
            1000,
            start + Duration::from_millis(10),
            place,
            false,
        );
        assert_eq!(plan.len(), 2);
        assert_eq!(plan.entry(0).unwrap().opacity, 1.0);
        assert_eq!(
            plan.entry(1).unwrap().appeared,
            start + Duration::from_millis(10)
        );
        plan.update(
            &EguiText::new(p),
            1200,
            start + Duration::from_millis(210),
            place,
            false,
        );
        assert_eq!(plan.entry(0).unwrap().opacity, 1.0);
        assert!(plan.entry(1).unwrap().opacity > 0.9);
        // A seek even into the hold interval rebuilds from active vocals only.
        plan.update(
            &EguiText::new(p),
            1800,
            start + Duration::from_millis(226),
            place,
            false,
        );
        plan.update(
            &EguiText::new(p),
            1100,
            start + Duration::from_millis(242),
            place,
            false,
        );
        assert!(!plan.entry(0).is_some());
        assert!(plan.entry(1).is_some());
    });
}
#[test]
fn seeking_never_replays_expired_bubbles_and_the_gap_has_no_history() {
    context(|p| {
        let mut plan = Plan::build(fixture(), 400.0, false, None);
        let now = Instant::now();
        let place = placement(false, true);
        plan.update(&EguiText::new(p), 4000, now, place, true);
        assert_eq!(plan.len(), 3);
        let scene = plan.update(
            &EguiText::new(p),
            10000,
            now + Duration::from_millis(16),
            place,
            false,
        );
        assert!(scene.surfaces.is_empty());
        let scene = plan.update(
            &EguiText::new(p),
            1000,
            now + Duration::from_millis(32),
            place,
            false,
        );
        assert_eq!(scene.surfaces.len(), 2);
        assert!(scene.surfaces.iter().all(|s| s.opacity == 1.0));
    });
}
#[test]
fn each_voice_keeps_its_own_cover_tone_and_backing_keeps_its_singer() {
    let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="a"/><ttm:agent xml:id="b"/></metadata></head><body><p begin="0" end="8" ttm:agent="a">lead<span ttm:role="x-bg" ttm:agent="b" begin="2" end="8">echo</span></p><p begin="2" end="8" ttm:agent="b">second</p></body></tt>"#;
    let lyrics = Arc::new(crate::lyrics::parse(xml).unwrap());
    let cover = amlyric_core::cover::Cover::filled(16, 16, [120, 60, 30]);
    let voices = crate::overlay::voices::Voices::build(Some(&cover), &lyrics);
    let a = voices.tone(&["a".into()]).unwrap().0;
    let b = voices.tone(&["b".into()]).unwrap().0;
    assert_ne!(a, b, "two singers must not share a tone");
    context(|p| {
        let mut plan = Plan::build(lyrics.clone(), 400.0, false, Some(&voices));
        let scene = plan.update(
            &EguiText::new(p),
            3000,
            Instant::now(),
            Placement {
                anchor: Pos2::new(40.0, 40.0),
                direction: Direction::default(),
            },
            true,
        );
        let tints: Vec<[f32; 3]> = scene.surfaces.iter().map(|s| s.tint).collect();
        assert!(tints.contains(&a) && tints.contains(&b), "{tints:?}");
        let backing: Vec<[f32; 3]> = scene
            .surfaces
            .iter()
            .filter(|s| s.role == Role::Backing)
            .map(|s| s.tint)
            .collect();
        assert_eq!(backing, vec![b], "backing must follow its own singer");
    });
}

#[test]
fn rounded_hit_testing_excludes_corners_and_gaps() {
    let cover = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::splat(64.0));
    let bubble = Rect::from_min_size(Pos2::new(98.0, 20.0), Vec2::new(200.0, 64.0));
    let scene = Scene {
        cover,
        surfaces: vec![Surface {
            rect: bubble,
            opacity: 1.0,
            role: Role::Lead,
            tint: [1.0; 3],
            mesh: 1.0,
            content: None,
            line: None,
            voice: None,
        }],
    };
    assert!(scene.hit(cover.center()));
    assert!(scene.hit(bubble.center()));
    assert!(!scene.hit(Pos2::new(91.0, 50.0)));
    assert!(!scene.hit(cover.min));
}
#[test]
fn full_sequence_keeps_visible_bubbles_separate_in_every_corner() {
    context(|p| {
        for right in [false, true] {
            for bottom in [false, true] {
                let mut plan = Plan::build(fixture(), 400.0, right, None);
                let start = Instant::now();
                for frame in 0..900 {
                    let elapsed = Duration::from_secs_f64(frame as f64 / 60.0);
                    let scene = plan.update(
                        &EguiText::new(p),
                        elapsed.as_millis() as i64,
                        start + elapsed,
                        placement(right, bottom),
                        false,
                    );
                    let visible: Vec<_> =
                        scene.surfaces.iter().filter(|s| s.opacity > 0.5).collect();
                    for (i, a) in visible.iter().enumerate() {
                        for b in visible.iter().skip(i + 1) {
                            assert!(
                                !a.rect.intersects(b.rect),
                                "collision at {frame}, {right}/{bottom}: {:?} {:?}",
                                a,
                                b
                            );
                        }
                    }
                }
            }
        }
    });
}
#[test]
fn dragging_translates_every_active_bubble_without_rebuilding_or_resizing_it() {
    context(|p| {
        let mut plan = Plan::build(fixture(), 400.0, false, None);
        let now = Instant::now();
        let place = placement(false, true);
        let before = plan.update(&EguiText::new(p), 4000, now, place, true);
        let shifted = Placement {
            anchor: place.anchor + Vec2::new(80.0, -40.0),
            ..place
        };
        let after = plan.update(
            &EguiText::new(p),
            4000,
            now + Duration::from_millis(16),
            shifted,
            false,
        );
        for (a, b) in before.surfaces.iter().zip(&after.surfaces) {
            assert_eq!(a.rect.size(), b.rect.size());
            assert!((b.rect.min - a.rect.min - Vec2::new(80.0, -40.0)).length() < 0.01);
        }
    });
}
#[test]
fn wrapped_highlighting_uses_real_ttml_time_and_seek_is_deterministic() {
    let lyrics=crate::lyrics::parse(r#"<tt><body><p begin="0" end="8"><span begin="0" end="3">穿过城市的灯火</span><span begin="5" end="8">慢慢走向远方</span></p></body></tt>"#).unwrap();
    context(|p| {
        let line = &lyrics.lines[0];
        let g = shape(p, &line.text, 29.0, 150.0, false, true, false);
        assert!(g.rows.len() > 1);
        assert_eq!(
            highlight_rects(line, &g, 3500),
            highlight_rects(line, &g, 4500)
        );
        let early = highlight_rects(line, &g, 1000);
        let late = highlight_rects(line, &g, 7000);
        let area = |rs: Vec<Rect>| rs.iter().map(|r| r.width() * r.height()).sum::<f32>();
        assert!(area(late) > area(early.clone()));
        assert_eq!(early, highlight_rects(line, &g, 1000));
        assert!(
            line.syllables
                .iter()
                .all(|s| line.text.get(s.start_byte..s.end_byte) == Some(s.text.as_str()))
        );
    });
}
