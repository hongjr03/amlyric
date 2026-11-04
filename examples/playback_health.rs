//! External playback liveness evidence, with opt-in public pause/seek exercises.
//! No injection or network. SMTC is an observation/control surface here, not the
//! identity/clock truth source.
use serde_json::json;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
};
use windows_future::{AsyncStatus, IAsyncOperation};

fn complete<T: windows::core::RuntimeType>(op: IAsyncOperation<T>) -> windows::core::Result<T> {
    let start = Instant::now();
    loop {
        match op.Status()? {
            AsyncStatus::Completed => return op.GetResults(),
            AsyncStatus::Started if start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(4));
            }
            _ => return Err(windows::core::Error::empty()),
        }
    }
}

struct SeekGuard(
    Option<(
        GlobalSystemMediaTransportControlsSession,
        i64,
        Instant,
        String,
        bool,
    )>,
);
impl SeekGuard {
    fn restore(&mut self) -> windows::core::Result<Option<(bool, i64)>> {
        let Some((session, position, started, title, was_playing)) = self.0.as_ref() else {
            return Ok(None);
        };
        let properties = complete(session.TryGetMediaPropertiesAsync()?)?;
        if properties.Title()? != title.as_str() {
            self.0 = None;
            return Ok(None);
        }
        let requested = *position
            + if *was_playing {
                started.elapsed().as_millis() as i64 * 10000
            } else {
                0
            };
        let accepted = complete(session.TryChangePlaybackPositionAsync(requested)?)?;
        if accepted {
            self.0 = None;
        }
        Ok(Some((accepted, requested)))
    }
}
impl Drop for SeekGuard {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

struct ResumeGuard(Option<GlobalSystemMediaTransportControlsSession>);
impl Drop for ResumeGuard {
    fn drop(&mut self) {
        if let Some(session) = self.0.take()
            && let Ok(operation) = session.TryPlayAsync()
        {
            let _ = complete(operation);
        }
    }
}

fn run() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exercise = args.iter().any(|s| s == "--pause-resume");
    let seek_exercise = args.iter().any(|s| s == "--seek-roundtrip");
    let samples = args
        .first()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 300);
    let interval = args
        .get(1)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(200)
        .clamp(50, 1000);
    let manager = complete(GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?)?;
    let started = Instant::now();
    let mut paused_by_probe = ResumeGuard(None);
    let mut seek_origin = SeekGuard(None);
    for index in 0..samples {
        let sessions = manager.GetSessions()?;
        let mut found = false;
        for i in 0..sessions.Size()? {
            let session = sessions.GetAt(i)?;
            if !session
                .SourceAppUserModelId()?
                .to_string()
                .contains("AppleInc.AppleMusicWin")
            {
                continue;
            }
            found = true;
            let timeline = session.GetTimelineProperties()?;
            let mut state = session.GetPlaybackInfo()?.PlaybackStatus()?;
            if seek_exercise && index == 15 && (state.0 == 4 || state.0 == 5) {
                let position = timeline.Position()?.Duration;
                let end = timeline.EndTime()?.Duration;
                let requested = (position + 100_000_000).min(end - 20_000_000);
                if requested > position {
                    let title = complete(session.TryGetMediaPropertiesAsync()?)?
                        .Title()?
                        .to_string();
                    let accepted = complete(session.TryChangePlaybackPositionAsync(requested)?)?;
                    if accepted {
                        seek_origin.0 = Some((
                            session.clone(),
                            position,
                            Instant::now(),
                            title,
                            state.0 == 4,
                        ));
                    }
                    println!(
                        "{}",
                        json!({"event":"public_control","action":"seek_forward","accepted":accepted,"requested_ms":requested/10000,"elapsed_ms":started.elapsed().as_millis()})
                    );
                }
            }
            if seek_exercise
                && index == 25
                && let Some((accepted, requested)) = seek_origin.restore()?
            {
                println!(
                    "{}",
                    json!({"event":"public_control","action":"seek_restore","accepted":accepted,"requested_ms":requested/10000,"elapsed_ms":started.elapsed().as_millis()})
                );
            }
            if exercise && index == 15 && state.0 == 4 {
                let accepted = complete(session.TryPauseAsync()?)?;
                println!(
                    "{}",
                    json!({"event":"public_control","action":"pause","accepted":accepted,"elapsed_ms":started.elapsed().as_millis()})
                );
                if accepted {
                    paused_by_probe.0 = Some(session.clone());
                }
                state = session.GetPlaybackInfo()?.PlaybackStatus()?;
            }
            if exercise && index == 25 {
                if let Some(paused) = paused_by_probe.0.as_ref() {
                    let accepted = complete(paused.TryPlayAsync()?)?;
                    println!(
                        "{}",
                        json!({"event":"public_control","action":"resume","accepted":accepted,"elapsed_ms":started.elapsed().as_millis()})
                    );
                    if accepted {
                        paused_by_probe.0 = None;
                    }
                }
                state = session.GetPlaybackInfo()?.PlaybackStatus()?;
            }
            let properties = complete(session.TryGetMediaPropertiesAsync()?)?;
            println!(
                "{}",
                json!({"event":"external_playback_health", "elapsed_ms":started.elapsed().as_millis(),
                "unix_ms":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
                "title":properties.Title()?.to_string(), "status":state.0,
                "position_ms":timeline.Position()?.Duration/10000,
                "duration_ms":timeline.EndTime()?.Duration/10000,
                "last_updated_100ns":timeline.LastUpdatedTime()?.UniversalTime})
            );
        }
        if !found {
            println!(
                "{}",
                json!({"event":"external_playback_health", "elapsed_ms":started.elapsed().as_millis(), "session_present":false})
            );
        }
        if index + 1 < samples {
            std::thread::sleep(Duration::from_millis(interval));
        }
    }
    drop(paused_by_probe);
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("External playback health: {error}");
        std::process::exit(1);
    }
}
