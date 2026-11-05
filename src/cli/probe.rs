//! Explicit native-ID/catalog diagnostic; never logs tokens or lyric bodies.
use crate::{
    apple::{catalog, session},
    lyrics,
    playback::native::{Client, Observation},
};
use std::time::{Duration, Instant};

/// 验证会话并展示 Apple 实际返回的歌词结构。
pub(super) fn run(storefront: Option<String>, song_id: Option<String>) -> Result<(), String> {
    let session = session::load()?;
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
            let mut client =
                Client::start().map_err(|reason| format!("原生读取不可用: {reason}"))?;
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                match client.sample() {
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
            match lyrics::parse(&raw) {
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
