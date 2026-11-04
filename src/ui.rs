use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Sense, Vec2,
};

use crate::clock::PlaybackClock;
use crate::config::{self, Config};
use crate::engine::{self, ViewState};
use crate::resolver::Phase;
use crate::win;
use raw_window_handle::HasWindowHandle;

pub const HK_LOCK: u8 = 1;
pub const HK_QUIT: u8 = 2;

const ACCENT: Color32 = Color32::from_rgb(250, 45, 72);
const TEXT: Color32 = Color32::from_rgb(247, 247, 250);

const fn white_alpha(a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(a, a, a, a)
}

const META: Color32 = white_alpha(90);
const TRANSLATION: Color32 = white_alpha(150);
const NEXT: Color32 = white_alpha(56);
const STATUS: Color32 = white_alpha(105);

const FAMILY_REGULAR: &str = "amlyric-regular";
const FAMILY_DISPLAY: &str = "amlyric-display";

struct Txt {
    real: Arc<Galley>,
    shadow: Arc<Galley>,
}

impl Txt {
    fn new(painter: &Painter, s: String, font: FontId, color: Color32) -> Self {
        Self {
            real: painter.layout_no_wrap(s.clone(), font.clone(), color),
            shadow: painter.layout_no_wrap(s, font, Color32::from_black_alpha(150)),
        }
    }

    fn size(&self) -> Vec2 {
        self.real.size()
    }

    fn draw(&self, painter: &Painter, p: Pos2) {
        painter.galley(p + Vec2::new(0.0, 1.0), self.shadow.clone(), Color32::BLACK);
        painter.galley(p, self.real.clone(), Color32::WHITE);
    }
}

fn fade(c: Color32, f: f32) -> Color32 {
    Color32::from_rgba_premultiplied(
        (c.r() as f32 * f) as u8,
        (c.g() as f32 * f) as u8,
        (c.b() as f32 * f) as u8,
        (c.a() as f32 * f) as u8,
    )
}

