//! Cover-anchored lyric bubbles; presentation owns fonts, artwork and native input regions.
mod app;
mod artwork;
mod background;
mod config;
mod fonts;
mod layout;
mod render;
mod voices;
mod window;
use crate::playback;

pub(crate) fn graphics() -> eframe::NativeOptions {
    use eframe::{egui_wgpu::WgpuSetup, wgpu};
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        // HWND swapchains discard alpha on Windows. Let wgpu own a DirectComposition
        // visual instead, so its premultiplied surface reaches the desktop compositor.
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
        setup
            .instance_descriptor
            .backend_options
            .dx12
            .presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    }
    options
}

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
        .with_resizable(false)
        .with_active(false)
        .with_inner_size([680.0, 220.0]);
    if let Some((x, y)) = cfg.pos {
        vp = vp.with_position([x, y]);
    }

    let opts = eframe::NativeOptions {
        viewport: vp,
        ..graphics()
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
