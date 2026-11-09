//! Cover-anchored lyric bubbles: stable geometry and continuous entrance/exit.
//!
//! This module is platform-neutral. Shaping and rasterisation belong to the
//! adapter, which implements [`TextEngine`]; nothing here knows about a window,
//! a painter or a GPU.
use crate::{Line, Lyrics};
use emath::{Pos2, Rect, Vec2};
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

/// One shaped text block as the layout sees it: what to draw and how wide it
/// may wrap. `hant` and `bold` select the platform's text style, not a glyph.
#[derive(Clone, Debug)]
pub struct TextContent {
    pub text: Arc<str>,
    pub size: f32,
    pub max_width: f32,
    pub bold: bool,
    pub hant: bool,
    pub right: bool,
}

/// What the layout needs from shaping: the wrapped advance width and the line
/// count. The box height is the shared 1.4em line-box contract, not an ink
/// measurement, so one lyric gets one box on every platform and font.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    pub width: f32,
    /// Wrapped line count, so callers can assert reflow without a glyph handle.
    pub lines: usize,
}

pub trait TextEngine {
    fn measure(&self, content: &TextContent) -> TextMetrics;
}

/// Fixed equipment from the current cover: a voice tone and mesh scale.
pub trait Tones {
    fn tone(&self, agents: &[String]) -> Option<([f32; 3], f32)>;
}

