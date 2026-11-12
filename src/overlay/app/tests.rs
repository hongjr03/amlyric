use super::*;
use std::sync::Arc;
#[test]
#[ignore = "opens synthetic bubble preview windows"]
fn visual_fixture() {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    struct Preview {
        app: App,
        started: Instant,
        requested: bool,
        path: std::path::PathBuf,
        hold_ms: u64,
    }
    impl eframe::App for Preview {
        fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
            [0.0; 4]
        }
        fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
            self.app.probe_opacity = std::env::var("AMLYRIC_FADE_PROBE")
                .ok()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .and_then(|s| s.parse().ok());
            self.app.ui(ui, frame);
            if !self.requested && self.started.elapsed() > Duration::from_secs(2) {
                self.requested = true;
                let path = self.path.clone();
                if let Some(scene) = &self.app.scene {
                    let meta = serde_json::json!({"plan_voices": self.app.plan.as_ref().map(|p| p.debug_voices()),"voices": format!("{:?}", self.app.voices.monochrome),"gpu": frame.wgpu_render_state().map(|state| format!("{:?}",state.adapter.get_info().backend)),"gpu_field": self.app.gpu_field.is_some(),"ui_rect":[ui.max_rect().left(),ui.max_rect().top(),ui.max_rect().width(),ui.max_rect().height()],"scale":ui.ctx().pixels_per_point(),"cover":[scene.cover.left(),scene.cover.top(),scene.cover.width(),scene.cover.height()],"surfaces":scene.surfaces.iter().map(|s|serde_json::json!({"role":format!("{:?}",s.role),"rect":[s.rect.left(),s.rect.top(),s.rect.width(),s.rect.height()],"opacity":s.opacity,"tint":s.tint,"mesh":s.mesh})).collect::<Vec<_>>()});
                    std::fs::write(
                        path.with_extension("json"),
                        serde_json::to_vec_pretty(&meta).unwrap(),
                    )
                    .unwrap();
                }
                let close = self.hold_ms == 0;
                let ctx = ui.ctx().clone();
                if self.app.probe_opacity.is_some() {
                    std::fs::write(path.with_extension("ready"), b"ready").unwrap();
                } else {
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
                        std::fs::write(path.with_extension("ready"), b"ready").unwrap();
                        if close {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                }
            }
            if self.started.elapsed() > Duration::from_millis(self.hold_ms.max(8000)) {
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
    let mut lyrics = crate::lyrics::parse(xml).unwrap();
    if scene == "translation" {
        lyrics.lines[0].translation = Some("Follow the lights, slowly into the distance".into());
    }
    let shared = playback::shared();
    *shared.lock().unwrap() = Arc::new(playback::ViewState {
        snap: Some(crate::playback::Snapshot {
            duration_ms: 12000,
            raw_ms: if scene == "short" { 9000 } else { 3500 },
            sampled_at: Instant::now(),
            playing: false,
            song_id: None,
            queue_id: Some("fixture".into()),
            native_lyrics: None,
            lyric_source: None,
            native_artwork: None,
        }),
        phase: if scene == "no-lyrics" {
            Phase::NoLyrics
        } else {
            Phase::Ready(Arc::new(lyrics))
        },
        track_key: "fixture".into(),
    });
    let cfg = Config::default();
    let width = 680.0;
    let height = 220.0;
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
        ..crate::overlay::graphics()
    };
    let path = std::env::temp_dir().join(format!("amlyric-bubbles-{scene}.png"));
    let check = path.clone();
    eframe::run_native(
        "amlyric synthetic preview",
        options,
        Box::new(move |cc| {
            crate::overlay::fonts::install(&cc.egui_ctx);
            let mut cfg = cfg;
            let desktop = win::Desktop::at([0, 0]).unwrap();
            let scale = cc.egui_ctx.pixels_per_point();
            let anchor = std::env::var("AMLYRIC_UI_ANCHOR").unwrap_or_else(|_| "bl".into());
            cfg.anchor = Some((
                desktop.left
                    + if anchor.ends_with('r') {
                        desktop.width as i32 - (112.0 * scale) as i32
                    } else {
                        (48.0 * scale) as i32
                    },
                desktop.top
                    + if anchor.starts_with('b') {
                        desktop.height as i32 - (164.0 * scale) as i32
                    } else {
                        (164.0 * scale) as i32
                    },
            ));
            let mut app = App::new(shared, cfg);
            app.save_config = false;
            let palette = [
                [0.19, 0.09, 0.12],
                [0.12, 0.18, 0.24],
                [0.24, 0.16, 0.10],
                [0.08, 0.19, 0.20],
            ];
            let mono = std::env::var("AMLYRIC_UI_COVER").is_ok_and(|v| v == "mono");
            let mut image = egui::ColorImage::filled([128, 128], Color32::TRANSPARENT);
            for y in 0..128 {
                for x in 0..128 {
                    image.pixels[y * 128 + x] = if mono {
                        let v = (96 + (x + y) / 4) as u8;
                        Color32::from_rgb(v, v, v)
                    } else {
                        Color32::from_rgb((50 + x) as u8, (35 + y) as u8, (90 + x / 2) as u8)
                    };
                }
            }
            app.cover_texture = Some(cc.egui_ctx.load_texture(
                "fixture-cover",
                image.clone(),
                egui::TextureOptions::LINEAR,
            ));
            let source = artwork::source_of(&image);
            app.artwork.cover = Some(artwork::Cover {
                image,
                source,
                palette,
                field: None,
            });
            Ok(Box::new(Preview {
                app,
                started: Instant::now(),
                requested: false,
                hold_ms: std::env::var("AMLYRIC_UI_HOLD_MS")
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                path,
            }))
        }),
    )
    .unwrap();
    assert!(check.exists() || std::env::var_os("AMLYRIC_FADE_PROBE").is_some());
}
