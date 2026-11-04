//! Fixed viewport, active vocal blocks and independent horizontal overflow.
use crate::ttml::{Line, Lyrics};
use egui::{Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Vec2};
use std::{collections::HashMap, sync::Arc, time::Instant};

pub const PAD: f32 = 20.0;
pub const COVER: f32 = 56.0;
pub const GAP: f32 = 20.0;
const DIM: Color32 = Color32::from_rgb(196, 201, 207);
const WHITE: Color32 = Color32::from_rgb(250, 250, 248);
const SECOND: Color32 = Color32::from_rgb(226, 237, 249);
const TRANSLATION: Color32 = Color32::from_rgb(206, 211, 217);

pub fn shape(
    painter: &Painter,
    text: &str,
    size: f32,
    width: f32,
    hant: bool,
    bold: bool,
) -> Arc<Galley> {
    text_shape(painter, text, size, width, hant, bold, true)
}
fn text_shape(
    painter: &Painter,
    text: &str,
    size: f32,
    width: f32,
    hant: bool,
    bold: bool,
    wrap: bool,
) -> Arc<Galley> {
    let family = match (bold, hant) {
        (true, true) => "amlyric-display-hant",
        (true, false) => "amlyric-display",
        (false, true) => "amlyric-regular-hant",
        (false, false) => "amlyric-regular",
    };
    let mut job = egui::text::LayoutJob::simple(
        text.into(),
        FontId::new(size, FontFamily::Name(family.into())),
        Color32::PLACEHOLDER,
        width,
    );
    job.sections[0].format.line_height = Some(size * 1.4);
    job.break_on_newline = wrap;
    painter.layout_job(job)
}
/// Byte ranges always refer to the untouched original text.
pub fn highlight_rects(line: &Line, galley: &Galley, ms: i64) -> Vec<Rect> {
    let (start, end, progress) = line.highlight_at(ms);
    let start = line.text[..start].chars().count();
    let end = line.text[..end].chars().count();
    let mut base = 0;
    let mut spans = Vec::new();
    for row in &galley.rows {
        let x = |i: usize| row.glyphs.get(i).map(|g| g.pos.x).unwrap_or(row.size.x);
        let a = start.saturating_sub(base).min(row.glyphs.len());
        let b = end.saturating_sub(base).min(row.glyphs.len());
        spans.push((row.rect(), x(a), x(b)));
        base += row.glyphs.len() + usize::from(row.ends_with_newline);
    }
    let mut remaining = spans.iter().map(|(_, a, b)| (b - a).max(0.0)).sum::<f32>() * progress;
    spans
        .into_iter()
        .filter_map(|(rect, a, b)| {
            let filled = remaining.min((b - a).max(0.0));
            remaining -= filled;
            let width = a + filled;
            (width > 0.0).then(|| Rect::from_min_size(rect.min, Vec2::new(width, rect.height())))
        })
        .collect()
}
/// Display schedule for untimed words/translations; never a fabricated word clock.
fn timeline_progress(line: &Line, ms: i64) -> f32 {
    interval_progress(line.begin_ms, line.end_ms, ms)
}
fn interval_progress(begin: i64, end: i64, ms: i64) -> f32 {
    let duration = (end - begin).max(1) as f32;
    let hold = (duration * 0.12).min(900.0);
    ((ms.saturating_sub(begin) as f32 - hold) / (duration - 2.0 * hold).max(1.0)).clamp(0.0, 1.0)
}
fn offset(line: &Line, galley: &Galley, width: f32, ms: i64, word_timed: bool) -> f32 {
    let overflow = (galley.size().x - width).max(0.0);
    if overflow == 0.0 {
        return 0.0;
    }
    if word_timed && !line.syllables.is_empty() {
        let cursor = highlight_rects(line, galley, ms)
            .iter()
            .map(|r| r.right())
            .fold(0.0, f32::max);
        (cursor - width * 0.68).clamp(0.0, overflow)
    } else {
        timeline_progress(line, ms) * overflow
    }
}
fn anchored_x(area: Rect, text_width: f32, right: bool) -> f32 {
    if right && text_width < area.width() {
        area.right() - text_width
    } else {
        area.left()
    }
}
fn condensed_text(
    painter: &Painter,
    text: &str,
    size: f32,
    hant: bool,
    bold: bool,
    leading: f32,
) -> Arc<Galley> {
    let g = text_shape(painter, text, size, f32::INFINITY, hant, bold, false);
    let mut job = (*g.job).clone();
    job.sections[0].format.line_height = Some(size * leading);
    painter.layout_job(job)
}
fn text_bounds(g: &Galley) -> Rect {
    g.rect.union(g.mesh_bounds)
}
struct Voice {
    line: Line,
    background: bool,
    right: bool,
}
struct Prepared {
    index: usize,
    original: Arc<Galley>,
    translation: Option<Arc<Galley>>,
    gap: f32,
}
impl Prepared {
    fn height(&self) -> f32 {
        text_bounds(&self.original).height()
            + self
                .translation
                .as_ref()
                .map_or(0.0, |tr| text_bounds(tr).height() + self.gap)
    }
}
#[derive(Default)]
struct Display {
    active: Vec<usize>,
    entries: Vec<Prepared>,
    height: f32,
    density: f32,
    padding: f32,
    lane_gap: f32,
    top: f32,
}
pub struct Plan {
    lyrics: Arc<Lyrics>,
    size: Vec2,
    pixels_per_point: f32,
    voices: Vec<Voice>,
    lookup: HashMap<usize, usize>,
    display: Display,
    frame_at: Instant,
}
impl Plan {
    pub fn matches(&self, lyrics: &Arc<Lyrics>, size: Vec2, ppp: f32) -> bool {
        Arc::ptr_eq(&self.lyrics, lyrics) && self.size == size && self.pixels_per_point == ppp
    }
    pub fn build(painter: &Painter, lyrics: Arc<Lyrics>, size: Vec2) -> Self {
        fn collect<'a>(lines: &'a [Line], bg: bool, out: &mut Vec<(&'a Line, bool)>) {
            for line in lines {
                if !line.text.is_empty() {
                    out.push((line, bg || line.is_background));
                }
                collect(&line.background, true, out);
            }
        }
        let mut flat = Vec::new();
        collect(&lyrics.lines, false, &mut flat);
        let lookup = flat
            .iter()
            .enumerate()
            .map(|(i, (line, _))| (*line as *const Line as usize, i))
            .collect();
        let voices = flat
            .into_iter()
            .map(|(line, bg)| Voice {
                line: line.clone(),
                background: bg,
                right: !lyrics.agent_lane(line).is_multiple_of(2),
            })
            .collect();
        Self {
            lyrics,
            size,
            pixels_per_point: painter.ctx().pixels_per_point(),
            voices,
            lookup,
            display: Display::default(),
            frame_at: Instant::now(),
        }
    }
    fn active(&self, ms: i64) -> Vec<usize> {
        let mut active: Vec<_> = self
            .lyrics
            .active_lines(ms)
            .iter()
            .filter_map(|(line, _)| self.lookup.get(&(*line as *const Line as usize)).copied())
            .collect();
        active.sort_by_key(|i| {
            let v = &self.voices[*i];
            (v.background, v.line.begin_ms, v.right)
        });
        active
    }
    fn prepare(&mut self, painter: &Painter, ms: i64) {
        let active = self.active(ms);
        if active == self.display.active {
            return;
        }
        let mut padding = PAD;
        let hant = self
            .lyrics
            .lang
            .split('+')
            .next()
            .unwrap_or("")
            .contains("Hant");
        let tr_hant = self
            .lyrics
            .lang
            .split('+')
            .nth(1)
            .unwrap_or("")
            .contains("Hant");
        let mut density = 0.0;
        let mut entries = Vec::new();
        let mut height = 0.0;
        let mut lane_gap = 10.0;
        // Lead font is invariant. Crowding compresses leading/spacing before
        // reducing subordinate text; future overlaps reserve no space.
        for step in 0..=20 {
            density = step as f32 / 20.0;
            let spacing = (density * 2.0).min(1.0);
            let auxiliary = (density * 2.0 - 1.0).max(0.0);
            let leading = 1.4 - 0.4 * spacing;
            padding = PAD - 17.0 * spacing;
            lane_gap = 10.0 - 9.5 * spacing;
            entries = active
                .iter()
                .map(|i| {
                    let v = &self.voices[*i];
                    Prepared {
                        index: *i,
                        original: condensed_text(
                            painter,
                            &v.line.text,
                            if v.background {
                                21.0 - 9.0 * auxiliary
                            } else {
                                29.0
                            },
                            hant,
                            !v.background,
                            leading,
                        ),
                        translation: v.line.translation.as_ref().filter(|s| !s.is_empty()).map(
                            |s| {
                                condensed_text(
                                    painter,
                                    s,
                                    if v.background {
                                        13.0 - 4.0 * auxiliary
                                    } else {
                                        15.0 - 4.0 * auxiliary
                                    },
                                    tr_hant,
                                    false,
                                    leading,
                                )
                            },
                        ),
                        gap: 4.0 - 3.5 * spacing,
                    }
                })
                .collect();
            height = entries.iter().map(Prepared::height).sum::<f32>()
                + entries.len().saturating_sub(1) as f32 * lane_gap;
            if height <= self.size.y - padding * 2.0 + 0.1 {
                break;
            }
        }
        let available = (self.size.y - padding * 2.0).max(1.0);
        let old_top = self.display.top.clamp(0.0, (available - height).max(0.0));
        let first = self.display.entries.is_empty();
        self.display = Display {
            active,
            entries,
            height,
            density,
            padding,
            lane_gap,
            top: if first {
                ((available - height) * 0.5).max(0.0)
            } else {
                old_top
            },
        };
    }
    fn vertical_offset(&self, ms: i64) -> f32 {
        let overflow = (self.display.height - (self.size.y - self.display.padding * 2.0)).max(0.0);
        let begin = self
            .display
            .active
            .iter()
            .map(|i| self.voices[*i].line.begin_ms)
            .max()
            .unwrap_or(0);
        let end = self
            .display
            .active
            .iter()
            .map(|i| self.voices[*i].line.end_ms)
            .min()
            .unwrap_or(0);
        overflow * interval_progress(begin, end, ms)
    }
    pub fn activity(&self, ms: i64) -> f32 {
        self.active(ms)
            .iter()
            .map(|i| {
                let v = &self.voices[*i];
                let pulse = v
                    .line
                    .syllables
                    .iter()
                    .find(|s| s.begin_ms <= ms && ms < s.end_ms)
                    .map(|s| {
                        let p = (ms - s.begin_ms) as f32 / (s.end_ms - s.begin_ms) as f32;
                        (std::f32::consts::PI * p).sin()
                    })
                    .unwrap_or(if ms < v.line.end_ms { 0.3 } else { 0.0 });
                pulse * if v.background { 0.25 } else { 0.7 }
            })
            .sum::<f32>()
            .min(1.0)
    }
    pub fn draw(&mut self, painter: &Painter, rect: Rect, ms: i64) {
        self.prepare(painter, ms);
        debug_assert!((0.0..=1.0).contains(&self.display.density));
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.frame_at)
            .as_secs_f32()
            .min(0.1);
        self.frame_at = now;
        let target =
            ((self.size.y - self.display.padding * 2.0 - self.display.height) * 0.5).max(0.0);
        self.display.top += (target - self.display.top) * (1.0 - (-dt * 15.0).exp());
        if (target - self.display.top).abs() > 0.1 {
            painter.ctx().request_repaint();
        }
        let area = Rect::from_min_max(
            Pos2::new(
                rect.left() + PAD + COVER + GAP,
                rect.top() + self.display.padding,
            ),
            Pos2::new(rect.right() - PAD, rect.bottom() - self.display.padding),
        );
        let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
        let mut y = area.top() + self.display.top - self.vertical_offset(ms);
        for prepared in &self.display.entries {
            let voice = &self.voices[prepared.index];
            let (left, width) = (area.left(), area.width());
            let lane = Rect::from_min_size(
                Pos2::new(left, y),
                Vec2::new(width, text_bounds(&prepared.original).height()),
            );
            draw_text(&painter, &prepared.original, lane, voice, ms, true);
            if let Some(tr) = &prepared.translation {
                let lane = Rect::from_min_size(
                    Pos2::new(left, lane.bottom() + prepared.gap),
                    Vec2::new(width, text_bounds(tr).height()),
                );
                draw_text(&painter, tr, lane, voice, ms, false);
            }
            y += prepared.height() + self.display.lane_gap;
        }
    }
}
fn draw_text(
    painter: &Painter,
    text: &Arc<Galley>,
    lane: Rect,
    voice: &Voice,
    ms: i64,
    original: bool,
) {
    let x = anchored_x(lane, text.size().x, voice.right)
        - offset(&voice.line, text, lane.width(), ms, original);
    let origin = Pos2::new(x, lane.top() - text_bounds(text).top());
    let painter = painter.with_clip_rect(lane.intersect(painter.clip_rect()));
    painter.galley(
        origin,
        text.clone(),
        if !original {
            TRANSLATION
        } else if voice.background {
            Color32::from_rgb(161, 171, 185)
        } else {
            DIM
        },
    );
    if original {
        let bright = if voice.background {
            Color32::from_rgb(209, 219, 230)
        } else if voice.right {
            SECOND
        } else {
            WHITE
        };
        for rect in highlight_rects(&voice.line, text, ms) {
            painter
                .with_clip_rect(
                    rect.translate(origin.to_vec2())
                        .intersect(painter.clip_rect()),
                )
                .galley(origin, text.clone(), bright);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context(run: impl FnOnce(&Painter)) {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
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
            crate::ttml::parse(r#"<tt><body><p begin="1" end="11">long line</p></body></tt>"#)
                .unwrap();
        let line = &lyrics.lines[0];
        assert_eq!(timeline_progress(line, 1000), 0.0);
        assert_eq!(timeline_progress(line, 11000), 1.0);
        assert!((timeline_progress(line, 6000) - 0.5).abs() < 0.001);
    }
    #[test]
    fn distant_overlap_never_shrinks_normal_lead_and_translation() {
        let mut lyrics=crate::ttml::parse(r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="3">正常主唱</p><p begin="4" end="9">long lead</p><p begin="5" end="8" ttm:agent="b">overlap</p><p begin="6" end="7" ttm:role="x-bg">backing</p></body></tt>"#).unwrap();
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
        let lyrics=crate::ttml::parse(r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="10">主唱保持字号<span ttm:role="x-bg" begin="3" end="7">伴唱进入</span></p></body></tt>"#).unwrap();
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
                Arc::new(crate::ttml::parse(&xml).unwrap()),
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
                Arc::new(crate::ttml::parse(&xml).unwrap()),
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
    #[ignore = "measures the cached reported song; emits no lyric text"]
    fn reported_song_layout() {
        let path = crate::store::data_dir().join("lyrics/v3/cn/1684468961.json");
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let lyrics: Lyrics = serde_json::from_value(data["lyrics"].clone()).unwrap();
        context(|p| {
            let mut plan = Plan::build(p, Arc::new(lyrics), Vec2::new(536.0, 112.0));
            plan.prepare(p, 156369);
            assert_eq!(plan.display.entries.len(), 1);
            assert_eq!(plan.display.density, 0.0);
            println!(
                "{}",
                serde_json::json!({"song_id":"1684468961","sample_ms":156369,"size":[536,112],"visible_voices":plan.display.entries.len(),"density":plan.display.density,"content_height":plan.display.height,"source_font_size":29,"lyric_text_logged":false})
            );
        });
    }
}
