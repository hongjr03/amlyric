//! User-sized overlay; presentation owns fonts, artwork and native window interaction.
mod app;
mod artwork;
mod background;
mod config;
mod fonts;
mod layout;
mod window;
use crate::playback;

pub fn run() -> eframe::Result<()> {
    let cfg = config::load();
    let shared = playback::shared();
    let _worker = playback::spawn(shared.clone());

    let mut vp = egui::ViewportBuilder::default()
        .with_title("amlyric")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(true)
        .with_min_inner_size([420.0, 112.0])
        .with_active(false)
        .with_inner_size([cfg.width, cfg.height]);
    if let Some((x, y)) = cfg.pos {
        vp = vp.with_position([x, y]);
    }

    let opts = eframe::NativeOptions {
        viewport: vp,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    let app_cfg = cfg.clone();
    eframe::run_native(
        "amlyric",
        opts,
        Box::new(move |cc| {
            fonts::install(&cc.egui_ctx);
            Ok(Box::new(app::App::new(shared, app_cfg)))
        }),
    )
}
