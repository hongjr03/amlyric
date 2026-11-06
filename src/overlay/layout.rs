//! Active lyric bubbles, stable text geometry and continuous entrance/exit/reflow.
use crate::lyrics::{Line, Lyrics};
use egui::{Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Vec2};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

pub const COVER: f32 = 64.0;
pub const RADIUS: f32 = 14.0;
pub const HORIZONTAL: f32 = 14.0;
pub const VERTICAL: f32 = 8.0;
pub const RELATED_GAP: f32 = 4.0;
pub const GROUP_GAP: f32 = 10.0;
const HOLD: Duration = Duration::from_millis(240);
const EXIT: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Direction {
    pub right: bool,
    pub bottom: bool,
}
impl Direction {
    pub fn at(point: Pos2, area: Rect) -> Self {
        Self {
            right: point.x > area.center().x,
            bottom: point.y > area.center().y,
        }
    }
}
#[derive(Clone, Copy)]
pub struct Placement {
    /// Reference 64px cover's top-left. Its bottom and outer edge remain fixed.
    pub anchor: Pos2,
    pub direction: Direction,
}
impl Placement {
    pub fn cover(self) -> Rect {
        Rect::from_min_size(self.anchor, Vec2::splat(COVER))
    }
}

pub fn shape(
    painter: &Painter,
    text: &str,
    size: f32,
    width: f32,
    hant: bool,
    bold: bool,
    right: bool,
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
    job.halign = if right {
        egui::Align::RIGHT
    } else {
        egui::Align::LEFT
    };
    painter.layout_job(job)
}
fn text_bounds(g: &Galley) -> Rect {
    g.rect.union(g.mesh_bounds)
}

/// Byte ranges are those of the original TTML text, including wrapped whitespace.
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

struct Voice {
    source: usize,
    line: Line,
    background: bool,
    parent: Option<usize>,
    tint: [f32; 3],
    mesh: f32,
}
struct Text {
    galley: Arc<Galley>,
    size: Vec2,
}
impl Text {
    fn new(galley: Arc<Galley>, minimum: f32) -> Self {
        let bounds = text_bounds(&galley);
        let size = Vec2::new(
            (bounds.width() + HORIZONTAL * 2.0).ceil(),
            (bounds.height() + VERTICAL * 2.0).ceil().max(minimum),
        );
        Self { galley, size }
    }
}
struct Prepared {
    original: Text,
    translation: Option<Text>,
    size: Vec2,
}
impl Prepared {
    fn new(painter: &Painter, voice: &Voice, lyrics: &Lyrics, width: f32, right: bool) -> Self {
        let mut langs = lyrics.lang.split('+');
        let hant = langs.next().unwrap_or("").contains("Hant");
        let tr_hant = langs.next().unwrap_or("").contains("Hant");
        let original = Text::new(
            shape(
                painter,
                &voice.line.text,
                if voice.background { 18.0 } else { 29.0 },
                width - 2.0 * HORIZONTAL,
                hant,
                !voice.background,
                right,
            ),
            if voice.background { 0.0 } else { COVER },
        );
        let translation = voice
            .line
            .translation
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| {
                Text::new(
                    shape(
                        painter,
                        s,
                        if voice.background { 12.0 } else { 14.0 },
                        width - 2.0 * HORIZONTAL,
                        tr_hant,
                        false,
                        right,
                    ),
                    0.0,
                )
            });
        let size = Vec2::new(
            original
                .size
                .x
                .max(translation.as_ref().map_or(0.0, |t| t.size.x)),
            original.size.y + translation.as_ref().map_or(0.0, |t| t.size.y + RELATED_GAP),
        );
        Self {
            original,
            translation,
            size,
        }
    }
}
struct Entry {
    prepared: Prepared,
    position: Pos2,
    target: Pos2,
    appeared: Instant,
    retired: Option<Instant>,
    opacity: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub rect: Rect,
    pub opacity: f32,
    pub role: Role,
    /// Cover-derived voice tone, applied as a translucent wash over the mesh.
    pub tint: [f32; 3],
    /// Mesh sampling scale: texture, not a symbol, for near-monochrome covers.
    pub mesh: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Lead,
    Backing,
    Translation,
}
#[derive(Clone)]
pub struct Scene {
    pub cover: Rect,
    pub surfaces: Vec<Surface>,
}
impl Scene {
    pub fn hit(&self, point: Pos2) -> bool {
        rounded_contains(self.cover, point)
            || self
                .surfaces
                .iter()
                .any(|s| s.opacity > 0.01 && rounded_contains(s.rect, point))
    }
}
fn rounded_contains(rect: Rect, point: Pos2) -> bool {
    if !rect.contains(point) {
        return false;
    }
    let r = RADIUS.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let center = Pos2::new(
        point.x.clamp(rect.left() + r, rect.right() - r),
        point.y.clamp(rect.top() + r, rect.bottom() - r),
    );
    point.distance_sq(center) <= r * r
}

