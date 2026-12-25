//! Pure application state machine decoupled from HWND and GPU handles.
use super::window::{self as win, Desktop};
use crate::{
    artwork::Artwork,
    audio::Levels,
    config::{self, Config, DockEdge},
    playback::{Phase, ViewState, clock::PlaybackClock},
};
use amlyric_core::{
    aurora::{Aurora, AuroraUniforms},
    cover::Cover as CoverData,
    design,
    geom::{Point, Rect, Vec2},
    layout::{self, Direction, Placement, Plan, Role, Scene, Surface, TextContent, TextEngine},
    spectrum::Audio,
    tones::VoiceTones,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const EDGE_MARGIN: f32 = design::EDGE_MARGIN;
const DOCK_SNAP: f32 = 10.0;
const PEEK_MARGIN: f32 = 8.0;
// Strictly narrower than the 13pt gap between screen edge and tucked lyric bubble.
const PEEK_TRIGGER_W: f32 = 12.0;
const PEEK_KEEP_W: f32 = PEEK_MARGIN + layout::COVER + 10.0;
const PEEK_LEAVE_GRACE: Duration = Duration::from_millis(220);
const COVER_META_MAX_W: f32 = design::META_MAX_WIDTH;
const COVER_HOVER_LEAVE_GRACE: Duration = Duration::from_millis(200);

fn rounded_hit_cover(cover: Rect, p: Point) -> bool {
    p.x >= cover.left() - 2.0
        && p.x <= cover.right() + 2.0
        && p.y >= cover.top() - 2.0
        && p.y <= cover.bottom() + 2.0
}

struct Drag {
    cursor: [i32; 2],
    anchor: [i32; 2],
}

pub struct TextureUpload {
    pub cover_rgba: Option<Vec<u8>>,
    pub blur_curr: Vec<u8>,
    pub blur_prev: Option<Vec<u8>>,
}

pub struct StepOutput {
    pub desktop: Desktop,
    pub effective_scale: f32,
    pub scene: Scene,
    pub aurora: AuroraUniforms,
    pub ms: i64,
    pub upload: Option<TextureUpload>,
    pub animating: bool,
    pub playing: bool,
}

pub struct AppState {
    cfg: Config,
    placed: bool,
    saved: Instant,
    save_config: bool,
    dirty_config: bool,
    clock: PlaybackClock,
    last_sampled_at: Option<Instant>,
    artwork: Artwork,
    aurora: Aurora,
    pending_upload: bool,
    plan: Option<Plan>,
    last_scale: f32,
    voices: VoiceTones,
    voices_key: String,
    voices_cover: u64,
    track_key: String,
    desktop: Option<Desktop>,
    anchor: Option<[i32; 2]>,
    direction: Direction,
    drag: Option<Drag>,
    dock: Option<DockEdge>,
    tuck: f32,
    edge_peek: bool,
    peek_leave_at: Option<Instant>,
    cover_hover: bool,
    cover_hover_leave_at: Option<Instant>,
    cover_hover_t: f32,
    just_ended_drag: bool,
    last_step_at: Instant,
    last_visual_anchor: Option<[i32; 2]>,
    last_area: Option<Rect>,
    last_cover_y: f32,
    reduced: bool,
    last_scene: Option<Scene>,
}

fn cover_signature(cover: Option<&CoverData>) -> u64 {
    let Some(cover) = cover else {
        return 0;
    };
    let mut hash = 1469598103934665603_u64;
    for byte in cover.rgba.iter().step_by(17) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}

fn dock_visual_x(dock: DockEdge, area: Rect, tuck: f32) -> f32 {
    match dock {
        DockEdge::Left => PEEK_MARGIN + (-layout::COVER - 1.0 - PEEK_MARGIN) * tuck,
        DockEdge::Right => {
            let peek_x = area.width() - layout::COVER - PEEK_MARGIN;
            let tuck_x = area.width() + 1.0;
            peek_x + (tuck_x - peek_x) * tuck
        }
    }
}

impl AppState {
    pub fn new(cfg: Config, wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        let dock = cfg.docked;
        Self {
            cfg,
            placed: false,
            saved: Instant::now(),
            save_config: true,
            dirty_config: false,
            clock: PlaybackClock::new(),
            last_sampled_at: None,
            artwork: Artwork::new(wake),
            aurora: Aurora::new(),
            pending_upload: true,
            plan: None,
            last_scale: 0.0,
            voices: VoiceTones::default(),
            voices_key: String::new(),
            voices_cover: 0,
            track_key: String::new(),
            desktop: None,
            anchor: None,
            direction: Direction::default(),
            drag: None,
            dock,
            tuck: if dock.is_some() { 1.0 } else { 0.0 },
            edge_peek: false,
            peek_leave_at: None,
            cover_hover: false,
            cover_hover_leave_at: None,
            cover_hover_t: 0.0,
            just_ended_drag: false,
            last_step_at: Instant::now(),
            last_visual_anchor: None,
            last_area: None,
            last_cover_y: 0.0,
            reduced: win::reduced_motion(),
            last_scene: None,
        }
    }

    pub fn effective_scale(&self, dpi_scale: f32) -> f32 {
        (dpi_scale * self.cfg.ui_scale).max(0.5)
    }

    pub fn adjust_ui_scale(&mut self, steps: i32, dpi_scale: f32) -> bool {
        if steps == 0 {
            return false;
        }
        let old = self.cfg.ui_scale;
        let next = (((old + steps as f32 * config::UI_SCALE_STEP) * 20.0).round() / 20.0)
            .clamp(config::MIN_UI_SCALE, config::MAX_UI_SCALE);
        if (next - old).abs() < 1e-4 {
            return false;
        }
        self.apply_ui_scale(next, dpi_scale);
        true
    }

    pub fn reset_ui_scale(&mut self, dpi_scale: f32) -> bool {
        if (self.cfg.ui_scale - 1.0).abs() < 1e-4 {
            return false;
        }
        self.apply_ui_scale(1.0, dpi_scale);
        true
    }

    fn apply_ui_scale(&mut self, next: f32, dpi_scale: f32) {
        let old_eff = self.effective_scale(dpi_scale);
        let new_eff = (dpi_scale * next).max(0.5);
        if let Some(anchor) = &mut self.anchor {
            let center_y = anchor[1] as f32 + layout::COVER * 0.5 * old_eff;
            anchor[1] = (center_y - layout::COVER * 0.5 * new_eff).round() as i32;
            match self.dock {
                Some(DockEdge::Left) => {
                    if let Some(desktop) = self.desktop {
                        anchor[0] = desktop.left;
                    }
                }
                Some(DockEdge::Right) => {
                    if let Some(desktop) = self.desktop {
                        anchor[0] = desktop.left + desktop.width as i32
                            - (layout::COVER * new_eff).round() as i32;
                    }
                }
                None => {
                    let center_x = anchor[0] as f32 + layout::COVER * 0.5 * old_eff;
                    anchor[0] = (center_x - layout::COVER * 0.5 * new_eff).round() as i32;
                }
            }
        }
        self.cfg.ui_scale = next;
        self.dirty_config = true;
    }

    fn in_dock_zone(&self, p: Point, width: f32) -> bool {
        let (Some(dock), Some(area)) = (self.dock, self.last_area) else {
            return false;
        };
        if p.y < self.last_cover_y - 12.0 || p.y > self.last_cover_y + layout::COVER + 12.0 {
            return false;
        }
        match dock {
            DockEdge::Left => p.x <= width,
            DockEdge::Right => p.x >= area.width() - width,
        }
    }

    pub fn update_hover(&mut self, cursor: Option<Point>, now: Instant) -> bool {
        let mut changed = false;
        if self.dock.is_some() && self.drag.is_none() {
            let zone_w = if self.edge_peek {
                PEEK_KEEP_W
            } else {
                PEEK_TRIGGER_W
            };
            if cursor.is_some_and(|p| self.in_dock_zone(p, zone_w)) {
                changed |= !self.edge_peek || self.peek_leave_at.is_some();
                self.edge_peek = true;
                self.peek_leave_at = None;
            } else if self.edge_peek && self.peek_leave_at.is_none() {
                self.peek_leave_at = Some(now);
                changed = true;
            }
        }
        if self.drag.is_some() {
            if self.cover_hover || self.cover_hover_leave_at.is_some() {
                self.cover_hover = false;
                self.cover_hover_leave_at = None;
                changed = true;
            }
        } else if self.tuck <= 0.35
            && cursor.is_some_and(|p| {
                self.last_scene
                    .as_ref()
                    .is_some_and(|s| rounded_hit_cover(s.cover, p))
            })
        {
            if !self.cover_hover || self.cover_hover_leave_at.is_some() {
                self.cover_hover = true;
                self.cover_hover_leave_at = None;
                changed = true;
            }
        } else if self.cover_hover && self.cover_hover_leave_at.is_none() {
            self.cover_hover_leave_at = Some(now);
            changed = true;
        }
        changed
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn hide_in_fullscreen(&self) -> bool {
        self.cfg.hide_in_fullscreen
    }

    pub fn cursor_logical(&self, cursor: [i32; 2], dpi_scale: f32) -> Option<Point> {
        self.desktop
            .map(|desktop| desktop.local(cursor, self.effective_scale(dpi_scale)))
    }

    pub fn hit(&self, logical: Point) -> bool {
        self.last_scene
            .as_ref()
            .is_some_and(|scene| scene.hit(logical))
            || self.in_dock_zone(logical, PEEK_TRIGGER_W)
    }

    pub fn hit_screen(&self, cursor: [i32; 2], dpi_scale: f32) -> bool {
        self.cursor_logical(cursor, dpi_scale)
            .is_some_and(|logical| self.hit(logical))
    }

    pub fn begin_drag(&mut self, cursor: [i32; 2]) -> bool {
        if self.drag.is_some() {
            return false;
        }
        let Some(anchor) = self.last_visual_anchor.or(self.anchor) else {
            return false;
        };
        self.anchor = Some(anchor);
        self.peek_leave_at = None;
        self.just_ended_drag = false;
        self.drag = Some(Drag { cursor, anchor });
        true
    }

    pub fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            self.just_ended_drag = true;
            self.placed = false;
            self.dirty_config = true;
        }
    }

    pub fn persist_now(&mut self) {
        if self.save_config
            && let Some(anchor) = self.anchor
        {
            self.cfg.anchor = Some((anchor[0], anchor[1]));
            self.cfg.docked = self.dock;
            config::save(&self.cfg);
        }
    }

    pub fn step<E: TextEngine + ?Sized>(
        &mut self,
        now: Instant,
        dpi_scale: f32,
        view_state: &ViewState,
        audio: Levels,
        text_engine: &E,
    ) -> Option<StepOutput> {
        let scale = self.effective_scale(dpi_scale);
        let dt = now
            .saturating_duration_since(self.last_step_at)
            .as_secs_f32()
            .min(0.1);
        self.last_step_at = now;

        if self.anchor.is_none() {
            let preferred = self.cfg.reference_anchor(dpi_scale);
            let desktop = Desktop::at(preferred.or_else(win::pointer).unwrap_or([0, 0]))?;
            self.desktop = Some(desktop);
            self.anchor = Some(preferred.unwrap_or([
                desktop.left + (48.0 * scale) as i32,
                desktop.top + desktop.height as i32 - (120.0 * scale) as i32,
            ]));
        }

        if let Some(drag) = &self.drag {
            if let Some(cursor) = win::pointer() {
                self.anchor = Some([
                    drag.anchor[0] + cursor[0] - drag.cursor[0],
                    drag.anchor[1] + cursor[1] - drag.cursor[1],
                ]);
            }
            if !win::primary_down() {
                self.drag = None;
                win::release();
                self.just_ended_drag = true;
                self.placed = false;
                self.dirty_config = true;
            }
        }

        let anchor = self.anchor?;
        let desktop = if self.drag.is_some() {
            win::pointer()
                .and_then(Desktop::at)
                .or_else(|| Desktop::at(anchor))
                .unwrap_or(self.desktop?)
        } else {
            Desktop::at(anchor).unwrap_or(self.desktop?)
        };
        if self.desktop != Some(desktop) {
            self.desktop = Some(desktop);
            self.placed = false;
        }

        let area = desktop.logical(scale);
        let mut local = desktop.local(anchor, scale);
        if self.drag.is_none() {
            local.y = local.y.clamp(
                EDGE_MARGIN,
                (area.height() - layout::COVER - EDGE_MARGIN).max(EDGE_MARGIN),
            );
            if self.just_ended_drag {
                self.just_ended_drag = false;
                self.edge_peek = false;
                self.peek_leave_at = None;
                let span = PEEK_MARGIN + layout::COVER + 1.0;
                if local.x <= DOCK_SNAP {
                    self.dock = Some(DockEdge::Left);
                    self.tuck = ((PEEK_MARGIN - local.x) / span).clamp(0.0, 1.0);
                    local.x = 0.0;
                } else if local.x + layout::COVER >= area.width() - DOCK_SNAP {
                    self.dock = Some(DockEdge::Right);
                    let peek_x = area.width() - layout::COVER - PEEK_MARGIN;
                    self.tuck = ((local.x - peek_x) / span).clamp(0.0, 1.0);
                    local.x = (area.width() - layout::COVER).max(0.0);
                } else {
                    self.dock = None;
                    self.tuck = 0.0;
                    local.x = local.x.clamp(
                        EDGE_MARGIN,
                        (area.width() - layout::COVER - EDGE_MARGIN).max(EDGE_MARGIN),
                    );
                }
            } else {
                match self.dock {
                    Some(DockEdge::Left) => local.x = 0.0,
                    Some(DockEdge::Right) => local.x = (area.width() - layout::COVER).max(0.0),
                    None => {
                        local.x = local.x.clamp(
                            EDGE_MARGIN,
                            (area.width() - layout::COVER - EDGE_MARGIN).max(EDGE_MARGIN),
                        );
                    }
                }
            }
            self.anchor = Some([
                desktop.left + (local.x * scale).round() as i32,
                desktop.top + (local.y * scale).round() as i32,
            ]);
            if self.cfg.docked != self.dock {
                self.cfg.docked = self.dock;
                self.dirty_config = true;
            }
            if !self.placed {
                self.direction = Direction {
                    right: match self.dock {
                        Some(DockEdge::Left) => false,
                        Some(DockEdge::Right) => true,
                        None => local.x + layout::COVER * 0.5 > area.center().x,
                    },
                    bottom: local.y + layout::COVER * 0.5 > area.center().y,
                };
                self.placed = true;
            }
            if self.dock.is_some() {
                if self
                    .peek_leave_at
                    .is_some_and(|at| now.saturating_duration_since(at) >= PEEK_LEAVE_GRACE)
                {
                    self.edge_peek = false;
                    self.peek_leave_at = None;
                }
                let target_tuck = if self.edge_peek { 0.0 } else { 1.0 };
                if self.reduced {
                    self.tuck = target_tuck;
                } else {
                    let rate = if target_tuck < self.tuck { 15.0 } else { 9.0 };
                    self.tuck += (target_tuck - self.tuck) * (1.0 - (-dt * rate).exp());
                    if (self.tuck - target_tuck).abs() < 0.002 {
                        self.tuck = target_tuck;
                    }
                }
            }
        }

        if self
            .cover_hover_leave_at
            .is_some_and(|at| now.saturating_duration_since(at) >= COVER_HOVER_LEAVE_GRACE)
        {
            self.cover_hover = false;
            self.cover_hover_leave_at = None;
        }
        let target_meta = if self.drag.is_none() && self.tuck <= 0.35 && self.cover_hover {
            1.0
        } else {
            0.0
        };
        if self.reduced {
            self.cover_hover_t = target_meta;
        } else {
            let rate = if target_meta > self.cover_hover_t {
                16.0
            } else {
                10.0
            };
            self.cover_hover_t += (target_meta - self.cover_hover_t) * (1.0 - (-dt * rate).exp());
            if (self.cover_hover_t - target_meta).abs() < 0.002 {
                self.cover_hover_t = target_meta;
            }
        }

        let visual_local = if self.drag.is_some() {
            local
        } else if let Some(dock) = self.dock {
            Point::new(dock_visual_x(dock, area, self.tuck), local.y)
        } else {
            local
        };
        self.last_visual_anchor = Some([
            desktop.left + (visual_local.x * scale).round() as i32,
            desktop.top + (visual_local.y * scale).round() as i32,
        ]);
        self.last_area = Some(area);
        self.last_cover_y = local.y;

        if self.save_config
            && self.drag.is_none()
            && (self.dirty_config || self.saved.elapsed() > Duration::from_millis(500))
        {
            self.dirty_config = false;
            self.saved = now;
            let current = self.anchor.map(|p| (p[0], p[1]));
            if self.cfg.anchor != current || self.cfg.docked != self.dock {
                self.cfg.anchor = current;
                self.cfg.docked = self.dock;
                config::save(&self.cfg);
            }
        }

        if self.track_key != view_state.track_key {
            self.track_key = view_state.track_key.clone();
            self.plan = None;
        }

        let snap = view_state.snap.as_ref();
        if let Some(snap) = snap {
            if self.last_sampled_at != Some(snap.sampled_at) {
                self.last_sampled_at = Some(snap.sampled_at);
                self.clock.observe(
                    snap.raw_ms,
                    snap.sampled_at,
                    snap.playing,
                    &view_state.track_key,
                    now,
                );
            }
        } else {
            self.clock.reset();
            self.last_sampled_at = None;
        }

        let ms = snap
            .map(|s| {
                let ticked = self.clock.tick(now);
                if s.duration_ms > 0 {
                    ticked.min(s.duration_ms)
                } else {
                    ticked
                }
            })
            .unwrap_or(0);
        let playing = snap.is_some_and(|s| s.playing);

        if self
            .artwork
            .update(&view_state.track_key, snap.and_then(|s| s.artwork.as_ref()))
        {
            self.aurora
                .set_cover(self.artwork.cover.as_ref().map(|c| Arc::clone(&c.blur_128)));
            self.pending_upload = true;
        }

        let available = if self.direction.right {
            local.x + layout::COVER
        } else {
            area.right() - local.x
        };
        let desired_width = self
            .cfg
            .bubble_width
            .min((available - layout::COVER - layout::HORIZONTAL - 14.0).max(160.0));
        let width = if self.drag.is_some() {
            self.plan.as_ref().map_or(desired_width, Plan::width)
        } else {
            desired_width
        };

        if let Phase::Ready(lyrics) = &view_state.phase {
            let source = self.artwork.cover.as_ref().map(|c| &c.source);
            let signature = cover_signature(source);
            let stale = self.plan.as_ref().is_none_or(|p| !p.same_lyrics(lyrics))
                || self.voices_key != view_state.track_key
                || self.voices_cover != signature;
            if stale {
                self.voices = VoiceTones::build(source, lyrics);
                self.voices_key = view_state.track_key.clone();
                self.voices_cover = signature;
            }
            if self.plan.as_ref().is_none_or(|p| !p.same_lyrics(lyrics)) {
                self.plan = Some(Plan::build(
                    lyrics.clone(),
                    width,
                    self.direction.right,
                    Some(&self.voices),
                ));
                self.last_scale = scale;
            } else if let Some(plan) = &mut self.plan {
                if stale {
                    plan.apply_tones(&self.voices);
                }
                if (self.last_scale - scale).abs() > 1e-4 {
                    plan.reprepare(text_engine);
                    self.last_scale = scale;
                }
                plan.configure(text_engine, width, self.direction.right);
            }
        } else {
            self.plan = None;
        }

        let placement = Placement {
            anchor: visual_local,
            direction: self.direction,
        };
        let mut scene = if let Some(plan) = &mut self.plan {
            plan.set_vertical_bounds(EDGE_MARGIN, (area.height() - EDGE_MARGIN).max(EDGE_MARGIN));
            plan.update(text_engine, ms, now, placement, self.reduced)
        } else {
            Scene {
                cover: placement.cover(),
                surfaces: Vec::new(),
            }
        };

        let status_msg = match view_state.phase {
            Phase::NoPlayer => Some(if view_state.waiting_label.is_empty() {
                "等待播放器"
            } else {
                view_state.waiting_label.as_str()
            }),
            Phase::SourceUnavailable => Some("无法读取播放信息"),
            Phase::NoLyrics | Phase::Ready(_) => None,
        };
        if let Some(message) = status_msg {
            let content = Arc::new(TextContent {
                text: Arc::from(message),
                size: design::TYPE_STATUS,
                max_width: width - layout::HORIZONTAL * 2.0,
                bold: false,
                hant: false,
                right: self.direction.right,
            });
            let metrics = text_engine.measure(&content);
            let size = Vec2::new(
                (metrics.width + layout::HORIZONTAL * 2.0).ceil(),
                layout::COVER,
            );
            let x = if self.direction.right {
                scene.cover.left() - layout::HORIZONTAL - size.x
            } else {
                scene.cover.right() + layout::HORIZONTAL
            };
            scene.surfaces.push(Surface {
                rect: Rect::from_min_size(Point::new(x, scene.cover.top()), size),
                radius: design::surface_radius(size.x, size.y),
                opacity: 1.0,
                role: Role::Lead,
                tint: [1.0; 3],
                mesh: 1.0,
                content: Some(content),
                line: None,
                voice: None,
            });
        }

        if self.cover_hover_t > 0.005
            && let Some(snap) = snap
        {
            let ease = self.cover_hover_t * self.cover_hover_t * (3.0 - 2.0 * self.cover_hover_t);
            let below = self.direction.bottom;
            let slide_y = (1.0 - ease) * if below { -6.0 } else { 6.0 };
            let max_text_w = (COVER_META_MAX_W - layout::HORIZONTAL * 2.0).max(40.0);
            let items: [(&str, f32, bool); 3] = [
                (&snap.title, design::TYPE_META_TITLE, false),
                (&snap.artist, design::TYPE_META_ARTIST, false),
                (&snap.album, design::TYPE_META_ALBUM, false),
            ];
            let text_right = match self.dock {
                Some(DockEdge::Left) => false,
                Some(DockEdge::Right) => true,
                None => !self.direction.right,
            };
            let min_y = EDGE_MARGIN;
            let max_y = (area.height() - EDGE_MARGIN).max(EDGE_MARGIN);
            let mut meta_cursor = if below {
                scene.cover.bottom() + layout::RELATED_GAP
            } else {
                scene.cover.top() - layout::RELATED_GAP
            };
            let mut meta_surfaces = Vec::new();
            for &(raw_text, size, bold) in &items {
                let trimmed = raw_text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let content = Arc::new(TextContent {
                    text: Arc::from(trimmed),
                    size,
                    max_width: max_text_w,
                    bold,
                    hant: false,
                    right: text_right,
                });
                let metrics = text_engine.measure(&content);
                let bw = (metrics.width + layout::HORIZONTAL * 2.0)
                    .ceil()
                    .min(COVER_META_MAX_W);
                let bh = (metrics.lines.max(1) as f32 * size * design::LINE_HEIGHT_RATIO
                    + layout::VERTICAL * 2.0)
                    .ceil();
                let bx = if text_right {
                    scene.cover.right() - bw
                } else {
                    scene.cover.left()
                };
                let by = if below {
                    let top = meta_cursor;
                    meta_cursor = top + bh + layout::RELATED_GAP;
                    top
                } else {
                    let top = meta_cursor - bh;
                    meta_cursor = top - layout::RELATED_GAP;
                    top
                };
                if by < min_y || by + bh > max_y {
                    break;
                }
                meta_surfaces.push(Surface {
                    rect: Rect::from_min_size(Point::new(bx, by + slide_y), Vec2::new(bw, bh)),
                    radius: design::surface_radius(bw, bh),
                    opacity: ease,
                    role: Role::Translation,
                    tint: [1.0; 3],
                    mesh: 1.0,
                    content: Some(content),
                    line: None,
                    voice: None,
                });
            }
            if let Some(dock) = self.dock
                && !meta_surfaces.is_empty()
            {
                for existing in &mut scene.surfaces {
                    let mut overlap_left = f32::INFINITY;
                    let mut overlap_right = f32::NEG_INFINITY;
                    let mut overlaps = false;
                    for meta in &meta_surfaces {
                        if meta.rect.top() < existing.rect.bottom()
                            && meta.rect.bottom() > existing.rect.top()
                        {
                            overlaps = true;
                            overlap_left = overlap_left.min(meta.rect.left());
                            overlap_right = overlap_right.max(meta.rect.right());
                        }
                    }
                    if !overlaps {
                        continue;
                    }
                    let size = Vec2::new(existing.rect.width(), existing.rect.height());
                    match dock {
                        DockEdge::Right => {
                            let limit_right = overlap_left - layout::HORIZONTAL;
                            if existing.rect.right() > limit_right {
                                let shift = (limit_right - existing.rect.right()) * ease;
                                existing.rect = Rect::from_min_size(
                                    existing.rect.min + Vec2::new(shift, 0.0),
                                    size,
                                );
                            }
                        }
                        DockEdge::Left => {
                            let limit_left = overlap_right + layout::HORIZONTAL;
                            if existing.rect.left() < limit_left {
                                let shift = (limit_left - existing.rect.left()) * ease;
                                existing.rect = Rect::from_min_size(
                                    existing.rect.min + Vec2::new(shift, 0.0),
                                    size,
                                );
                            }
                        }
                    }
                }
            }
            scene.surfaces.extend(meta_surfaces);
        }

        let activity = if playing {
            audio.peak.map(|p| p.sqrt() * 0.9).unwrap_or(0.0)
        } else {
            0.0
        };
        let audio_data = if playing {
            audio.spectrum.map(Audio::from)
        } else {
            None
        };
        self.aurora
            .advance(now, activity, audio_data, playing && !self.reduced);

        let upload = if self.pending_upload {
            self.pending_upload = false;
            Some(TextureUpload {
                cover_rgba: self.artwork.cover.as_ref().map(|c| c.rgba_128.clone()),
                blur_curr: self.aurora.current_blur().to_vec(),
                blur_prev: self.aurora.previous_blur().map(|b| b.to_vec()),
            })
        } else {
            None
        };

        let peek_anim = self.peek_leave_at.is_some()
            || (self.dock.is_some()
                && (self.tuck - if self.edge_peek { 0.0 } else { 1.0 }).abs() > 0.002);
        let cover_hover_anim =
            self.cover_hover_leave_at.is_some() || (self.cover_hover_t - target_meta).abs() > 0.002;
        let animating = self.drag.is_some()
            || peek_anim
            || cover_hover_anim
            || self.aurora.is_animating()
            || self
                .plan
                .as_ref()
                .is_some_and(|p| p.is_animating(now, self.reduced));
        self.last_scene = Some(scene.clone());

        Some(StepOutput {
            desktop,
            effective_scale: scale,
            scene,
            aurora: self.aurora.uniforms(),
            ms,
            upload,
            animating,
            playing,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amlyric_core::layout::TextMetrics;

    struct DummyText;
    impl TextEngine for DummyText {
        fn measure(&self, c: &TextContent) -> TextMetrics {
            TextMetrics {
                width: (c.text.chars().count() as f32 * c.size * 0.5).min(c.max_width),
                lines: 1,
            }
        }
    }

    #[test]
    fn idle_state_stops_animating_and_begin_drag_records_anchor() {
        let mut state = AppState::new(Config::default(), None);
        state.save_config = false;
        state.desktop = Some(Desktop {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        });
        state.anchor = Some([100, 800]);
        let view = ViewState {
            snap: None,
            phase: Phase::NoPlayer,
            track_key: String::new(),
            waiting_label: "等待播放器".into(),
        };
        let out = state
            .step(Instant::now(), 1.0, &view, Levels::default(), &DummyText)
            .unwrap();
        assert!(!out.playing);
        assert!(!out.animating);
        assert!(out.upload.is_some());
        assert!(state.begin_drag([120, 820]));
        assert!(state.is_dragging());
        state.end_drag();
        assert!(!state.is_dragging());
    }

    #[test]
    fn cover_hover_places_metadata_outward_undocked_and_pushes_translation_when_docked() {
        use crate::playback::{Phase, Snapshot};
        use amlyric_core::parse;

        let lyrics = Arc::new(
            parse(
                r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body>
                    <p begin="0s" end="10s">Line one<span ttm:role="x-translation" xml:lang="zh-CN">第一行翻译</span></p>
                </body></tt>"#,
            )
            .unwrap(),
        );
        let now = Instant::now();
        let view = ViewState {
            snap: Some(Snapshot {
                player_id: "apple_music".into(),
                player_name: "Apple Music".into(),
                duration_ms: 10_000,
                raw_ms: 1_000,
                sampled_at: now,
                playing: true,
                song_id: Some("1".into()),
                queue_id: Some("1".into()),
                title: "夜海".into(),
                artist: "星野".into(),
                album: "夏".into(),
                lyrics: Some(lyrics.clone()),
                lyric_source: None,
                lyric_provider: None,
                artwork: None,
            }),
            phase: Phase::Ready(lyrics),
            track_key: "t1".into(),
            waiting_label: "等待 Apple Music".into(),
        };

        // 1. Undocked (left-top area -> cover left, translation above): 3 metadata bubbles align flush to cover.right() growing outward.
        let mut state = AppState::new(Config::default(), None);
        state.save_config = false;
        state.reduced = true;
        state.desktop = Some(Desktop {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        });
        state.anchor = Some([200, 180]);
        state.step(now, 1.0, &view, Levels::default(), &DummyText);
        let cover = state.last_scene.as_ref().unwrap().cover;
        assert!(state.update_hover(Some(cover.center()), now));
        let out = state
            .step(
                now + Duration::from_millis(16),
                1.0,
                &view,
                Levels::default(),
                &DummyText,
            )
            .unwrap();
        let metas: Vec<_> = out
            .scene
            .surfaces
            .iter()
            .filter(|s| s.voice.is_none())
            .collect();
        assert_eq!(metas.len(), 3);
        assert!(
            metas
                .iter()
                .all(|m| (m.rect.right() - out.scene.cover.right()).abs() < 1.0)
        );
        assert!(metas[0].rect.bottom() < out.scene.cover.top());

        // 2. Right-docked + peeked + bottom area (translation below): metadata grows inward (left from cover.right) and pushes translation left.
        let mut dock_cfg = Config::default();
        dock_cfg.docked = Some(DockEdge::Right);
        let mut dock_state = AppState::new(dock_cfg, None);
        dock_state.save_config = false;
        dock_state.reduced = true;
        dock_state.desktop = Some(Desktop {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        });
        dock_state.anchor = Some([1856, 800]);
        dock_state.edge_peek = true;
        dock_state.tuck = 0.0;
        dock_state.step(now, 1.0, &view, Levels::default(), &DummyText);
        let dock_cover = dock_state.last_scene.as_ref().unwrap().cover;
        assert!(dock_state.update_hover(Some(dock_cover.center()), now));
        let out_dock = dock_state
            .step(
                now + Duration::from_millis(16),
                1.0,
                &view,
                Levels::default(),
                &DummyText,
            )
            .unwrap();
        let dock_metas: Vec<_> = out_dock
            .scene
            .surfaces
            .iter()
            .filter(|s| s.voice.is_none())
            .collect();
        assert_eq!(dock_metas.len(), 3);
        let tr = out_dock
            .scene
            .surfaces
            .iter()
            .find(|s| s.voice.is_some() && s.role == Role::Translation)
            .unwrap();
        assert_eq!(tr.opacity, 1.0);
        assert!(tr.rect.right() <= dock_metas[0].rect.left() - layout::HORIZONTAL + 0.5);
    }

    #[test]
    fn cover_hover_omits_metadata_bubbles_that_cross_vertical_bounds() {
        use crate::playback::{Phase, Snapshot};
        use amlyric_core::parse;

        let lyrics =
            Arc::new(parse(r#"<tt><body><p begin="0s" end="10s">Line</p></body></tt>"#).unwrap());
        let now = Instant::now();
        let view = ViewState {
            snap: Some(Snapshot {
                player_id: "apple_music".into(),
                player_name: "Apple Music".into(),
                duration_ms: 10_000,
                raw_ms: 1_000,
                sampled_at: now,
                playing: true,
                song_id: Some("1".into()),
                queue_id: Some("1".into()),
                title: "夜海".into(),
                artist: "星野".into(),
                album: "夏".into(),
                lyrics: Some(lyrics.clone()),
                lyric_source: None,
                lyric_provider: None,
                artwork: None,
            }),
            phase: Phase::Ready(lyrics),
            track_key: "t1".into(),
            waiting_label: "等待 Apple Music".into(),
        };

        // Cover sitting right on bottom safe line -> 0 metadata bubbles fit below it.
        let mut state_bottom = AppState::new(Config::default(), None);
        state_bottom.save_config = false;
        state_bottom.reduced = true;
        state_bottom.desktop = Some(Desktop {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        });
        state_bottom.anchor = Some([200, 600]);
        state_bottom.step(now, 1.0, &view, Levels::default(), &DummyText);
        let d0 = state_bottom.desktop.unwrap();
        let bottom_y = d0.top + d0.height as i32 - 64 - 14;
        state_bottom.placed = false;
        state_bottom.anchor = Some([d0.left + 200, bottom_y]);
        state_bottom.step(now, 1.0, &view, Levels::default(), &DummyText);
        let c0 = state_bottom.last_scene.as_ref().unwrap().cover;
        state_bottom.update_hover(Some(c0.center()), now);
        let out0 = state_bottom
            .step(
                now + Duration::from_millis(16),
                1.0,
                &view,
                Levels::default(),
                &DummyText,
            )
            .unwrap();
        assert_eq!(
            out0.scene
                .surfaces
                .iter()
                .filter(|s| s.voice.is_none())
                .count(),
            0
        );

        // Cover with 45pt left above bottom safe line -> only `title` fits (36pt + 4pt gap), `artist`/`album` omitted.
        let mut state_one = AppState::new(Config::default(), None);
        state_one.save_config = false;
        state_one.reduced = true;
        state_one.desktop = Some(Desktop {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        });
        state_one.anchor = Some([200, 600]);
        state_one.step(now, 1.0, &view, Levels::default(), &DummyText);
        let d1 = state_one.desktop.unwrap();
        state_one.placed = false;
        state_one.anchor = Some([d1.left + 200, d1.top + d1.height as i32 - 14 - 64 - 45]);
        state_one.step(now, 1.0, &view, Levels::default(), &DummyText);
        let c1 = state_one.last_scene.as_ref().unwrap().cover;
        state_one.update_hover(Some(c1.center()), now);
        let out1 = state_one
            .step(
                now + Duration::from_millis(16),
                1.0,
                &view,
                Levels::default(),
                &DummyText,
            )
            .unwrap();
        let metas: Vec<_> = out1
            .scene
            .surfaces
            .iter()
            .filter(|s| s.voice.is_none())
            .collect();
        assert_eq!(metas.len(), 1);
        assert_eq!(metas[0].content.as_ref().unwrap().text.as_ref(), "夜海");
    }
}
