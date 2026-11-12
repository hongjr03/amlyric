//! Nonactivating desktop bubbles anchored to the album cover.
use super::{
    artwork::{self, Artwork},
    config::{self, Config},
    layout::{self, Direction, Placement, Plan, Role, Scene},
    window as win,
};
use crate::playback::{self, Phase, clock::PlaybackClock};
use egui::{Color32, Pos2, Rect, Sense, Vec2};
use raw_window_handle::HasWindowHandle;
use std::time::{Duration, Instant};

struct Drag {
    cursor: [i32; 2],
    anchor: [i32; 2],
}
pub struct App {
    shared: playback::Shared,
    cfg: Config,
    placed: bool,
    saved: Instant,
    save_config: bool,
    hwnd_done: bool,
    window_shape: win::WindowShape,
    clock: PlaybackClock,
    last_sampled_at: Option<Instant>,
    meter: crate::audio::Meter,
    artwork: Artwork,
    cover_texture: Option<egui::TextureHandle>,
    background: super::background::Background,
    /// GPU renderer for the shared palette field, when the platform has one.
    gpu_field: Option<super::render::Field>,
    plan: Option<Plan>,
    layout_ppp: f32,
    voices: super::voices::Voices,
    voices_key: String,
    voices_cover: u64,
    track_key: String,
    desktop: Option<win::Desktop>,
    anchor: Option<[i32; 2]>,
    direction: Direction,
    drag: Option<Drag>,
    reduced: bool,
    #[cfg(test)]
    scene: Option<Scene>,
    #[cfg(test)]
    probe_opacity: Option<f32>,
}
/// Cheap fingerprint of the current cover palette; changes when artwork arrives.
fn cover_signature(cover: Option<&artwork::Cover>) -> u64 {
    let mut hash = 1469598103934665603_u64;
    for value in cover
        .map(|c| c.palette)
        .unwrap_or(artwork::NEUTRAL)
        .iter()
        .flatten()
    {
        hash ^= u64::from(value.to_bits());
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}

impl App {
    pub fn new(shared: playback::Shared, cfg: Config) -> Self {
        Self {
            shared,
            cfg,
            placed: false,
            saved: Instant::now(),
            save_config: true,
            hwnd_done: false,
            window_shape: win::WindowShape::default(),
            clock: PlaybackClock::new(),
            last_sampled_at: None,
            meter: crate::audio::Meter::new(),
            artwork: Artwork::new(),
            voices: super::voices::Voices::default(),
            voices_key: String::new(),
            voices_cover: 0,
            cover_texture: None,
            background: super::background::Background::default(),
            gpu_field: None,
            plan: None,
            layout_ppp: 0.0,
            track_key: String::new(),
            desktop: None,
            anchor: None,
            direction: Direction::default(),
            drag: None,
            reduced: win::reduced_motion(),
            #[cfg(test)]
            scene: None,
            #[cfg(test)]
            probe_opacity: None,
        }
    }
}
impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let scale = ctx.pixels_per_point();
        let hwnd = frame.window_handle().ok().and_then(|h| match h.as_raw() {
            raw_window_handle::RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        });
        if let Some(hwnd) = hwnd {
            win::configure_window(hwnd);
        }
        if !self.hwnd_done {
            win::disable_window_shadow(frame);
            self.hwnd_done = true;
        }
        let Some(window) = frame.winit_window() else {
            return;
        };
        if self.anchor.is_none() {
            let preferred = self.cfg.reference_anchor(scale);
            let Some(desktop) = win::Desktop::at(preferred.or_else(win::pointer).unwrap_or([0, 0]))
            else {
                return;
            };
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
            }
        }
        let anchor = self.anchor.unwrap();
        let desktop = win::Desktop::at(anchor).unwrap_or(self.desktop.unwrap());
        if self.desktop != Some(desktop) {
            self.desktop = Some(desktop);
            self.placed = false;
        }
        let outer = window.outer_position().ok();
        let size = window.inner_size();
        if outer.is_none_or(|p| p.x != desktop.left || p.y != desktop.top)
            || size.width != desktop.width
            || size.height != desktop.height
        {
            desktop.place(window);
            if let Some(hwnd) = hwnd {
                self.window_shape.apply(
                    hwnd,
                    &[Rect::from_min_size(Pos2::ZERO, Vec2::splat(layout::COVER))],
                    scale,
                    layout::RADIUS,
                );
            }
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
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
        let placement = Placement {
            anchor: local,
            direction: self.direction,
        };
        if self.save_config
            && self.drag.is_none()
            && self.saved.elapsed() > Duration::from_millis(500)
        {
            self.saved = now;
            let anchor = self.anchor.map(|p| (p[0], p[1]));
            if self.cfg.anchor != anchor {
                self.cfg.anchor = anchor;
                config::save(&self.cfg);
            }
        }
        let state = self.shared.lock().unwrap().clone();
        if self.track_key != state.track_key {
            self.track_key = state.track_key.clone();
            self.plan = None;
        }
        let snap = state.snap.as_ref();
        if let Some(snap) = snap {
            if self.last_sampled_at != Some(snap.sampled_at) {
                self.last_sampled_at = Some(snap.sampled_at);
                self.clock.observe(
                    snap.raw_ms,
                    snap.sampled_at,
                    snap.playing,
                    &state.track_key,
                    now,
                );
            }
        } else {
            self.clock.reset();
            self.last_sampled_at = None;
        }
        let ms = snap
            .map(|s| {
                if s.duration_ms > 0 {
                    self.clock.tick(now).min(s.duration_ms)
                } else {
                    self.clock.tick(now)
                }
            })
            .unwrap_or(0);
        let playing = snap.is_some_and(|s| s.playing);
        if self.artwork.update(
            &state.track_key,
            snap.and_then(|s| s.native_artwork.as_ref()),
        ) {
            self.cover_texture = self.artwork.cover.as_ref().map(|c| {
                ctx.load_texture(
                    "current-cover",
                    c.image.clone(),
                    egui::TextureOptions::LINEAR,
                )
            });
        }
        let painter = ui.painter().clone();
        // Reserve the fixed single-line cover; lyric arrivals never resize it.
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
        if let Phase::Ready(lyrics) = &state.phase {
            let signature = cover_signature(self.artwork.cover.as_ref());
            let stale = self.plan.as_ref().is_none_or(|p| !p.same_lyrics(lyrics))
                || self.voices_key != state.track_key
                || self.voices_cover != signature;
            if stale {
                // Voice tones are cover-anchored and fixed for this document, so
                // they survive A/B/A and late agent metadata.
                let cover = self.artwork.cover.as_ref().map(|c| &c.source);
                self.voices = super::voices::Voices::build(cover, lyrics);
                self.voices_key = state.track_key.clone();
                self.voices_cover = signature;
            }
            if self.plan.as_ref().is_none_or(|p| !p.same_lyrics(lyrics)) {
                self.plan = Some(Plan::build(
                    lyrics.clone(),
                    width,
                    self.direction.right,
                    Some(&self.voices),
                ));
                self.layout_ppp = 0.0;
            } else {
                let text = layout::EguiText::new(&painter);
                let ppp = ctx.pixels_per_point();
                if let Some(plan) = &mut self.plan {
                    if self.layout_ppp != ppp {
                        plan.reprepare(&text);
                        self.layout_ppp = ppp;
                    }
                    plan.configure(&text, width, self.direction.right);
                }
            }
        } else {
            self.plan = None;
        }
        let text = layout::EguiText::new(&painter);
        let mut scene = if let Some(plan) = &mut self.plan {
            plan.update(&text, ms, now, placement, self.reduced)
        } else {
            Scene {
                cover: placement.cover(),
                surfaces: Vec::new(),
            }
        };
        let mut status = None;
        let message = match state.phase {
            Phase::NoPlayer => Some("等待 Apple Music"),
            Phase::SourceUnavailable => Some("无法读取播放信息"),
            Phase::NoLyrics | Phase::Ready(_) => None,
        };
        if let Some(message) = message {
            let text = layout::shape(
                &painter,
                message,
                16.0,
                width - layout::HORIZONTAL * 2.0,
                false,
                false,
                self.direction.right,
            );
            let bounds = text.rect;
            let size = Vec2::new(bounds.width() + layout::HORIZONTAL * 2.0, layout::COVER);
            let x = if self.direction.right {
                scene.cover.left() - layout::HORIZONTAL - size.x
            } else {
                scene.cover.right() + layout::HORIZONTAL
            };
            let rect = Rect::from_min_size(Pos2::new(x, scene.cover.top()), size);
            scene.surfaces.push(layout::Surface {
                rect,
                opacity: 1.0,
                role: Role::Lead,
                tint: [1.0; 3],
                mesh: 1.0,
                content: None,
                line: None,
                voice: None,
            });
            status = Some((text, rect));
        }
        #[cfg(test)]
        if let Some(opacity) = self.probe_opacity {
            for surface in &mut scene.surfaces {
                surface.opacity = opacity;
            }
        }
        let palette = self
            .artwork
            .cover
            .as_ref()
            .map(|c| c.palette)
            .unwrap_or(artwork::NEUTRAL);
        let audio = self.meter.levels();
        // Only the process's own audio drives the flow: with no loopback there
        // is nothing to react to, and lyric activity is not a stand-in for it.
        let activity = if playing {
            audio.peak.map(|p| p.sqrt() * 0.9).unwrap_or(0.0)
        } else {
            0.0
        };
        let artwork = self
            .artwork
            .cover
            .as_ref()
            .and_then(|cover| cover.field.as_ref())
            .map(|image| super::background::ArtworkField {
                track: &state.track_key,
                image,
            });
        if self.gpu_field.is_none() {
            self.gpu_field = frame.wgpu_render_state().map(super::render::Field::new);
        }
        self.background.update(
            &painter,
            super::background::Inputs {
                palette,
                level: activity,
                audio: audio.spectrum.map(amlyric_core::background::Audio::from),
                playing: playing && !self.reduced,
                artwork,
                gpu: self.gpu_field.as_ref(),
            },
        );
        let view = self.background.view();
        let field = Rect::from_center_size(placement.anchor, Vec2::new(1200.0, 1000.0));
        for surface in &scene.surfaces {
            self.background.paint_surface(
                &painter,
                surface.rect,
                field,
                super::background::Surface {
                    opacity: surface.opacity,
                    subordinate: surface.role != Role::Lead,
                    tint: surface.tint,
                    mesh: surface.mesh,
                },
                view,
            );
        }
        if let Some(texture) = &self.cover_texture {
            painter.add(
                egui::epaint::RectShape::filled(
                    scene.cover,
                    egui::CornerRadius::same(layout::RADIUS as u8),
                    Color32::WHITE,
                )
                .with_texture(
                    texture.id(),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                ),
            );
        } else {
            painter.rect_filled(
                scene.cover,
                egui::CornerRadius::same(layout::RADIUS as u8),
                Color32::from_rgb(45, 60, 55),
            );
            painter.circle_stroke(
                scene.cover.center(),
                scene.cover.width() * 0.25,
                egui::Stroke::new(1.0, Color32::from_rgb(110, 125, 117)),
            );
        }
        layout::draw(&painter, &scene, ms);
        if let Some((text, rect)) = status {
            let bounds = text.rect;
            let origin = rect.center() - bounds.size() * 0.5 - bounds.min.to_vec2();
            painter.galley(origin, text, Color32::from_rgb(206, 217, 211));
        }
        let mut regions = vec![scene.cover];
        regions.extend(
            scene
                .surfaces
                .iter()
                .filter(|s| s.opacity > 0.01)
                .map(|s| s.rect),
        );
        if let Some(hwnd) = hwnd {
            self.window_shape
                .apply(hwnd, &regions, scale, layout::RADIUS);
        }
        for (i, rect) in regions.iter().enumerate() {
            let hit = ui.interact(*rect, ui.scope_id().with(("bubble-drag", i)), Sense::DRAG);
            if hit.hover_pos().is_some_and(|p| scene.hit(p)) {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }
            if hit.drag_started_by(egui::PointerButton::Primary)
                && self.drag.is_none()
                && let Some(cursor) = win::pointer()
            {
                self.drag = Some(Drag {
                    cursor,
                    anchor: self.anchor.unwrap(),
                });
                if let Some(hwnd) = hwnd {
                    win::capture(hwnd);
                }
            }
        }
        #[cfg(test)]
        {
            self.scene = Some(scene.clone());
        }
        ctx.request_repaint_after(Duration::from_millis(if self.drag.is_some() || playing {
            16
        } else {
            33
        }));
    }
}
impl Drop for App {
    fn drop(&mut self) {
        if self.drag.is_some() {
            win::release();
        }
        if self.save_config
            && let Some(anchor) = self.anchor
        {
            self.cfg.anchor = Some((anchor[0], anchor[1]));
            config::save(&self.cfg);
        }
    }
}
#[cfg(test)]
mod tests;
