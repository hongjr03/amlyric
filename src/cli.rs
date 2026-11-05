//! User commands and structural diagnostics.
mod probe;
use crate::{
    apple::{self, session},
    overlay,
    playback::{self, Phase},
};

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--native-worker") => playback::native::run_worker(),
        Some("login") => {
            let sf = flag(&args, "--sf").unwrap_or_else(|| "cn".to_string());
            if !valid_sf(&sf) {
                eprintln!("storefront 必须是两个字母，例如 cn / us / jp");
                std::process::exit(2);
            }
            apple::login(&sf);
        }
        Some("logout") => session::logout(),
        Some("probe") => {
            let sf = flag(&args, "--sf");
            if let Some(s) = &sf
                && !valid_sf(s)
            {
                eprintln!("storefront 必须是两个字母，例如 cn / us / jp");
                std::process::exit(2);
            }
            let song = positional(&args);
            match probe::run(sf, song) {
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
            if let Err(e) = overlay::run() {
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
    let shared = playback::shared();
    let _worker = playback::spawn(shared.clone());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    while std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let state = shared.lock().unwrap().clone();
        let (phase, quality, lines, units) = match &state.phase {
            Phase::Ready(lyrics) => (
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
                    Phase::NoPlayer => "no_player",
                    Phase::SourceUnavailable => "source_unavailable",
                    Phase::Fetching => "fetching",
                    Phase::NoLyrics => "no_lyrics",
                    Phase::SessionExpired => "session_expired",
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
            serde_json::json!({"phase":phase,"source":snap.map(|_|"native"),"song_id":snap.and_then(|s|s.song_id.as_deref()),"queue_id":snap.and_then(|s|s.queue_id.as_deref()),"playing":snap.map(|s|s.playing),"position_ms":snap.map(|s|s.raw_ms),"quality":quality,"lines":lines,"timed_units":units})
        );
    }
}
