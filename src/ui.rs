//! Fixed user-sized overlay. Drag inside to move, drag an edge to resize.
use crate::{
    artwork::{self, Artwork},
    clock::PlaybackClock,
    config::{self, Config},
    engine,
    layout::{self, COVER, GAP, PAD, Plan},
    resolver::Phase,
    win,
};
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
    shared: engine::Shared,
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
    background: crate::background::Background,
    plan: Option<Plan>,
}
impl App {
    pub fn new(shared: engine::Shared, cfg: Config) -> Self {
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
            background: crate::background::Background::default(),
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
                    (crate::background::RADIUS * ctx.pixels_per_point()).round() as u32,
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
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn edges_resize_but_the_cover_and_text_move_the_window() {
        use winit::window::ResizeDirection::*;
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(680.0, 220.0));
        assert_eq!(resize_direction(rect, Pos2::new(678.0, 100.0)), Some(East));
        assert_eq!(resize_direction(rect, Pos2::new(670.0, 217.0)), Some(South));
        assert_eq!(
            resize_direction(rect, Pos2::new(675.0, 215.0)),
            Some(SouthEast)
        );
        assert_eq!(resize_direction(rect, Pos2::new(48.0, 110.0)), None);
        assert_eq!(resize_direction(rect, Pos2::new(240.0, 110.0)), None);
    }
    #[test]
    #[ignore = "opens synthetic fixed-size preview windows"]
    fn visual_fixture() {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        struct Preview {
            app: App,
            started: Instant,
            requested: bool,
            path: std::path::PathBuf,
        }
        impl eframe::App for Preview {
            fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
                [0.0; 4]
            }
            fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
                self.app.ui(ui, frame);
                if !self.requested && self.started.elapsed() > Duration::from_secs(2) {
                    self.requested = true;
                    let path = self.path.clone();
                    let ctx = ui.ctx().clone();
                    ui.ctx().request_screenshot(move |capture| {
                        let rgba: Vec<u8> = capture
                            .pixels
                            .iter()
                            .flat_map(|p| p.to_srgba_unmultiplied())
                            .collect();
                        image::save_buffer(
                            &path,
                            &rgba,
                            capture.size[0] as u32,
                            capture.size[1] as u32,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    });
                }
                if self.started.elapsed() > Duration::from_secs(8) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
        }
        let scene = std::env::var("AMLYRIC_UI_SCENE").unwrap_or_else(|_| "normal".into());
        let duet = scene == "duet";
        let xml = if duet {
            r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="a"/><ttm:agent xml:id="b"/></metadata></head><body><p begin="0" end="8" ttm:agent="a"><span begin="0" end="2">沿着灯火穿过这座城市 </span><span begin="2" end="7">让很长很长的话语都能完整看见</span><span ttm:role="x-bg" ttm:agent="b" begin="2" end="8"><span begin="2" end="8">轻轻回应，在你的身旁</span></span></p><p begin="2" end="8" ttm:agent="b"><span begin="2" end="8">We find our way through the quiet night</span></p></body></tt>"#
        } else {
            r#"<tt><body><p begin="0" end="8"><span begin="0" end="3">沿着灯火 </span><span begin="3" end="8">慢慢走向远方</span></p><p begin="8" end="12">晚风</p></body></tt>"#
        };
        let mut lyrics = crate::ttml::parse(xml).unwrap();
        if scene == "translation" {
            lyrics.lines[0].translation =
                Some("Follow the lights, slowly into the distance".into());
        }
        let shared = engine::shared();
        *shared.lock().unwrap() = Arc::new(engine::ViewState {
            snap: Some(crate::playback::Snap {
                title: String::new(),
                duration_ms: 12000,
                raw_ms: if scene == "short" { 9000 } else { 3500 },
                sampled_at: Instant::now(),
                playing: false,
                song_id: None,
                queue_id: Some("fixture".into()),
                native_lyrics: None,
            }),
            phase: Phase::Ready(Arc::new(lyrics)),
            track_key: "fixture".into(),
            storefront: "cn".into(),
        });
        let cfg = Config::default();
        let width = cfg.width;
        let height = cfg.height;
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("amlyric synthetic preview")
                .with_active(false)
                .with_taskbar(false)
                .with_inner_size([width, height])
                .with_position([160.0, 180.0])
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(true),
            event_loop_builder: Some(Box::new(|b| {
                b.with_any_thread(true);
            })),
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        };
        let path = std::env::temp_dir().join(format!("amlyric-fixed-{scene}.png"));
        let check = path.clone();
        eframe::run_native(
            "amlyric synthetic preview",
            options,
            Box::new(move |cc| {
                crate::install_fonts(&cc.egui_ctx);
                let mut app = App::new(shared, cfg);
                app.saved = Instant::now() + Duration::from_secs(60);
                app.placed = true;
                let palette = [
                    [0.19, 0.09, 0.12],
                    [0.12, 0.18, 0.24],
                    [0.24, 0.16, 0.10],
                    [0.08, 0.19, 0.20],
                ];
                let mut image = egui::ColorImage::filled([128, 128], Color32::TRANSPARENT);
                for y in 0..128 {
                    for x in 0..128 {
                        image.pixels[y * 128 + x] =
                            Color32::from_rgb((50 + x) as u8, (35 + y) as u8, (90 + x / 2) as u8);
                    }
                }
                app.cover_texture = Some(cc.egui_ctx.load_texture(
                    "fixture-cover",
                    image.clone(),
                    egui::TextureOptions::LINEAR,
                ));
                app.artwork.cover = Some(artwork::Cover { image, palette });
                Ok(Box::new(Preview {
                    app,
                    started: Instant::now(),
                    requested: false,
                    path,
                }))
            }),
        )
        .unwrap();
        assert!(check.exists());
    }
}
