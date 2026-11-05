//! Apple WebView login, validated before encrypted session storage.
use super::{
    catalog,
    session::{self, Session},
};
use std::time::{Duration, Instant};

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn finish_login(media_token: &str, storefront: &str) -> Result<(), String> {
    println!(
        "拿到 media-user-token（{} 字节），正在校验…",
        media_token.len()
    );
    let dev = catalog::dev_token(storefront)?;
    let acc = catalog::account(&dev, media_token)?;
    if acc.status != 200 {
        return Err(format!(
            "Apple 校验登录失败（HTTP {}）。token 可能已失效。",
            acc.status
        ));
    }
    session::save(&Session {
        media_user_token: media_token.to_string(),
        storefront: storefront.to_string(),
    })?;
    println!("登录成功，会话已保存（DPAPI）。");
    Ok(())
}

/// 独立进程运行，窗口关闭或成功后直接退出。
pub(crate) fn run(storefront: &str) -> ! {
    use tao::event::{Event, StartCause, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::WindowBuilder;
    use wry::WebViewBuilder;

    let storefront = storefront.to_string();
    let url = format!("https://music.apple.com/{storefront}/login");

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(format!("amlyric 登录 — Apple Music ({storefront})"))
        .with_inner_size(tao::dpi::LogicalSize::new(1000.0, 760.0))
        .build(&event_loop)
        .expect("创建登录窗口失败");

    let webview = WebViewBuilder::new()
        .with_url(url)
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Allow)
        .build(&window)
        .expect("创建 WebView2 失败（系统是否缺少 WebView2 Runtime？）");

    let mut next = Instant::now() + Duration::from_millis(600);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(next);

        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) | Event::MainEventsCleared => {
                if Instant::now() < next {
                    return;
                }
                next = Instant::now() + Duration::from_millis(600);

                let cookies = match webview.cookies() {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("读取 cookie 失败: {e}");
                        return;
                    }
                };

                let media = cookies
                    .iter()
                    .find(|c| c.name() == "media-user-token")
                    .map(|c| pct_decode(c.value()));

                let Some(media) = media else { return };
                if media.len() < 30 {
                    eprintln!("media-user-token 长度异常（{}），继续等待…", media.len());
                    return;
                }

                window.set_visible(false);
                match finish_login(&media, &storefront) {
                    Ok(()) => std::process::exit(0),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => std::process::exit(0),
            _ => {}
        }
    })
}