/// Clip using the full shaped galley, so kerning, spaces and CJK byte lengths
/// agree with the dim text. The current unit fills over begin..end and holds in gaps.
fn highlight_rects(line: &crate::ttml::Line, galley: &Galley, ms: i64) -> Vec<Rect> {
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

pub struct App {
    shared: engine::Shared,
    cfg: Config,
    hotkey: Arc<AtomicU8>,
    placed: bool,
    saved: Instant,
    hwnd_done: bool,
    clock: PlaybackClock,
    last_sampled_at: Option<Instant>,
    last_line: Option<(String, i64)>,
    line_changed: Instant,
}

impl App {
    pub fn new(shared: engine::Shared, cfg: Config, hotkey: Arc<AtomicU8>) -> Self {
        let placed = cfg.pos.is_some();
        Self {
            shared,
            cfg,
            hotkey,
            placed,
            saved: Instant::now(),
            hwnd_done: false,
            clock: PlaybackClock::new(),
            last_sampled_at: None,
            last_line: None,
            line_changed: Instant::now(),
        }
    }

    fn regular(px: f32) -> FontId {
        FontId::new(px, FontFamily::Name(FAMILY_REGULAR.into()))
    }

    fn display(px: f32) -> FontId {
        FontId::new(px, FontFamily::Name(FAMILY_DISPLAY.into()))
    }

    fn regular_hant(px: f32) -> FontId {
        FontId::new(px, FontFamily::Name("amlyric-regular-hant".into()))
    }

    fn display_hant(px: f32) -> FontId {
        FontId::new(px, FontFamily::Name("amlyric-display-hant".into()))
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if !self.hwnd_done {
            if let Ok(h) = frame.window_handle()
                && let raw_window_handle::RawWindowHandle::Win32(w) = h.as_raw()
            {
                win::enable_per_pixel_alpha(w.hwnd.get());
                self.hwnd_done = true;
            }
            win::disable_window_shadow(frame);
        }

        let hk = self.hotkey.swap(0, Ordering::Relaxed);
        if hk & HK_QUIT != 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if hk & HK_LOCK != 0 {
            self.cfg.locked = !self.cfg.locked;
            ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(self.cfg.locked));
            config::save(&self.cfg);
        }

        if !self.placed
            && let Some(m) = ctx.input(|i| i.viewport().monitor_size)
        {
            let w = self.cfg.size.0;
            let h = self.cfg.size.1;
            let pos = Pos2::new((m.x - w) / 2.0, m.y - h - 110.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            self.placed = true;
        }

        if self.saved.elapsed() > Duration::from_secs(3) {
            self.saved = Instant::now();
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                let changed = self
                    .cfg
                    .pos
                    .map(|(x, y)| (x - r.min.x).abs() > 1.0 || (y - r.min.y).abs() > 1.0)
                    .unwrap_or(true);
                if changed {
                    self.cfg.pos = Some((r.min.x, r.min.y));
                    config::save(&self.cfg);
                }
            }
        }

        let state = {
            let g = self.shared.lock().unwrap();
            g.clone()
        };
        let ViewState {
            snap,
            phase,
            track_key,
        } = &*state;

        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        let left = rect.left() + 48.0;

        let Some(snap) = snap else {
            self.clock.reset();
            self.last_sampled_at = None;
            self.last_line = None;

            let hint = Txt::new(
                &painter,
                if matches!(phase, Phase::SourceUnavailable) {
                    "无法读取播放信息"
                } else {
                    "等待 Apple Music…"
                }
                .to_string(),
                Self::regular(14.0),
                STATUS,
            );
            hint.draw(
                &painter,
                Pos2::new(left, rect.center().y - hint.size().y / 2.0),
            );
            ctx.request_repaint_after(Duration::from_millis(500));
            return;
        };

        if self.last_sampled_at != Some(snap.sampled_at) {
            self.last_sampled_at = Some(snap.sampled_at);
            self.clock.observe(snap, track_key, Instant::now());
        }

        let t = {
            let raw = self.clock.tick(Instant::now());
            if snap.duration_ms > 0 {
                raw.min(snap.duration_ms)
            } else {
                raw
            }
        };

        let lyrics = match phase {
            Phase::Ready(l) => Some(l.clone()),
            _ => None,
        };
        let lang = lyrics.as_ref().map(|l| l.lang.as_str()).unwrap_or("");
        let main_hant = lang.split('+').next().unwrap_or("").contains("Hant");
        let tr_hant = lang.split('+').nth(1).unwrap_or("").contains("Hant");
        let (cur, next) = match &lyrics {
            Some(l) => match l.index_at(t) {
                Some(i) => (Some(&l.lines[i]), l.lines.get(i + 1)),
                None => (None, l.lines.first()),
            },
            None => (None, None),
        };

        let new_key = cur.map(|l| (l.key.clone(), l.begin_ms));
        if new_key != self.last_line {
            self.last_line = new_key;
            self.line_changed = Instant::now();
        }
        let anim_raw = self.line_changed.elapsed().as_secs_f32();
        let a = (anim_raw / 0.18).clamp(0.0, 1.0);
        let a = a * a * (3.0 - 2.0 * a);
        let rise = (1.0 - a) * 6.0;
        let vis = 0.3 + 0.7 * a;

        let heading = format!(
            "♪  {}{}{}{}",
            if snap.source == crate::smtc::Source::SmtcFallback {
                "〔辅助识别〕 "
            } else {
                ""
            },
            snap.title,
            if snap.artist.is_empty() {
                String::new()
            } else {
                format!("  ·  {}", snap.artist)
            },
            if snap.album.is_empty() || snap.album == snap.artist {
                String::new()
            } else {
                format!("  ·  {}", snap.album)
            },
        );
        let g_title = Txt::new(&painter, heading, Self::regular(11.5), META);

        let main_font = if main_hant {
            Self::display_hant(42.0)
        } else {
            Self::display(42.0)
        };
        let main_text = cur.map(|l| l.text.clone());
        let main_shadow = main_text.as_ref().map(|s| {
            painter.layout_no_wrap(s.clone(), main_font.clone(), Color32::from_black_alpha(150))
        });
        let main_dim = main_text.as_ref().map(|s| {
            painter.layout_no_wrap(
                s.clone(),
                main_font.clone(),
                Color32::from_white_alpha((82.0 * vis) as u8),
            )
        });
        let main_bright = main_text.as_ref().map(|s| {
            painter.layout_no_wrap(
                s.clone(),
                main_font.clone(),
                Color32::from_rgba_unmultiplied(TEXT.r(), TEXT.g(), TEXT.b(), (255.0 * vis) as u8),
            )
        });

        let tr_font = if tr_hant {
            Self::regular_hant(18.0)
        } else {
            Self::regular(18.0)
        };
        let next_font = if main_hant {
            Self::regular_hant(14.0)
        } else {
            Self::regular(14.0)
        };
        let g_tr = cur
            .and_then(|l| l.translation.clone())
            .filter(|x| !x.is_empty())
            .map(|x| Txt::new(&painter, x, tr_font, fade(TRANSLATION, vis)));
        let g_next = next
            .filter(|_| self.cfg.show_next)
            .map(|l| Txt::new(&painter, l.text.clone(), next_font, NEXT));

        let status_line = match phase {
            Phase::Ready(_) => None,
            Phase::Resolving => Some("识别当前曲目…"),
            Phase::Fetching => Some("获取歌词…"),
            Phase::NoLyrics => Some("本曲没有同步歌词"),
            Phase::NoMatch => Some("无法唯一识别当前曲目"),
            Phase::SessionExpired => Some("登录已失效：运行 amlyric login"),
            Phase::Error => Some("请求失败，稍后重试"),
            Phase::SourceUnavailable => Some("无法读取播放信息"),
            Phase::NoPlayer => None,
        };
        let g_status =
            status_line.map(|t| Txt::new(&painter, t.to_string(), Self::regular(13.0), STATUS));

        let gap_title = 16.0;
        let gap_tr = 7.0;
        let gap_next = 16.0;
        let gap_status = 14.0;

        let mut h = g_title.size().y;
        if let Some(g) = &main_shadow {
            h += gap_title + g.size().y;
        }
        if let Some(g) = &g_tr {
            h += gap_tr + g.size().y;
        }
        if let Some(g) = &g_next {
            h += gap_next + g.size().y;
        }
        if let Some(g) = &g_status {
            h += gap_status + g.size().y;
        }

        let mut y = rect.center().y - h / 2.0;

        let accent_alpha = if self.cfg.locked { 190 } else { 255 };
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(left - 22.0, y - 2.0), Vec2::new(2.0, h + 4.0)),
            CornerRadius::same(1),
            Color32::from_rgba_unmultiplied(ACCENT.r(), ACCENT.g(), ACCENT.b(), accent_alpha),
        );

        if !self.cfg.locked {
            for i in 0..3 {
                painter.circle_filled(
                    Pos2::new(left - 32.0 + i as f32 * 6.0, rect.top() + 14.0),
                    1.5,
                    Color32::from_white_alpha(110),
                );
            }
            painter.text(
                rect.right_bottom() + Vec2::new(-16.0, -10.0),
                Align2::RIGHT_BOTTOM,
                "Ctrl+Alt+L",
                Self::regular(10.0),
                Color32::from_white_alpha(80),
            );
        }

        g_title.draw(&painter, Pos2::new(left, y));
        y += g_title.size().y + gap_title;

        if let (Some(l), Some(shadow), Some(dim), Some(bright)) =
            (cur, &main_shadow, &main_dim, &main_bright)
        {
            let p = Pos2::new(left, y + rise);

            painter.galley(p + Vec2::new(0.0, 1.2), shadow.clone(), Color32::BLACK);
            painter.galley(p, dim.clone(), Color32::WHITE);

            for relative in highlight_rects(l, bright, t) {
                painter
                    .with_clip_rect(
                        relative
                            .translate(p.to_vec2())
                            .intersect(painter.clip_rect()),
                    )
                    .galley(p, bright.clone(), Color32::WHITE);
            }

            y += shadow.size().y + gap_tr;
        }

        if let Some(g) = &g_tr {
            g.draw(&painter, Pos2::new(left, y + rise * 0.5));
            y += g.size().y + gap_next;
        }
        if let Some(g) = &g_next {
            g.draw(&painter, Pos2::new(left, y));
            y += g.size().y + gap_status;
        }
        if let Some(g) = &g_status {
            g.draw(&painter, Pos2::new(left, y));
        }

        if !self.cfg.locked {
            let hit = ui.interact(rect, ui.scope_id().with("drag"), Sense::drag());
            if hit.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }

        ctx.request_repaint_after(Duration::from_millis(if snap.playing { 16 } else { 500 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn highlight_uses_utf8_ranges_and_shaped_positions() {
        let ctx = egui::Context::default();
        let mut output=ctx.run_ui(Default::default(),|ui|{
            let ctx=ui.ctx();
            let lyrics=crate::ttml::parse(r#"<tt><body><p begin="0" end="4"><span begin="0" end="1">你</span> <span begin="2" end="3">A</span></p></body></tt>"#).unwrap();
            let line=&lyrics.lines[0];let galley=ctx.fonts_mut(|fonts|fonts.layout_no_wrap(line.text.clone(),FontId::proportional(20.0),Color32::WHITE));
            let gap=highlight_rects(line,&galley,1500);let half=highlight_rects(line,&galley,2500);let all=highlight_rects(line,&galley,3500);
            let glyph=&galley.rows[0].glyphs[2];
            assert!(gap[0].width()<half[0].width());assert!(half[0].width()<all[0].width());
            assert!((half[0].width()-(glyph.pos.x+(galley.size().x-glyph.pos.x)*0.5)).abs()<0.01);
        });
        output.textures_delta.clear();
    }
    #[test]
    fn explicit_line_breaks_do_not_light_future_rows() {
        let ctx = egui::Context::default();
        let mut output=ctx.run_ui(Default::default(),|ui|{
            let ctx=ui.ctx();
            let lyrics=crate::ttml::parse(r#"<tt><body><p begin="0" end="4"><span begin="0" end="1">a</span><br/><span begin="2" end="3">b</span></p></body></tt>"#).unwrap();
            let line=&lyrics.lines[0];let galley=ctx.fonts_mut(|fonts|fonts.layout_no_wrap(line.text.clone(),FontId::proportional(20.0),Color32::WHITE));
            assert_eq!(highlight_rects(line,&galley,500).len(),1);assert_eq!(highlight_rects(line,&galley,2500).len(),2);
        });
        output.textures_delta.clear();
    }
}
