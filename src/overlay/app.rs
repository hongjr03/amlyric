//! Fixed user-sized overlay. Drag inside to move, drag an edge to resize.
use super::{
    artwork::{self, Artwork},
    config::{self, Config},
    layout::{self, COVER, GAP, PAD, Plan},
    window as win,
};
use crate::playback::{self, Phase, clock::PlaybackClock};
use egui::{Color32, Pos2, Rect, Sense, Vec2};
use raw_window_handle::HasWindowHandle;
use std::time::{Duration, Instant};

fn resize_direction(rect: Rect, point: Pos2) -> Option<winit::window::ResizeDirection> {
    use winit::window::ResizeDirection::*;
    let edge = 9.0;
    let left = point.x < rect.left() + edge;
    let right = point.x > rect.right() - edge;
    let top = point.y < rect.top() + edge;
    let bottom = point.y > rect.bottom() - edge;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(NorthWest),
        (_, true, true, _) => Some(NorthEast),
        (true, _, _, true) => Some(SouthWest),
        (_, true, _, true) => Some(SouthEast),
        (true, _, _, _) => Some(West),
        (_, true, _, _) => Some(East),
        (_, _, true, _) => Some(North),
        (_, _, _, true) => Some(South),
        _ => None,
    }
}
fn resize_cursor(direction: winit::window::ResizeDirection) -> egui::CursorIcon {
    use winit::window::ResizeDirection::*;
    match direction {
        North | South => egui::CursorIcon::ResizeVertical,
        West | East => egui::CursorIcon::ResizeHorizontal,
        NorthWest | SouthEast => egui::CursorIcon::ResizeNwSe,
        NorthEast | SouthWest => egui::CursorIcon::ResizeNeSw,
    }
}