pub struct Plan {
    lyrics: Arc<Lyrics>,
    voices: Vec<Voice>,
    entries: BTreeMap<usize, Entry>,
    width: f32,
    right: bool,
    ppp: f32,
    last_ms: Option<i64>,
    frame_at: Instant,
    last_anchor: Option<Pos2>,
}
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
impl Plan {
    #[cfg(test)]
    pub fn debug_voices(&self) -> Vec<(Vec<String>, [f32; 3], f32)> {
        self.voices
            .iter()
            .map(|v| (v.line.agents.clone(), v.tint, v.mesh))
            .collect()
    }
    pub fn same_lyrics(&self, lyrics: &Arc<Lyrics>) -> bool {
        Arc::ptr_eq(&self.lyrics, lyrics)
    }
    pub fn width(&self) -> f32 {
        self.width
    }
    pub fn configure(&mut self, painter: &Painter, width: f32, right: bool) {
        if self.width == width
            && self.right == right
            && self.ppp == painter.ctx().pixels_per_point()
        {
            return;
        }
        self.width = width;
        self.right = right;
        self.ppp = painter.ctx().pixels_per_point();
        for (i, entry) in &mut self.entries {
            entry.prepared = Prepared::new(painter, &self.voices[*i], &self.lyrics, width, right);
        }
    }
    pub fn build(
        painter: &Painter,
        lyrics: Arc<Lyrics>,
        width: f32,
        right: bool,
        voices: Option<&crate::overlay::voices::Voices>,
    ) -> Self {
        fn collect(
            lines: &[Line],
            parent: Option<usize>,
            bg: bool,
            voices: Option<&crate::overlay::voices::Voices>,
            out: &mut Vec<Voice>,
        ) {
            for line in lines {
                let background = bg || line.is_background;
                let index = out.len();
                let (tint, mesh) = voices
                    .and_then(|v| v.tone(&line.agents))
                    .unwrap_or(([1.0; 3], 1.0));
                out.push(Voice {
                    source: line as *const Line as usize,
                    line: line.clone(),
                    background,
                    parent,
                    tint,
                    mesh,
                });
                collect(
                    &line.background,
                    if background { parent } else { Some(index) },
                    true,
                    voices,
                    out,
                );
            }
        }
        let mut built = Vec::new();
        collect(&lyrics.lines, None, false, voices, &mut built);
        Self {
            lyrics,
            voices: built,
            entries: BTreeMap::new(),
            width,
            right,
            ppp: painter.ctx().pixels_per_point(),
            last_ms: None,
            frame_at: Instant::now(),
            last_anchor: None,
        }
    }
    fn order(&self) -> Vec<usize> {
        let mut leads: Vec<_> = self
            .entries
            .keys()
            .copied()
            .filter(|i| !self.voices[*i].background)
            .collect();
        leads.sort_by_key(|i| std::cmp::Reverse((self.voices[*i].line.begin_ms, *i)));
        let mut ordered = Vec::new();
        for lead in leads {
            ordered.push(lead);
            ordered.extend(
                self.entries
                    .keys()
                    .copied()
                    .filter(|i| self.voices[*i].parent == Some(lead)),
            );
        }
        for i in self.entries.keys() {
            if !ordered.contains(i) {
                ordered.push(*i);
            }
        }
        ordered
    }
    pub fn activity(&self, ms: i64) -> f32 {
        self.voices
            .iter()
            .filter(|v| v.line.begin_ms <= ms && ms < v.line.end_ms)
            .map(|v| if v.background { 0.12 } else { 0.3 })
            .sum::<f32>()
            .min(1.0)
    }
    pub fn update(
        &mut self,
        painter: &Painter,
        ms: i64,
        now: Instant,
        placement: Placement,
        reduced: bool,
    ) -> Scene {
        if let Some(previous) = self.last_anchor {
            let delta = placement.anchor - previous;
            for entry in self.entries.values_mut() {
                entry.position += delta;
                entry.target += delta;
            }
        }
        self.last_anchor = Some(placement.anchor);
        let dt = now
            .saturating_duration_since(self.frame_at)
            .as_secs_f32()
            .min(0.1);
        self.frame_at = now;
        let seek = self
            .last_ms
            .is_some_and(|last| ms < last - 100 || (ms - last) as f32 > dt * 1000.0 + 500.0);
        self.last_ms = Some(ms);
        if seek {
            self.entries.clear();
        }
        let active: HashSet<_> = self
            .lyrics
            .active_lines(ms)
            .into_iter()
            .map(|(line, _)| line as *const Line as usize)
            .collect();
        for (i, voice) in self.voices.iter().enumerate() {
            if !voice.line.text.is_empty() && active.contains(&voice.source) {
                self.entries.entry(i).or_insert_with(|| Entry {
                    prepared: Prepared::new(painter, voice, &self.lyrics, self.width, self.right),
                    position: Pos2::ZERO,
                    target: Pos2::ZERO,
                    appeared: if seek || reduced {
                        now - Duration::from_secs(1)
                    } else {
                        now
                    },
                    retired: None,
                    opacity: 0.0,
                });
                self.entries.get_mut(&i).unwrap().retired = None;
            } else if let Some(entry) = self.entries.get_mut(&i) {
                entry.retired.get_or_insert_with(|| {
                    now - Duration::from_millis(ms.saturating_sub(voice.line.end_ms).max(0) as u64)
                        .min(HOLD + EXIT)
                });
            }
        }
        self.entries.retain(|_, e| {
            e.retired.is_none_or(|at| {
                now.saturating_duration_since(at)
                    < HOLD + if reduced { Duration::ZERO } else { EXIT }
            })
        });
        let ordered = self.order();
        let response = if seek || reduced {
            1.0
        } else {
            1.0 - (-dt * 20.0).exp()
        };
        let target_rect = placement.cover();
        let edge = if self.right {
            target_rect.left() - HORIZONTAL
        } else {
            target_rect.right() + HORIZONTAL
        };
        let baseline = placement.anchor.y
            + if placement.direction.bottom {
                COVER
            } else {
                0.0
            };
        let mut cursor = None;
        let mut surfaces = Vec::new();
        for (slot, i) in ordered.iter().enumerate() {
            let entry = self.entries.get_mut(i).unwrap();
            let size = entry.prepared.size;
            let x = if self.right { edge - size.x } else { edge };
            let translation_height = entry
                .prepared
                .translation
                .as_ref()
                .map_or(0.0, |tr| tr.size.y + RELATED_GAP);
            let y = match cursor {
                None if placement.direction.bottom => baseline - entry.prepared.original.size.y,
                None => baseline - translation_height,
                Some(cursor) if placement.direction.bottom => cursor - size.y,
                Some(cursor) => cursor,
            };
            entry.target = Pos2::new(x, y);
            let leave = entry.retired.map_or(0.0, |at| {
                ease(
                    now.saturating_duration_since(at)
                        .saturating_sub(HOLD)
                        .as_secs_f32()
                        / EXIT.as_secs_f32(),
                )
            });
            entry.target.y += if placement.direction.bottom {
                -9.0
            } else {
                9.0
            } * leave;
            let fresh = entry.position == Pos2::ZERO;
            if fresh {
                entry.position =
                    entry.target + Vec2::new(if self.right { 14.0 } else { -14.0 }, 0.0);
            }
            if seek || reduced {
                entry.position = entry.target;
            } else {
                entry.position += (entry.target - entry.position) * response;
            }
            entry.opacity = if entry.retired.is_some() {
                1.0 - leave
            } else {
                ease(now.saturating_duration_since(entry.appeared).as_secs_f32() / 0.24)
            };
            let original = &entry.prepared.original;
            let ox = if self.right {
                size.x - original.size.x
            } else {
                0.0
            };
            let original_y = if placement.direction.bottom {
                0.0
            } else {
                translation_height
            };
            surfaces.push(Surface {
                rect: Rect::from_min_size(
                    entry.position + Vec2::new(ox, original_y),
                    original.size,
                ),
                opacity: entry.opacity,
                role: if self.voices[*i].background {
                    Role::Backing
                } else {
                    Role::Lead
                },
                tint: self.voices[*i].tint,
                mesh: self.voices[*i].mesh,
            });
            if let Some(tr) = &entry.prepared.translation {
                let tx = if self.right { size.x - tr.size.x } else { 0.0 };
                surfaces.push(Surface {
                    rect: Rect::from_min_size(
                        entry.position
                            + Vec2::new(
                                tx,
                                if placement.direction.bottom {
                                    original.size.y + RELATED_GAP
                                } else {
                                    0.0
                                },
                            ),
                        tr.size,
                    ),
                    opacity: entry.opacity,
                    role: Role::Translation,
                    tint: self.voices[*i].tint,
                    mesh: self.voices[*i].mesh,
                });
            }
            let next = ordered.get(slot + 1).map(|i| &self.voices[*i]);
            let voice = &self.voices[*i];
            let related = next.is_some_and(|n| {
                n.parent == Some(*i) || (voice.parent.is_some() && voice.parent == n.parent)
            });
            let gap = if related { RELATED_GAP } else { GROUP_GAP };
            cursor = Some(if placement.direction.bottom {
                y - gap
            } else {
                y + size.y + gap
            });
        }
        Scene {
            cover: placement.cover(),
            surfaces,
        }
    }
    pub fn draw(&self, painter: &Painter, ms: i64, scene: &Scene) {
        let mut surfaces = scene.surfaces.iter();
        for i in self.order() {
            let entry = &self.entries[&i];
            let voice = &self.voices[i];
            let original = surfaces.next().unwrap();
            draw_text(
                painter,
                &entry.prepared.original,
                original,
                Some(&voice.line),
                ms,
                self.right,
                [
                    if voice.background {
                        Color32::from_rgb(174, 191, 178)
                    } else {
                        Color32::from_rgb(190, 204, 197)
                    },
                    if voice.background {
                        Color32::from_rgb(227, 236, 228)
                    } else {
                        // Same warm white, leaning toward this voice's cover tone.
                        let tint = voice.tint;
                        Color32::from_rgb(
                            (250.0 * 0.80 + tint[0] * 255.0 * 0.20) as u8,
                            (246.0 * 0.80 + tint[1] * 255.0 * 0.20) as u8,
                            (238.0 * 0.80 + tint[2] * 255.0 * 0.20) as u8,
                        )
                    },
                ],
            );
            if let Some(tr) = &entry.prepared.translation {
                draw_text(
                    painter,
                    tr,
                    surfaces.next().unwrap(),
                    None,
                    ms,
                    self.right,
                    [Color32::from_rgb(199, 210, 201), Color32::WHITE],
                );
            }
        }
    }
}
fn draw_text(
    painter: &Painter,
    text: &Text,
    surface: &Surface,
    line: Option<&Line>,
    ms: i64,
    right: bool,
    colors: [Color32; 2],
) {
    let [dim, bright] = colors;
    let mut painter = painter.clone();
    painter.multiply_opacity(surface.opacity);
    let bounds = text_bounds(&text.galley);
    let x = if right {
        surface.rect.right() - HORIZONTAL - bounds.width()
    } else {
        surface.rect.left() + HORIZONTAL
    };
    let origin = Pos2::new(
        x - bounds.left(),
        surface.rect.center().y - bounds.height() * 0.5 - bounds.top(),
    );
    painter.galley(origin, text.galley.clone(), dim);
    if let Some(line) = line {
        for rect in highlight_rects(line, &text.galley, ms) {
            painter
                .with_clip_rect(
                    rect.translate(origin.to_vec2())
                        .intersect(painter.clip_rect()),
                )
                .galley(origin, text.galley.clone(), bright);
        }
    }
}
#[cfg(test)]
mod tests;
