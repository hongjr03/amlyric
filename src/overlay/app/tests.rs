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
    let mut lyrics = crate::lyrics::parse(xml).unwrap();
    if scene == "translation" {
        lyrics.lines[0].translation = Some("Follow the lights, slowly into the distance".into());
    }
    let shared = playback::shared();
    *shared.lock().unwrap() = Arc::new(playback::ViewState {
        snap: Some(crate::playback::Snapshot {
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
            crate::overlay::fonts::install(&cc.egui_ctx);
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
