//! Pure application state machine decoupled from HWND and GPU handles.
use super::window::{self as win, Desktop};
use crate::{
    artwork::Artwork,
    audio::Levels,
    config::{self, Config},
    playback::{Phase, ViewState, clock::PlaybackClock},
};
use amlyric_core::{
    aurora::{Aurora, AuroraUniforms},
    cover::Cover as CoverData,
    geom::{Point, Rect, Vec2},
    layout::{self, Direction, Placement, Plan, Role, Scene, Surface, TextContent, TextEngine},
    spectrum::Audio,
    tones::VoiceTones,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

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
    pub scene: Scene,
    pub aurora: AuroraUniforms,
    pub ms: i64,
    pub regions: Vec<Rect>,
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

impl AppState {
    pub fn new(cfg: Config, wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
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
            reduced: win::reduced_motion(),
            last_scene: None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn hit(&self, logical: Point) -> bool {
        self.last_scene
            .as_ref()
            .is_some_and(|scene| scene.hit(logical))
    }

    pub fn begin_drag(&mut self, cursor: [i32; 2]) -> bool {
        if self.drag.is_some() {
            return false;
        }
        let Some(anchor) = self.anchor else {
            return false;
        };
        self.drag = Some(Drag { cursor, anchor });
        true
    }

    pub fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            self.placed = false;
            self.dirty_config = true;
        }
    }

    pub fn persist_now(&mut self) {
        if self.save_config
            && let Some(anchor) = self.anchor
        {
            self.cfg.anchor = Some((anchor[0], anchor[1]));
            config::save(&self.cfg);
        }
    }

    pub fn step<E: TextEngine + ?Sized>(
        &mut self,
        now: Instant,
        scale: f32,
        view_state: &ViewState,
        audio: Levels,
        text_engine: &E,
    ) -> Option<StepOutput> {
        if self.anchor.is_none() {
            let preferred = self.cfg.reference_anchor(scale);
            let desktop = Desktop::at(preferred.or_else(win::pointer).unwrap_or([0, 0]))?;
            self.desktop = Some(desktop);
            self.anchor = Some(preferred.unwrap_or([
                desktop.left + (48.0 * scale) as i32,
                desktop.top + desktop.height as i32 - (164.0 * scale) as i32,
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
                self.placed = false;
                self.dirty_config = true;
            }
        }

        let anchor = self.anchor?;
        let desktop = Desktop::at(anchor).unwrap_or(self.desktop?);
        if self.desktop != Some(desktop) {
            self.desktop = Some(desktop);
            self.placed = false;
        }

        let area = desktop.logical(scale);
        let mut local = desktop.local(anchor, scale);
        if self.drag.is_none() {
            local.x = local
                .x
                .clamp(14.0, (area.width() - layout::COVER - 14.0).max(14.0));
            local.y = local.y.clamp(
                140.0_f32.min(area.height() * 0.3),
                (area.height() - 150.0).max(140.0),
            );
            self.anchor = Some([
                desktop.left + (local.x * scale).round() as i32,
                desktop.top + (local.y * scale).round() as i32,
            ]);
            if !self.placed {
                self.direction = Direction::at(local + Vec2::splat(layout::COVER * 0.5), area);
                self.placed = true;
            }
        }

        if self.save_config
            && self.drag.is_none()
            && (self.dirty_config || self.saved.elapsed() > Duration::from_millis(500))
        {
            self.dirty_config = false;
            self.saved = now;
            let current = self.anchor.map(|p| (p[0], p[1]));
            if self.cfg.anchor != current {
                self.cfg.anchor = current;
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

        if self.artwork.update(
            &view_state.track_key,
            snap.and_then(|s| s.native_artwork.as_ref()),
        ) {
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
            anchor: local,
            direction: self.direction,
        };
        let mut scene = if let Some(plan) = &mut self.plan {
            plan.update(text_engine, ms, now, placement, self.reduced)
        } else {
            Scene {
                cover: placement.cover(),
                surfaces: Vec::new(),
            }
        };

        let status_msg = match view_state.phase {
            Phase::NoPlayer => Some("等待 Apple Music"),
            Phase::SourceUnavailable => Some("无法读取播放信息"),
            Phase::NoLyrics | Phase::Ready(_) => None,
        };
        if let Some(message) = status_msg {
            let content = Arc::new(TextContent {
                text: Arc::from(message),
                size: 16.0,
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
                opacity: 1.0,
                role: Role::Lead,
                tint: [1.0; 3],
                mesh: 1.0,
                content: Some(content),
                line: None,
                voice: None,
            });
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

        let mut regions = vec![scene.cover.expand(26.0)];
        regions.extend(
            scene
                .surfaces
                .iter()
                .filter(|s| s.opacity > 0.01)
                .map(|s| s.rect),
        );
        let animating = self.drag.is_some()
            || self.aurora.is_animating()
            || self
                .plan
                .as_ref()
                .is_some_and(|p| p.is_animating(now, self.reduced));
        self.last_scene = Some(scene.clone());

        Some(StepOutput {
            desktop,
            scene,
            aurora: self.aurora.uniforms(),
            ms,
            regions,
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
}
