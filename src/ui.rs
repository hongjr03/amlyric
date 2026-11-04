//! Compact cover + current voices. Only primary-button dragging is interactive.
use crate::{
    artwork::{self, Artwork},
    clock::PlaybackClock,
    config::{self, Config},
    engine,
    resolver::Phase,
    ttml::Line,
    win,
};
use egui::{Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Sense, Vec2};
use raw_window_handle::HasWindowHandle;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const DIM: Color32 = Color32::from_rgb(196, 201, 207);
const WHITE: Color32 = Color32::from_rgb(250, 250, 248);
const SECOND: Color32 = Color32::from_rgb(226, 237, 249);
const TRANSLATION: Color32 = Color32::from_rgb(206, 211, 217);
const PAD: f32 = 22.0;
const COVER: f32 = 60.0;

/// Full-shaped positions keep UTF8 ranges, wrapping and ligature spacing aligned.
fn highlight_rects(line: &Line, galley: &Galley, ms: i64) -> Vec<Rect> {
    let (start, end, progress) = line.highlight_at(ms);
    let start = line.text[..start].chars().count();
    let end = line.text[..end].chars().count();
    let mut base = 0;
    let mut spans = Vec::new();
    for row in &galley.rows {
        let x = |index: usize| row.glyphs.get(index).map(|g| g.pos.x).unwrap_or(row.size.x);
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

fn galley(
    painter: &Painter,
    text: &str,
    size: f32,
    width: f32,
    hant: bool,
    bold: bool,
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
    // CJK font metrics otherwise produce much taller rows than the actual glyphs.
    job.sections[0].format.line_height = Some(size * 1.45);
    painter.layout_job(job)
}

struct TextWindow {
    galley: Arc<Galley>,
    offset: f32,
    height: f32,
}
impl TextWindow {
    fn new(galley: Arc<Galley>, line: &Line, ms: i64) -> Self {
        Self::for_text(galley, line, ms, true)
    }
    fn for_text(galley: Arc<Galley>, line: &Line, ms: i64, timed: bool) -> Self {
        let rows = &galley.rows;
        if rows.len() <= 2 {
            return Self {
                height: galley.size().y,
                galley,
                offset: 0.0,
            };
        }
        let height = rows[1].rect().bottom() - rows[0].rect().top();
        let offset = if !timed || line.syllables.is_empty() {
            // Untimed assets cannot tell us a phrase boundary. A continuous pan
            // reveals all text, with no invented word highlighting or elision.
            let duration = (line.end_ms - line.begin_ms).max(1) as f32;
            let progress = ((ms - line.begin_ms) as f32 / duration).clamp(0.0, 1.0);
            ((progress - 0.12) / 0.76).clamp(0.0, 1.0) * (galley.size().y - height)
        } else {
            let (start, end, progress) = line.highlight_at(ms);
            let character = line.text[..start].chars().count()
                + ((line.text[start..end].chars().count() as f32 * progress) as usize);
            let mut base = 0;
            let mut current = rows.len() - 1;
            for (index, row) in rows.iter().enumerate() {
                let end = base + row.glyphs.len() + usize::from(row.ends_with_newline);
                if character < end {
                    current = index;
                    break;
                }
                base = end;
            }
            rows[(current / 2 * 2).min(rows.len() - 2)].pos.y
        };
        Self {
            galley,
            offset,
            height,
        }
    }
    fn draw(
        &self,
        painter: &Painter,
        line: Option<&Line>,
        ms: i64,
        position: Pos2,
        bright: Color32,
    ) {
        let clip =
            Rect::from_min_size(position, Vec2::new(self.galley.size().x + 2.0, self.height));
        let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
        let origin = position - Vec2::new(0.0, self.offset);
        painter.galley(
            origin,
            self.galley.clone(),
            if line.is_some() { DIM } else { bright },
        );
        if let Some(line) = line {
            for rect in highlight_rects(line, &self.galley, ms) {
                painter
                    .with_clip_rect(
                        rect.translate(origin.to_vec2())
                            .intersect(painter.clip_rect()),
                    )
                    .galley(origin, self.galley.clone(), bright);
            }
        }
    }
}

struct Voice<'a> {
    line: &'a Line,
    background: bool,
    lane: usize,
    text: TextWindow,
    translation: Option<TextWindow>,
}
impl Voice<'_> {
    fn height(&self) -> f32 {
        self.text.height
            + self
                .translation
                .as_ref()
                .map(|t| t.height + 2.0)
                .unwrap_or(0.0)
    }
}

