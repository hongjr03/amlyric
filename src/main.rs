mod auth;
mod catalog;
mod clock;
mod config;
mod engine;
mod native;
mod resolver;
mod smtc;
mod store;
mod ttml;
mod ui;
mod win;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("login") => {
            let sf = flag(&args, "--sf").unwrap_or_else(|| "cn".to_string());
            if !valid_sf(&sf) {
                eprintln!("storefront 必须是两个字母，例如 cn / us / jp");
                std::process::exit(2);
            }
            auth::login(&sf);
        }
        Some("logout") => auth::logout(),
        Some("probe") => {
            let sf = flag(&args, "--sf");
            if let Some(s) = &sf
                && !valid_sf(s)
            {
                eprintln!("storefront 必须是两个字母，例如 cn / us / jp");
                std::process::exit(2);
            }
            let song = positional(&args).or_else(|| {
                let mut bridge = native::Bridge::start().ok()?;
                match bridge.sample() {
                    native::Observation::Snapshot(snap) => snap.song_id,
                    _ => None,
                }
            });
            match auth::probe(sf, song) {
                Ok(()) => {}
                Err(e) => {
                    eprintln!("probe 失败: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("status") => {
            let seconds = flag(&args, "--seconds")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(8)
                .clamp(1, 120);
            status(seconds);
        }
        Some("help") | Some("-h") | Some("--help") => {
            println!(
                "用法:\n  amlyric                悬浮歌词窗\n  amlyric login [--sf cn] 登录 Apple Music\n  amlyric logout         删除本地会话\n  amlyric probe [--sf cn] [songId]  验证会话并打印歌词结构"
            );
            println!(
                "  amlyric status [--seconds 8]  检查正式读取链路（只输出身份、状态与歌词结构）"
            );
        }
        _ => {
            if let Err(e) = run_overlay() {
                eprintln!("启动失败: {e}");
                std::process::exit(1);
            }
        }
    }
}

fn valid_sf(s: &str) -> bool {
    s.len() == 2 && s.chars().all(|c| c.is_ascii_alphabetic())
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// probe 的第一个非选项参数（跳过 --sf 的值）
fn positional(args: &[String]) -> Option<String> {
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        if a == "--sf" {
            let _ = it.next();
            continue;
        }
        if !a.starts_with('-') {
            return Some(a.clone());
        }
    }
    None
}

fn status(seconds: u64) {
    let shared = engine::shared();
    let _worker = engine::spawn(shared.clone());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    while std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let state = shared.lock().unwrap().clone();
        let (phase, quality, lines, units) = match &state.phase {
            resolver::Phase::Ready(lyrics) => (
                "ready",
                Some(lyrics.quality()),
                lyrics.lines.len(),
                lyrics
                    .lines
                    .iter()
                    .map(|l| l.syllables.len())
                    .sum::<usize>(),
            ),
            other => (
                match other {
                    resolver::Phase::NoPlayer => "no_player",
                    resolver::Phase::SourceUnavailable => "source_unavailable",
                    resolver::Phase::Resolving => "resolving",
                    resolver::Phase::Fetching => "fetching",
                    resolver::Phase::NoLyrics => "no_lyrics",
                    resolver::Phase::NoMatch => "no_match",
                    resolver::Phase::SessionExpired => "session_expired",
                    _ => "error",
                },
                None,
                0,
                0,
            ),
        };
        let snap = state.snap.as_ref();
        println!(
            "{}",
            serde_json::json!({"phase":phase,"source":snap.map(|s|match s.source {smtc::Source::Native=>"native",smtc::Source::SmtcFallback=>"smtc_fallback"}),"song_id":snap.and_then(|s|s.song_id.as_deref()),"queue_id":snap.and_then(|s|s.queue_id.as_deref()),"playing":snap.map(|s|s.playing),"position_ms":snap.map(|s|s.raw_ms),"quality":quality,"lines":lines,"timed_units":units})
        );
    }
}

fn run_overlay() -> eframe::Result<()> {
    let cfg = config::load();
    let shared = engine::shared();
    let _worker = engine::spawn(shared.clone());

    let hotkey = Arc::new(AtomicU8::new(0));
    spawn_hotkeys(hotkey.clone());

    let (w, h) = cfg.size;
    let mut vp = egui::ViewportBuilder::default()
        .with_title("amlyric")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(false)
        .with_inner_size([w, h])
        .with_mouse_passthrough(cfg.locked);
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
            install_fonts(&cc.egui_ctx);
            Ok(Box::new(ui::App::new(shared, app_cfg, hotkey)))
        }),
    )
}