pub struct App {
    shared: playback::Shared,
    cfg: Config,
    placed: bool,
    saved: Instant,
    hwnd_done: bool,
    window_shape: win::WindowShape,
    clock: PlaybackClock,
    last_sampled_at: Option<Instant>,
    meter: crate::audio::Meter,
    artwork: Artwork,
    cover_texture: Option<egui::TextureHandle>,
    background: super::background::Background,
    plan: Option<Plan>,
}
impl App {
    pub fn new(shared: playback::Shared, cfg: Config) -> Self {
        Self {
            placed: cfg.pos.is_some(),
            shared,
            cfg,
            saved: Instant::now(),
            hwnd_done: false,
            window_shape: win::WindowShape::default(),
            clock: PlaybackClock::new(),
            last_sampled_at: None,
            meter: crate::audio::Meter::new(),
            artwork: Artwork::new(),
            cover_texture: None,
            background: super::background::Background::default(),
            plan: None,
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
        if let Ok(handle) = frame.window_handle()
            && let raw_window_handle::RawWindowHandle::Win32(w) = handle.as_raw()
        {
            win::enable_per_pixel_alpha(w.hwnd.get());
            if let Some(window) = frame.winit_window() {
                let size = window.outer_size();
                self.window_shape.apply(
                    w.hwnd.get(),
                    [size.width, size.height],
                    (super::background::RADIUS * ctx.pixels_per_point()).round() as u32,
                );
            }
            if !self.hwnd_done {
                win::disable_window_shadow(frame);
                self.hwnd_done = true;
            }
        }
        if !self.placed
            && let Some(size) = ctx.input(|i| i.viewport().monitor_size)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
                (size.x - self.cfg.width) / 2.0,
                (size.y - self.cfg.height - 100.0).max(0.0),
            )));
            self.placed = true;
        }
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        let hit = ui.interact(rect, ui.scope_id().with("window-drag"), Sense::DRAG);
        if let Some(point) = hit.hover_pos()
            && let Some(direction) = resize_direction(rect, point)
        {
            ctx.set_cursor_icon(resize_cursor(direction));
        }
        if hit.drag_started_by(egui::PointerButton::Primary)
            && let Some(window) = frame.winit_window()
        {
            // Bypass egui's focus gate: this overlay must never activate.
            let origin = ctx.input(|i| i.pointer.press_origin());
            let result =
                if let Some(direction) = origin.and_then(|point| resize_direction(rect, point)) {
                    window.drag_resize_window(direction)
                } else {
                    window.drag_window()
                };
            if let Err(error) = result {
                eprintln!("[amlyric] 无法移动或调整窗口: {error}");
            }
        }
        if self.saved.elapsed() > Duration::from_millis(500) {
            self.saved = now;
            let position = ctx.input(|i| i.viewport().outer_rect.map(|r| (r.left(), r.top())));
            if self.cfg.pos != position
                || (self.cfg.width - rect.width()).abs() > 0.5
                || (self.cfg.height - rect.height()).abs() > 0.5
            {
                self.cfg.pos = position;
                self.cfg.width = rect.width();
                self.cfg.height = rect.height();
                config::save(&self.cfg);
            }
        }
        let state = self.shared.lock().unwrap().clone();
        let snap = state.snap.as_ref();
        if let Some(snap) = snap {
            if self.last_sampled_at != Some(snap.sampled_at) {
                self.last_sampled_at = Some(snap.sampled_at);
                self.clock.observe(snap, &state.track_key, now);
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
        let storefront = if state.storefront.is_empty() {
            "cn"
        } else {
            &state.storefront
        };
        if self
            .artwork
            .update(snap.and_then(|s| s.song_id.as_deref()), storefront)
        {
            self.cover_texture = self.artwork.cover.as_ref().map(|cover| {
                ctx.load_texture(
                    "current-cover",
                    cover.image.clone(),
                    egui::TextureOptions::LINEAR,
                )
            });
        }
        let palette = self
            .artwork
            .cover
            .as_ref()
            .map(|c| c.palette)
            .unwrap_or(artwork::NEUTRAL);
        if let Phase::Ready(lyrics) = &state.phase {
            if self
                .plan
                .as_ref()
                .is_none_or(|plan| !plan.matches(lyrics, rect.size(), ctx.pixels_per_point()))
            {
                self.plan = Some(Plan::build(&painter, lyrics.clone(), rect.size()));
            }
        } else {
            self.plan = None;
        }
        let audio = self.meter.levels();
        let activity = if playing {
            audio
                .peak
                .map(|p| p.sqrt() * 0.9)
                .unwrap_or_else(|| self.plan.as_ref().map_or(0.0, |p| p.activity(ms)))
        } else {
            0.0
        };
        self.background
            .paint(&painter, rect, palette, activity, audio.spectrum, playing);
        let cover = Rect::from_min_size(
            Pos2::new(rect.left() + PAD, rect.center().y - COVER * 0.5),
            Vec2::splat(COVER),
        );
        if let Some(texture) = &self.cover_texture {
            painter.add(
                egui::epaint::RectShape::filled(cover, egui::CornerRadius::same(7), Color32::WHITE)
                    .with_texture(
                        texture.id(),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    ),
            );
        } else {
            painter.rect_filled(
                cover,
                egui::CornerRadius::same(7),
                Color32::from_rgb(45, 49, 55),
            );
            painter.circle_stroke(
                cover.center(),
                18.0,
                egui::Stroke::new(1.0, Color32::from_rgb(90, 95, 103)),
            );
            painter.circle_filled(cover.center(), 3.0, Color32::from_rgb(119, 125, 133));
        }
        if let Some(plan) = &mut self.plan {
            plan.draw(&painter, rect, ms);
        } else {
            let message = match &state.phase {
                Phase::NoPlayer => "等待 Apple Music",
                Phase::SourceUnavailable => "无法读取播放信息",
                Phase::Fetching => "正在获取歌词",
                Phase::SessionExpired => "请运行 amlyric login 登录",
                Phase::Error => "歌词暂时不可用，稍后重试",
                Phase::NoLyrics => "本曲没有同步歌词",
                Phase::Ready(_) => "",
            };
            let area = Rect::from_min_max(
                Pos2::new(cover.right() + GAP, rect.top() + PAD),
                rect.max - Vec2::splat(PAD),
            );
            let text = layout::shape(&painter, message, 16.0, area.width(), false, false);
            painter.galley(
                area.center() - text.size() * 0.5,
                text,
                Color32::from_rgb(206, 211, 217),
            );
        }
        ctx.request_repaint_after(Duration::from_millis(
            if playing || self.artwork.cover.is_none() {
                33
            } else {
                100
            },
        ));
    }
}

#[cfg(test)]
mod tests;