/// A bounded, rounded color field; the text's core surface stays nearly opaque.
fn paint_mesh(painter: &Painter, rect: Rect, palette: [[f32; 3]; 4], time: f32, energy: f32) {
    let columns = 64;
    let rows = 18;
    let mut mesh = egui::Mesh::default();
    let centers = [
        [
            0.12 + 0.10 * (time * 0.23).sin(),
            0.25 + 0.12 * (time * 0.31).cos(),
        ],
        [
            0.78 + 0.13 * (time * 0.19).cos(),
            0.13 + 0.14 * (time * 0.27).sin(),
        ],
        [
            0.30 + 0.14 * (time * 0.21).cos(),
            0.88 + 0.10 * (time * 0.29).sin(),
        ],
        [
            0.85 + 0.10 * (time * 0.17).sin(),
            0.85 + 0.12 * (time * 0.25).cos(),
        ],
    ];
    for y in 0..=rows {
        for x in 0..=columns {
            let u = x as f32 / columns as f32;
            let v = y as f32 / rows as f32;
            let mut rgb = [0.0; 3];
            let mut total = 0.0;
            for (i, center) in centers.iter().enumerate() {
                let distance = (u - center[0]).powi(2) * 1.3 + (v - center[1]).powi(2) * 0.5;
                let weight = (-distance * (5.5 - energy * 1.5)).exp();
                total += weight;
                for (c, channel) in rgb.iter_mut().enumerate() {
                    *channel += palette[i][c] * weight;
                }
            }
            let pulse = 0.94 + energy * 0.06 * (time * 1.7 + u * 3.0 - v).sin();
            rgb = rgb.map(|c| (c / total * pulse).clamp(0.035, 0.30));
            let point = Pos2::new(
                rect.left() + u * rect.width(),
                rect.top() + v * rect.height(),
            );
            let half = rect.size() * 0.5;
            let p = (point - rect.center()).abs() - half + Vec2::splat(22.0);
            let distance =
                Vec2::new(p.x.max(0.0), p.y.max(0.0)).length() + p.x.max(p.y).min(0.0) - 22.0;
            let fade = (-distance / 10.0).clamp(0.0, 1.0);
            let fade = fade * fade * (3.0 - 2.0 * fade);
            let c = artwork::color(rgb);
            mesh.colored_vertex(
                point,
                Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (250.0 * fade) as u8),
            );
        }
    }
    for y in 0..rows {
        for x in 0..columns {
            let a = (y * (columns + 1) + x) as u32;
            let b = a + (columns + 1) as u32;
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(a + 1, b + 1, b);
        }
    }
    painter.add(mesh);
}