struct Voice {
    source: usize,
    line: Arc<Line>,
    background: bool,
    parent: Option<usize>,
    tint: [f32; 3],
    mesh: f32,
}
#[derive(Clone, Debug)]
pub struct Text {
    pub content: Arc<TextContent>,
    pub size: Vec2,
    pub lines: usize,
}
impl Text {
    fn new<E: TextEngine + ?Sized>(engine: &E, content: TextContent, minimum: f32) -> Self {
        let metrics = engine.measure(&content);
        let line_height = content.size * 1.4;
        let size = Vec2::new(
            (metrics.width + HORIZONTAL * 2.0).ceil(),
            (metrics.lines.max(1) as f32 * line_height + VERTICAL * 2.0)
                .ceil()
                .max(minimum),
        );
        Self {
            content: Arc::new(content),
            size,
            lines: metrics.lines,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Prepared {
    pub original: Text,
    pub translation: Option<Text>,
    pub size: Vec2,
}
impl Prepared {
    fn new<E: TextEngine + ?Sized>(
        engine: &E,
        voice: &Voice,
        lyrics: &Lyrics,
        width: f32,
        right: bool,
    ) -> Self {
        let mut langs = lyrics.lang.split('+');
        let hant = langs.next().unwrap_or("").contains("Hant");
        let tr_hant = langs.next().unwrap_or("").contains("Hant");
        let max_width = width - HORIZONTAL * 2.0;
        let original = Text::new(
            engine,
            TextContent {
                text: Arc::from(voice.line.text.as_str()),
                size: if voice.background { 18.0 } else { 29.0 },
                max_width,
                bold: !voice.background,
                hant,
                right,
            },
            if voice.background { 0.0 } else { COVER },
        );
        let translation = voice
            .line
            .translation
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| {
                Text::new(
                    engine,
                    TextContent {
                        text: Arc::from(s.as_str()),
                        size: if voice.background { 12.0 } else { 14.0 },
                        max_width,
                        bold: false,
                        hant: tr_hant,
                        right,
                    },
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
#[derive(Debug)]
pub struct Entry {
    pub prepared: Prepared,
    pub position: Pos2,
    pub target: Pos2,
    pub appeared: Instant,
    pub retired: Option<Instant>,
    pub opacity: f32,
}
#[derive(Clone, Debug)]
pub struct Surface {
    pub rect: Rect,
    pub opacity: f32,
    pub role: Role,
    /// Cover-derived voice tone, applied as a translucent wash over the mesh.
    pub tint: [f32; 3],
    /// Mesh sampling scale: texture, not a symbol, for near-monochrome covers.
    pub mesh: f32,
    /// Lyric text to draw; `None` for app-owned surfaces such as status text.
    pub content: Option<Arc<TextContent>>,
    /// Original line for word-timed highlighting; `None` for translations.
    pub line: Option<Arc<Line>>,
    /// Voice index for timing queries; `None` for app-owned surfaces.
    pub voice: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Lead,
    Backing,
    Translation,
}
#[derive(Clone, Debug)]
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
    last_ms: Option<i64>,
    frame_at: Instant,
    last_anchor: Option<Pos2>,
}
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
impl Plan {
    pub fn same_lyrics(&self, lyrics: &Arc<Lyrics>) -> bool {
        Arc::ptr_eq(&self.lyrics, lyrics)
    }
    pub fn width(&self) -> f32 {
        self.width
    }
    pub fn right(&self) -> bool {
        self.right
    }
    pub fn entry(&self, voice: usize) -> Option<&Entry> {
        self.entries.get(&voice)
    }
    pub fn voice(&self, index: usize) -> Option<&Line> {
        self.voices.get(index).map(|v| v.line.as_ref())
    }
    pub fn is_background(&self, index: usize) -> bool {
        self.voices.get(index).is_some_and(|v| v.background)
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries.iter().map(|(voice, entry)| (*voice, entry))
    }
    /// Voice agents, tint and mesh scale for diagnostics and visual fixtures.
    pub fn debug_voices(&self) -> Vec<(Vec<String>, [f32; 3], f32)> {
        self.voices
            .iter()
            .map(|v| (v.line.agents.clone(), v.tint, v.mesh))
            .collect()
    }
    pub fn configure<E: TextEngine + ?Sized>(&mut self, engine: &E, width: f32, right: bool) {
        if self.width == width && self.right == right {
            return;
        }
        self.width = width;
        self.right = right;
        self.reprepare(engine);
    }
    /// Re-measure every visible block, e.g. after the display scale changed.
    pub fn reprepare<E: TextEngine + ?Sized>(&mut self, engine: &E) {
        for (i, entry) in &mut self.entries {
            entry.prepared = Prepared::new(
                engine,
                &self.voices[*i],
                &self.lyrics,
                self.width,
                self.right,
            );
        }
    }
    pub fn build(lyrics: Arc<Lyrics>, width: f32, right: bool, tones: Option<&dyn Tones>) -> Self {
        fn collect(
            lines: &[Line],
            parent: Option<usize>,
            bg: bool,
            tones: Option<&dyn Tones>,
            out: &mut Vec<Voice>,
        ) {
            for line in lines {
                let background = bg || line.is_background;
                let index = out.len();
                let (tint, mesh) = tones
                    .and_then(|t| t.tone(&line.agents))
                    .unwrap_or(([1.0; 3], 1.0));
                out.push(Voice {
                    source: line as *const Line as usize,
                    line: Arc::new(line.clone()),
                    background,
                    parent,
                    tint,
                    mesh,
                });
                collect(
                    &line.background,
                    if background { parent } else { Some(index) },
                    true,
                    tones,
                    out,
                );
            }
        }
        let mut built = Vec::new();
        collect(&lyrics.lines, None, false, tones, &mut built);
        Self {
            lyrics,
            voices: built,
            entries: BTreeMap::new(),
            width,
            right,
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
    pub fn update<E: TextEngine + ?Sized>(
        &mut self,
        engine: &E,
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
                    prepared: Prepared::new(engine, voice, &self.lyrics, self.width, self.right),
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
                content: Some(Arc::clone(&original.content)),
                line: Some(Arc::clone(&self.voices[*i].line)),
                voice: Some(*i),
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
                    content: Some(Arc::clone(&tr.content)),
                    line: None,
                    voice: Some(*i),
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
}

#[cfg(test)]
mod tests;
