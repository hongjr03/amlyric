//! Overlay startup and metadata-only diagnostics. No account or network commands.
use crate::{
    app,
    playback::{self, Phase},
};

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--native-worker") if args.len() == 1 => playback::native::run_worker(),
        Some("doctor") if args.len() == 1 => match playback::native::describe_layout() {
            Ok(report) => println!("{report}"),
            Err(reason) => {
                eprintln!("派生失败: {reason}");
                std::process::exit(1);
            }
        },
        Some("status") => {
            let seconds = match &args[1..] {
                [] => 8,
                [option, value] if option == "--seconds" => match value.parse::<u64>() {
                    Ok(seconds @ 1..=120) => seconds,
                    _ => invalid(),
                },
                _ => invalid(),
            };
            status(seconds);
        }
        Some("help" | "-h" | "--help") if args.len() == 1 => println!(
            "用法:\n  amlyric                       悬浮歌词窗\n  amlyric status [--seconds 8]  原生身份、状态与歌词结构\n  amlyric doctor                从客户端文件派生布局并打印"
        ),
        None => {
            if let Err(e) = app::run() {
                eprintln!("启动失败: {e}");
                std::process::exit(1);
            }
        }
        _ => invalid(),
    }
}

fn invalid() -> ! {
    eprintln!("未知命令或参数。运行 amlyric help 查看用法。");
    std::process::exit(2);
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
                    Phase::NoLyrics => "no_lyrics",
                    Phase::Ready(_) => unreachable!(),
                },
                None,
                0,
                0,
            ),
        };
        let snap = state.snap.as_ref();
        println!(
            "{}",
            serde_json::json!({
                "phase": phase,
                "source": snap.map(|s| s.player_id.as_str()),
                "player": snap.map(|s| s.player_name.as_str()),
                "song_id": snap.and_then(|s| s.song_id.as_deref()),
                "queue_id": snap.and_then(|s| s.queue_id.as_deref()),
                "playing": snap.map(|s| s.playing),
                "position_ms": snap.map(|s| s.raw_ms),
                "quality": quality,
                "lines": lines,
                "timed_units": units,
                "native_artwork": snap.is_some_and(|s| s.artwork.is_some()),
                "lyric_source": snap.and_then(|s| s.lyric_source.as_ref()),
                "lyric_provider": snap.and_then(|s| s.lyric_provider.as_deref()),
            })
        );
    }
}
