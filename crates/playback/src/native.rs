//! Parent-owned external native model reader. The worker only reads remote memory;
//! unknown layouts, read failures or timeouts report source unavailability.
mod image;
mod layout;
mod metadata;
mod pe;
mod process;
mod profile;
mod reader;
mod worker;

pub use profile::{PACKAGE_FAMILY, package_caches_verified};

/// Derives the client's player layout and describes it, without touching the
/// client's memory. Used by `amlyric doctor`.
pub fn describe_layout() -> Result<String, String> {
    let pids = process::processes().map_err(|_| "找不到 Apple Music 进程".to_string())?;
    if pids.len() != 1 {
        return Err(format!("期望一个 Apple Music 进程，实际 {}", pids.len()));
    }
    let (base, layout) = process::layout_for(pids[0]).map_err(|err| match err {
        process::LayoutError::Unavailable => "未能定位进程内的 AMP.Services.dll".to_string(),
        process::LayoutError::Unsupported(reason) => reason,
    })?;
    Ok(format!("module base {base:#x}\n{layout}"))
}

pub use worker::run as run_worker;
#[derive(Debug, PartialEq, Eq)]
enum Error {
    Discovering,
    Transition,
    FactoryLost,
    Unsupported,
    Unavailable,
}
use crate::{
    LyricSource, NativeArtwork, Snapshot,
    cache::{self, Lookup},
};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Frame {
    Snapshot { snapshot: Box<Sample> },
    Transition,
    Unavailable { reason: String },
}
#[derive(Default, Deserialize, Serialize, Debug, PartialEq)]
struct Sample {
    item_present: bool,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    album: String,
    #[serde(default)]
    position_100ns: String,
    #[serde(default)]
    duration_100ns: String,
    #[serde(default)]
    playing: bool,
    adam_id: Option<String>,
    play_queue_item_id: Option<String>,
    raw_ttml: Option<String>,
    #[serde(default)]
    artwork: Option<NativeArtwork>,
}

pub enum Observation {
    Snapshot(Snapshot),
    NoItem,
    Transition,
    Unavailable(String),
}

pub struct Client {
    child: Child,
    lines: mpsc::Receiver<String>,
    last_lyrics: Option<(String, String, Arc<crate::lyrics::Lyrics>)>,
    cached_asset: Lookup,
    /// Last native position with its estimated production time and the time we
    /// saw it. The client updates the field about once a second, so the change
    /// happened between two samples; the midpoint bounds the error to half a
    /// polling interval instead of a full one.
    last_position: Option<(i64, Instant, Instant)>,
}
impl Client {
    pub fn start() -> Result<Self, String> {
        if std::env::var_os("AMLYRIC_DISABLE_NATIVE").is_some() {
            return Err("disabled".into());
        }
        Self::start_executable(
            std::env::current_exe().map_err(|_| "worker_unavailable".to_string())?,
        )
    }
    /// Starts the worker entry point in the application executable.
    /// The host executable must dispatch `--native-worker` to [`run_worker`].
    pub fn start_executable(executable: std::path::PathBuf) -> Result<Self, String> {
        let mut command = Command::new(executable);
        command
            .arg("--native-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .map_err(|_| "worker_unavailable".to_string())?;
        let (tx, lines) = mpsc::sync_channel(1);
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else {
                    break;
                };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            lines,
            last_lyrics: None,
            cached_asset: Lookup::new(),
            last_position: None,
        })
    }
    pub fn sample(&mut self) -> Observation {
        if writeln!(self.child.stdin.as_mut().unwrap(), "sample").is_err() {
            return Observation::Unavailable("worker_exited".into());
        }
        let frame = self
            .lines
            .recv_timeout(Duration::from_secs(2))
            .ok()
            .and_then(|line| serde_json::from_str::<Frame>(&line).ok());
        match frame {
            Some(Frame::Snapshot { snapshot: s }) if s.item_present => {
                let s = *s;
                let (Ok(raw), Ok(duration)) = (
                    s.position_100ns.parse::<i64>(),
                    s.duration_100ns.parse::<i64>(),
                ) else {
                    return Observation::Unavailable("invalid_native_time".into());
                };
                if raw < 0 || duration < 0 {
                    return Observation::Unavailable("invalid_native_time".into());
                }
                let id = s.adam_id.filter(|id| {
                    !id.is_empty()
                        && id.len() <= 32
                        && id.bytes().all(|b| b.is_ascii_digit())
                        && id != "0"
                });
                let key = format!("{:?}:{:?}", id, s.play_queue_item_id);
                // The item's own TTML wins. Only when the client has not installed
                // it do we use the asset the client already fetched for this exact
                // catalog id; a track with no such asset simply has no lyrics.
                let source = if s.raw_ttml.is_some() {
                    LyricSource::Native
                } else {
                    LyricSource::ClientCache
                };
                let raw_ttml = s.raw_ttml.or_else(|| {
                    let id = id.as_deref()?;
                    self.cached_asset
                        .poll(&key, Instant::now(), |since| cache::ttml(id, since))
                });
                let lyrics = raw_ttml.and_then(|raw| {
                    if let Some((old_key, old_raw, lyrics)) = &self.last_lyrics
                        && old_key == &key
                        && old_raw == &raw
                    {
                        return Some(lyrics.clone());
                    }
                    let lyrics = Arc::new(crate::lyrics::parse(&raw)?);
                    self.last_lyrics = Some((key.clone(), raw, lyrics.clone()));
                    Some(lyrics)
                });
                let lyric_source = lyrics.as_ref().map(|_| source);
                let observed = Instant::now();
                let sampled_at = match self.last_position {
                    Some((last_raw, estimated, _)) if last_raw == raw => estimated,
                    Some((_, _, seen)) => seen + (observed - seen) / 2,
                    None => observed,
                };
                self.last_position = Some((raw, sampled_at, observed));
                Observation::Snapshot(Snapshot {
                    duration_ms: duration / 10000,
                    raw_ms: raw / 10000,
                    sampled_at,
                    playing: s.playing,
                    song_id: id,
                    queue_id: s.play_queue_item_id,
                    title: s.title,
                    artist: s.artist,
                    album: s.album,
                    native_lyrics: lyrics,
                    lyric_source,
                    native_artwork: s.artwork,
                })
            }
            Some(Frame::Snapshot { .. }) => {
                self.last_lyrics = None;
                Observation::NoItem
            }
            Some(Frame::Transition) => Observation::Transition,
            Some(Frame::Unavailable { reason }) => {
                self.last_lyrics = None;
                Observation::Unavailable(reason)
            }
            None => Observation::Unavailable("worker_timeout_or_protocol".into()),
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if let Some(stdin) = self.child.stdin.as_mut() {
            let _ = writeln!(stdin, "stop");
        }
        // Give the worker a bounded chance to close its read-only process handle.
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
