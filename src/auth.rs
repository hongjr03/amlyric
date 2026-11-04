//! 登录 / 会话存取 / probe。
//! 登录用 WebView2 走 Apple 自己的网页登录，拿到 media-user-token 后用 DPAPI 加密落盘。

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
};
use windows::core::{PCWSTR, PWSTR};

use crate::catalog;
use crate::native::{Bridge, Observation};
use crate::store;
use crate::ttml;

#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub media_user_token: String,
    pub storefront: String,
}

pub(crate) fn session_path() -> std::path::PathBuf {
    store::data_dir().join("session.bin")
}

fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&input, PCWSTR::null(), None, None, None, 0, &mut out)
            .map_err(|e| format!("DPAPI 加密失败: {e}"))?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Ok(bytes)
    }
}

fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    let mut desc = PWSTR::null();
    unsafe {
        CryptUnprotectData(&input, Some(&mut desc), None, None, None, 0, &mut out)
            .map_err(|e| format!("DPAPI 解密失败: {e}"))?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        if !desc.is_null() {
            let _ = LocalFree(Some(HLOCAL(desc.0 as *mut _)));
        }
        Ok(bytes)
    }
}

fn save(s: &Session) -> Result<(), String> {
    let json = serde_json::to_vec(s).map_err(|e| format!("会话序列化失败: {e}"))?;
    let enc = protect(&json)?;
    let path = session_path();
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, enc)
        .and_then(|_| std::fs::rename(temp, path))
        .map_err(|e| format!("写会话失败: {e}"))
}

pub(crate) fn session_mtime() -> Option<SystemTime> {
    std::fs::metadata(session_path())
        .and_then(|m| m.modified())
        .ok()
}

pub fn load() -> Result<Session, String> {
    let bytes = std::fs::read(session_path())
        .map_err(|_| "还没有登录。先运行 `amlyric login`。".to_string())?;
    let plain = unprotect(&bytes)?;
    let mut session: Session =
        serde_json::from_slice(&plain).map_err(|_| "会话文件损坏".to_string())?;
    if session.storefront.len() != 2
        || !session.storefront.bytes().all(|b| b.is_ascii_alphabetic())
        || session.media_user_token.is_empty()
    {
        return Err("会话字段无效".into());
    }
    session.storefront.make_ascii_lowercase();
    Ok(session)
}

pub fn logout() {
    match std::fs::remove_file(session_path()) {
        Ok(()) => println!("已删除本地会话。"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("本来就没有登录。"),
        Err(e) => eprintln!("删除会话失败: {e}"),
    }
}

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
    save(&Session {
        media_user_token: media_token.to_string(),
        storefront: storefront.to_string(),
    })?;
    println!("登录成功，会话已保存（DPAPI）。");
    Ok(())
}

/// 独立进程运行，窗口关闭或成功后直接退出。
pub fn login(storefront: &str) -> ! {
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

/// 验证会话并展示 Apple 实际返回的歌词结构。
pub fn probe(storefront: Option<String>, song_id: Option<String>) -> Result<(), String> {
    let session = load()?;
    let sf = storefront.unwrap_or_else(|| session.storefront.clone());

    let dev = catalog::dev_token(&sf)?;
    println!("开发者凭据已取得（不输出凭据）");

    let acc = catalog::account(&dev, &session.media_user_token)?;
    println!("account: HTTP {}", acc.status);
    if acc.status != 200 {
        return Err(format!(
            "会话校验失败（HTTP {}）。运行 `amlyric login` 重新登录。",
            acc.status
        ));
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&acc.body) {
        let keys: Vec<&String> = v
            .as_object()
            .map(|m| m.keys().collect())
            .unwrap_or_default();
        println!("account 顶层字段: {keys:?}");
    }

    let song_id = match song_id {
        Some(id) => id,
        None => {
            let mut bridge =
                Bridge::start().map_err(|reason| format!("原生读取不可用: {reason}"))?;
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                match bridge.sample() {
                    Observation::Snapshot(snap) => {
                        break snap.song_id.ok_or(
                            "当前原生播放项没有目录歌曲 ID；可运行 `amlyric probe <songId>`",
                        )?;
                    }
                    Observation::Transition if Instant::now() < until => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Observation::Unavailable(reason) => {
                        return Err(format!(
                            "原生读取不可用: {reason}；可运行 `amlyric probe <songId>`"
                        ));
                    }
                    _ => {
                        return Err(
                            "没有可读取的原生歌曲 ID；可运行 `amlyric probe <songId>`".into()
                        );
                    }
                }
            }
        }
    };

    println!("拉取歌词: storefront={sf} songId={song_id}");
    let lyrics = catalog::fetch_lyrics_cached(&session.media_user_token, &sf, &song_id)
        .map_err(|e| e.to_string())?;
    match lyrics {
        Some(raw) => {
            println!("ttml: {} 字节", raw.len());
            match ttml::parse(&raw) {
                Some(ly) => {
                    println!(
                        "parsed: {} 行, quality={:?}, timed_units={}, lang={}",
                        ly.lines.len(),
                        ly.quality(),
                        ly.lines
                            .iter()
                            .map(|line| line.syllables.len())
                            .sum::<usize>(),
                        ly.lang
                    );
                }
                None => println!("TTML 解析结果为空"),
            }
        }
        None => {
            println!("没有拿到 ttml（relationships 里没有 lyrics，或账号无歌词权限）");
        }
    }
    Ok(())
}