pub struct App {
    shared: engine::Shared,
    cfg: Config,
    placed: bool,
    saved: Instant,
    hwnd_done: bool,
    clock: PlaybackClock,
    last_sampled_at: Option<Instant>,
    meter: crate::audio::Meter,
    artwork: Artwork,
    cover_texture: Option<egui::TextureHandle>,
    palette: [[f32; 3]; 4],
    frame_at: Instant,
    motion: f32,
    energy: f32,
    height: f32,
    shrink_at: Instant,
}
impl App {
    pub fn new(shared: engine::Shared, cfg: Config) -> Self {
        Self {
            placed: cfg.pos.is_some(),
            shared,
            cfg,
            saved: Instant::now(),
            hwnd_done: false,
            clock: PlaybackClock::new(),
            last_sampled_at: None,
            meter: crate::audio::Meter::new(),
            artwork: Artwork::new(),
            cover_texture: None,
            palette: artwork::NEUTRAL,
            frame_at: Instant::now(),
            motion: 0.0,
            energy: 0.0,
            height: 104.0,
            shrink_at: Instant::now(),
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
        let dt = now
            .saturating_duration_since(self.frame_at)
            .as_secs_f32()
            .min(0.1);
        self.frame_at = now;
        if let Ok(handle) = frame.window_handle()
            && let raw_window_handle::RawWindowHandle::Win32(w) = handle.as_raw()
        {
            win::enable_per_pixel_alpha(w.hwnd.get());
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
                size.y - 210.0,
            )));
            self.placed = true;
        }
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        // No controls, focus, shortcuts, hover actions or scrolling. Drag remains
        // available in empty/error states as well as while lyrics are displayed.
        let hit = ui.interact(rect, ui.scope_id().with("window-drag"), Sense::DRAG);
        if hit.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if self.saved.elapsed() > Duration::from_millis(500) {
            self.saved = now;
            if let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
                let position = (outer.min.x, outer.min.y);
                if self.cfg.pos != Some(position) {
                    self.cfg.pos = Some(position);
                    config::save(&self.cfg);
                }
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
        if playing {
            self.motion += dt * (0.5 + self.energy * 0.5);
        }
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
        let target = self
            .artwork
            .cover
            .as_ref()
            .map(|c| c.palette)
            .unwrap_or(artwork::NEUTRAL);
        let blend = 1.0 - (-dt * 2.0).exp();
        for (current, target) in self.palette.iter_mut().zip(target) {
            for c in 0..3 {
                current[c] += (target[c] - current[c]) * blend;
            }
        }
        let lyrics = match &state.phase {
            Phase::Ready(l) => Some(l.as_ref()),
            _ => None,
        };
        let width = (rect.width() - PAD * 2.0 - COVER - 22.0).max(80.0);
        let mut voices = Vec::new();
        if let Some(lyrics) = lyrics {
            let hant = lyrics.lang.split('+').next().unwrap_or("").contains("Hant");
            let tr_hant = lyrics.lang.split('+').nth(1).unwrap_or("").contains("Hant");
            for (line, background) in lyrics.active_lines(ms) {
                let text = TextWindow::new(
                    galley(
                        &painter,
                        &line.text,
                        if background { 20.0 } else { 29.0 },
                        width,
                        hant,
                        !background,
                    ),
                    line,
                    ms,
                );
                let translation = line.translation.as_ref().map(|text| {
                    TextWindow::for_text(
                        galley(&painter, text, 15.0, width, tr_hant, false),
                        line,
                        ms,
                        false,
                    )
                });
                voices.push(Voice {
                    line,
                    background,
                    lane: lyrics.agent_lane(line),
                    text,
                    translation,
                });
            }
            voices.sort_by_key(|v| (v.background, v.lane, v.line.begin_ms));
        }
        let activity = if playing {
            voices
                .iter()
                .map(|voice| {
                    let line = voice.line;
                    let pulse = line
                        .syllables
                        .iter()
                        .find(|s| s.begin_ms <= ms && ms < s.end_ms)
                        .map(|s| {
                            let p = (ms - s.begin_ms) as f32 / (s.end_ms - s.begin_ms) as f32;
                            (std::f32::consts::PI * p).sin()
                        })
                        .unwrap_or(if ms < line.end_ms { 0.3 } else { 0.0 });
                    pulse * if voice.background { 0.25 } else { 0.7 }
                })
                .sum::<f32>()
                .min(1.0)
        } else {
            0.0
        };
        let activity = if playing {
            self.meter
                .peak()
                .map(|peak| peak.sqrt() * 0.9)
                .unwrap_or(activity)
        } else {
            0.0
        };
        if playing {
            self.energy += (activity - self.energy) * (1.0 - (-dt * 5.0).exp());
        }
        let content_height = voices.iter().map(Voice::height).sum::<f32>()
            + voices.len().saturating_sub(1) as f32 * 8.0;
        let desired = (content_height + PAD * 2.0).max(104.0);
        if desired >= self.height {
            self.height = desired;
            self.shrink_at = now + Duration::from_secs(1);
        } else if now >= self.shrink_at {
            self.height = desired;
        }
        if (rect.height() - self.height).abs() > 1.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                self.cfg.width,
                self.height,
            )));
        }
        paint_mesh(&painter, rect, self.palette, self.motion, self.energy);
        let cover_rect = Rect::from_min_size(
            Pos2::new(rect.left() + PAD, rect.top() + 22.0),
            Vec2::splat(COVER),
        );
        if let Some(texture) = &self.cover_texture {
            painter.add(
                egui::epaint::RectShape::filled(
                    cover_rect,
                    egui::CornerRadius::same(7),
                    Color32::WHITE,
                )
                .with_texture(
                    texture.id(),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                ),
            );
        } else {
            painter.rect_filled(
                cover_rect,
                egui::CornerRadius::same(7),
                Color32::from_rgb(45, 49, 55),
            );
            painter.circle_stroke(
                cover_rect.center(),
                18.0,
                egui::Stroke::new(1.0, Color32::from_rgb(90, 95, 103)),
            );
            painter.circle_filled(cover_rect.center(), 3.0, Color32::from_rgb(119, 125, 133));
        }
        let left = cover_rect.right() + 22.0;
        if voices.is_empty() {
            let message = match &state.phase {
                Phase::NoPlayer => "等待 Apple Music",
                Phase::SourceUnavailable => "无法读取播放信息",
                Phase::Fetching => "正在获取歌词",
                Phase::SessionExpired => "请运行 amlyric login 登录",
                Phase::Error => "歌词暂时不可用，稍后重试",
                Phase::NoLyrics => "本曲没有同步歌词",
                Phase::Ready(_) => "", // Instrumental intro: no preview of future lines.
            };
            let text = galley(&painter, message, 16.0, width, false, false);
            painter.galley(
                Pos2::new(left, rect.center().y - text.size().y / 2.0),
                text,
                TRANSLATION,
            );
        } else {
            let mut y = rect.top() + (rect.height() - content_height) / 2.0;
            for voice in &voices {
                let x = if voice.lane % 2 == 1 {
                    rect.right() - PAD - voice.text.galley.size().x
                } else {
                    left
                };
                voice.text.draw(
                    &painter,
                    Some(voice.line),
                    ms,
                    Pos2::new(x, y),
                    if voice.lane % 2 == 1 { SECOND } else { WHITE },
                );
                y += voice.text.height;
                if let Some(translation) = &voice.translation {
                    y += 2.0;
                    let x = if voice.lane % 2 == 1 {
                        rect.right() - PAD - translation.galley.size().x
                    } else {
                        left
                    };
                    translation.draw(&painter, None, ms, Pos2::new(x, y), TRANSLATION);
                    y += translation.height;
                }
                y += 8.0;
            }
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
    #[test]
    fn wrapping_preserves_all_text_and_highlight_stays_on_the_singing_row() {
        let ctx = egui::Context::default();
        let mut output=ctx.run_ui(Default::default(),|ui| {
            let lyrics=crate::ttml::parse(r#"<tt><body><p begin="0" end="4"><span begin="0" end="1">hello </span><span begin="2" end="3">world and more words</span></p></body></tt>"#).unwrap();
            let line=&lyrics.lines[0];
            let galley=ui.painter().layout(line.text.clone(),FontId::proportional(22.0),WHITE,100.0);
            assert!(galley.rows.len()>1);assert!(!galley.elided);
            let rects=highlight_rects(line,&galley,500);
            assert!(rects.iter().all(|rect|rect.top()<galley.rows[1].pos.y));
            let window=TextWindow::new(galley,line,2900);
            assert!(window.offset>=0.0);assert!(window.height>0.0);
        });
        output.textures_delta.clear();
    }
    #[test]
    #[ignore = "opens a synthetic visual fixture; never reads live lyrics"]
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
                            .flat_map(|pixel| pixel.to_srgba_unmultiplied())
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
        let duet = std::env::var("AMLYRIC_UI_SCENE").as_deref() == Ok("duet");
        let xml = if duet {
            r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="a"/><ttm:agent xml:id="b"/></metadata></head><body><p begin="0" end="8" ttm:agent="a"><span begin="0" end="2">沿着灯火穿过这座城市 </span><span begin="2" end="7">让所有很长很长的话语都能被完整看见 而不是停留在窗口边缘</span><span ttm:role="x-bg" ttm:agent="b" begin="2" end="8"><span begin="2" end="8">轻轻回应，在你的身旁</span></span></p><p begin="2" end="8" ttm:agent="b"><span begin="2" end="8">We find our way through the quiet night</span></p></body></tt>"#
        } else {
            r#"<tt><body><p begin="0" end="8"><span begin="0" end="3">沿着灯火 </span><span begin="3" end="8">慢慢走向远方</span></p></body></tt>"#
        };
        let lyrics = Arc::new(crate::ttml::parse(xml).unwrap());
        let shared = engine::shared();
        *shared.lock().unwrap() = Arc::new(engine::ViewState {
            snap: Some(crate::playback::Snap {
                title: String::new(),
                duration_ms: 8000,
                raw_ms: 3500,
                sampled_at: Instant::now(),
                playing: false,
                song_id: None,
                queue_id: Some("fixture".into()),
                native_lyrics: None,
            }),
            phase: Phase::Ready(lyrics),
            track_key: "fixture".into(),
            storefront: "cn".into(),
        });
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("amlyric synthetic preview")
                .with_active(false)
                .with_taskbar(false)
                .with_inner_size([960.0, 104.0])
                .with_position([160.0, 180.0])
                .with_decorations(false)
                .with_transparent(true),
            event_loop_builder: Some(Box::new(|builder| {
                builder.with_any_thread(true);
            })),
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        };
        let path = std::env::temp_dir().join(if duet {
            "amlyric-duet.png"
        } else {
            "amlyric-normal.png"
        });
        let check = path.clone();
        eframe::run_native(
            "amlyric synthetic preview",
            options,
            Box::new(move |cc| {
                crate::install_fonts(&cc.egui_ctx);
                let mut app = App::new(shared, Config::default());
                app.saved = Instant::now() + Duration::from_secs(60);
                app.placed = true;
                app.palette = [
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
                app.artwork.cover = Some(artwork::Cover {
                    image,
                    palette: app.palette,
                });
                Ok(Box::new(Preview {
                    app,
                    started: Instant::now(),
                    requested: false,
                    path,
                }))
            }),
        )
        .unwrap();
        assert!(check.exists(), "visual capture missing");
    }

    #[test]
    fn explicit_line_breaks_do_not_light_future_rows() {
        let ctx = egui::Context::default();
        let mut output=ctx.run_ui(Default::default(),|ui| {
            let lyrics=crate::ttml::parse(r#"<tt><body><p begin="0" end="4"><span begin="0" end="1">a</span><br/><span begin="2" end="3">b</span></p></body></tt>"#).unwrap();
            let line=&lyrics.lines[0];
            let galley=ui.painter().layout_no_wrap(line.text.clone(),FontId::proportional(20.0),WHITE);
            assert_eq!(highlight_rects(line,&galley,500).len(),1);
            assert_eq!(highlight_rects(line,&galley,2500).len(),2);
        });
        output.textures_delta.clear();
    }
}