fn install_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily, FontTweak};

    let mut fonts = FontDefinitions::default();
    let add =
        |fonts: &mut FontDefinitions, key: &str, bytes: &'static [u8], tweak: Option<FontTweak>| {
            let data = FontData::from_static(bytes);
            let data = match tweak {
                Some(tweak) => data.tweak(tweak),
                None => data,
            };
            fonts.font_data.insert(key.into(), Arc::new(data));
        };
    // IBM Plex Sans 拉丁字形的基线是 1.025em；SC/TC 的 ascent 是 0.880em，
    // 且 row_height 是 2.0em。偏移 0.495em 后，中文基线和英文对齐，且字形仍在行内。
    let cjk_tweak = || FontTweak {
        y_offset_factor: 0.495,
        ..Default::default()
    };

    // IBM Plex Sans, SIL OFL 1.1。见 assets/fonts/LICENSE-IBMPlex.txt
    add(
        &mut fonts,
        "plex-regular",
        include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
        None,
    );
    add(
        &mut fonts,
        "plex-semibold",
        include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
        None,
    );
    add(
        &mut fonts,
        "plex-sc-regular",
        include_bytes!("../assets/fonts/IBMPlexSansSC-Regular.ttf"),
        Some(cjk_tweak()),
    );
    add(
        &mut fonts,
        "plex-sc-semibold",
        include_bytes!("../assets/fonts/IBMPlexSansSC-SemiBold.ttf"),
        Some(cjk_tweak()),
    );
    add(
        &mut fonts,
        "plex-tc-regular",
        include_bytes!("../assets/fonts/IBMPlexSansTC-Regular.ttf"),
        Some(cjk_tweak()),
    );
    add(
        &mut fonts,
        "plex-tc-semibold",
        include_bytes!("../assets/fonts/IBMPlexSansTC-SemiBold.ttf"),
        Some(cjk_tweak()),
    );

    let family = |keys: &[&str]| keys.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();

    fonts.families.insert(
        FontFamily::Name("amlyric-regular".into()),
        family(&["plex-regular", "plex-sc-regular", "plex-tc-regular"]),
    );
    fonts.families.insert(
        FontFamily::Name("amlyric-display".into()),
        family(&["plex-semibold", "plex-sc-semibold", "plex-tc-semibold"]),
    );
    fonts.families.insert(
        FontFamily::Name("amlyric-regular-hant".into()),
        family(&["plex-regular", "plex-tc-regular", "plex-sc-regular"]),
    );
    fonts.families.insert(
        FontFamily::Name("amlyric-display-hant".into()),
        family(&["plex-semibold", "plex-tc-semibold", "plex-sc-semibold"]),
    );

    ctx.set_fonts(fonts);
}

fn spawn_hotkeys(flag: Arc<AtomicU8>) {
    std::thread::spawn(move || unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

        let mods = HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_NOREPEAT.0);
        if let Err(e) = RegisterHotKey(None, 1, mods, 'L' as u32) {
            eprintln!("[amlyric] 注册 Ctrl+Alt+L 失败: {e}");
            return;
        }
        if let Err(e) = RegisterHotKey(None, 2, mods, 'Q' as u32) {
            eprintln!("[amlyric] 注册 Ctrl+Alt+Q 失败: {e}");
        }

        let mut msg = MSG::default();
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 == -1 || !r.as_bool() {
                break;
            }
            if msg.message != WM_HOTKEY {
                continue;
            }
            match msg.wParam.0 {
                1 => {
                    flag.fetch_or(ui::HK_LOCK, Ordering::Relaxed);
                }
                2 => {
                    flag.fetch_or(ui::HK_QUIT, Ordering::Relaxed);
                }
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundled_plex_fonts_load() {
        let ctx = egui::Context::default();
        super::install_fonts(&ctx);
        let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
            for text in ["测试 ABC", "測試 ABC"] {
                let font =
                    egui::FontId::new(32.0, egui::FontFamily::Name("amlyric-display".into()));
                let galley = ctx.fonts_mut(|f| {
                    f.layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
                });
                assert!(galley.size().x > 10.0, "font layout failed for {text}");
            }
        });
        out.textures_delta.clear();
    }
}
