use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows_future::{AsyncStatus, IAsyncOperation};

/// windows-future 0.3 不再提供阻塞 get()，自己轮询状态
fn block<T>(op: IAsyncOperation<T>) -> windows::core::Result<T>
where
    T: windows::core::RuntimeType,
{
    let started = Instant::now();
    loop {
        if started.elapsed() > Duration::from_secs(2) {
            return Err(windows::core::Error::empty());
        }
        match op.Status()? {
            AsyncStatus::Started => std::thread::sleep(Duration::from_millis(4)),
            AsyncStatus::Completed => return op.GetResults(),
            AsyncStatus::Canceled => return Err(windows::core::Error::empty()),
            AsyncStatus::Error => return Err(windows::core::Error::from_hresult(op.ErrorCode()?)),
            _ => return Err(windows::core::Error::empty()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Native,
    SmtcFallback,
}

#[derive(Clone)]
pub struct Snap {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    /// SMTC 上报的原始进度（1–2 秒一跳）
    pub raw_ms: i64,
    /// 读取到这份快照的时刻
    pub sampled_at: Instant,
    pub playing: bool,
    pub source: Source,
    pub song_id: Option<String>,
    pub queue_id: Option<String>,
    /// Original SMTC timeline timestamp mapped to the local monotonic clock.
    /// Native CurrentPosition has no verified update timestamp.
    pub position_updated_at: Option<Instant>,
    pub timeline_revision: Option<i64>,
    pub native_lyrics: Option<Arc<crate::ttml::Lyrics>>,
}

pub struct Player {
    mgr: GlobalSystemMediaTransportControlsSessionManager,
}

impl Player {
    pub fn new() -> windows::core::Result<Self> {
        let mgr = block(GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?)?;
        Ok(Self { mgr })
    }

    fn session(&self) -> Option<GlobalSystemMediaTransportControlsSession> {
        let sessions = self.mgr.GetSessions().ok()?;
        for i in 0..sessions.Size().ok()? {
            let s = sessions.GetAt(i).ok()?;
            let id = s.SourceAppUserModelId().ok()?.to_string();
            if id.contains("AppleInc.AppleMusicWin") {
                return Some(s);
            }
        }
        None
    }

    pub fn snapshot(&self) -> Option<Snap> {
        let sess = self.session()?;
        let props = block(sess.TryGetMediaPropertiesAsync().ok()?).ok()?;

        let title = props.Title().map(|h| h.to_string()).unwrap_or_default();
        if title.is_empty() {
            return None;
        }

        // 实测 Apple Music 的 SMTC：AlbumTitle 常为空，Artist 是 "歌手 — 专辑"。
        // 这是固定格式的字段拆分，不是另一种识别来源。
        let raw_artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
        let album_title = props
            .AlbumTitle()
            .map(|h| h.to_string())
            .unwrap_or_default();
        let (artist, album) = split_artist(&raw_artist, &album_title);

        let tl = sess.GetTimelineProperties().ok()?;
        let raw_position_ms = tl.Position().map(|t| t.Duration / 10_000).unwrap_or(0);
        let duration_ms = tl.EndTime().map(|t| t.Duration / 10_000).unwrap_or(0);

        let playing = sess
            .GetPlaybackInfo()
            .and_then(|p| p.PlaybackStatus())
            .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);

        let sampled_at = Instant::now();
        let updated = tl.LastUpdatedTime().ok().map(|t| t.UniversalTime);
        let position_updated_at =
            updated.and_then(|t| timeline_instant(t, SystemTime::now(), sampled_at));
        Some(Snap {
            title,
            artist,
            album,
            duration_ms,
            raw_ms: raw_position_ms,
            sampled_at,
            playing,
            source: Source::SmtcFallback,
            song_id: None,
            queue_id: None,
            position_updated_at,
            timeline_revision: updated,
            native_lyrics: None,
        })
    }
}

fn timeline_instant(filetime: i64, wall: SystemTime, sampled: Instant) -> Option<Instant> {
    let now = wall.duration_since(UNIX_EPOCH).ok()?.as_millis() as i128 + 11_644_473_600_000i128;
    let age = now - i128::from(filetime) / 10_000;
    if !(0..=5_000).contains(&age) {
        return None;
    }
    sampled.checked_sub(Duration::from_millis(age as u64))
}

fn split_artist(raw: &str, album_title: &str) -> (String, String) {
    if !album_title.is_empty() {
        return (raw.to_string(), album_title.to_string());
    }
    for sep in [" — ", " – ", " - "] {
        if let Some((a, b)) = raw.split_once(sep) {
            return (a.trim().to_string(), b.trim().to_string());
        }
    }
    (raw.to_string(), String::new())
}

#[cfg(test)]
mod tests {
    use super::split_artist;
    #[test]
    fn timeline_timestamps_reject_stale_and_future_wall_times() {
        use std::time::{Duration, Instant, UNIX_EPOCH};
        let wall = UNIX_EPOCH + Duration::from_secs(100);
        let at = Instant::now();
        let now = (11_644_473_600_000i64 + 100000) * 10000;
        assert_eq!(
            super::timeline_instant(now - 200 * 10000, wall, at),
            at.checked_sub(Duration::from_millis(200))
        );
        assert!(super::timeline_instant(now - 10000 * 10000, wall, at).is_none());
        assert!(super::timeline_instant(now + 10000, wall, at).is_none());
    }

    #[test]
    fn album_title_wins_when_present() {
        assert_eq!(split_artist("A", "B"), ("A".to_string(), "B".to_string()));
    }

    #[test]
    fn smtc_artist_album_is_split() {
        assert_eq!(
            split_artist("Billie Eilish — HIT ME HARD AND SOFT", ""),
            (
                "Billie Eilish".to_string(),
                "HIT ME HARD AND SOFT".to_string()
            )
        );
    }

    #[test]
    fn no_separator_keeps_artist() {
        assert_eq!(split_artist("A", ""), ("A".to_string(), String::new()));
    }
}
