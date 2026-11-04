//! Parent-owned external native model reader. The worker only reads remote memory;
//! unknown layouts, read failures or timeouts report source unavailability.
use crate::smtc::{Snap, Source};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Frame {
    Snapshot { snapshot: NativeSample },
    Transition,
    Unavailable { reason: String },
}
#[derive(Deserialize)]
struct NativeSample {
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
}

pub enum Observation {
    Snapshot(Snap),
    NoItem,
    Transition,
    Unavailable(String),
}

pub struct Bridge {
    child: Child,
    lines: mpsc::Receiver<String>,
    last_lyrics: Option<(String, String, Arc<crate::ttml::Lyrics>)>,
}
impl Bridge {
    pub fn start() -> Result<Self, String> {
        if std::env::var_os("AMLYRIC_DISABLE_NATIVE").is_some() {
            return Err("disabled".into());
        }
        let python = std::env::var_os("AMLYRIC_PYTHON")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::current_exe()
                    .ok()?
                    .parent()
                    .map(|p| p.join(".venv/Scripts/python.exe"))
                    .filter(|p| p.exists())
            })
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .map(|p| p.join(".venv/Scripts/python.exe"))
                    .filter(|p| p.exists())
            })
            .unwrap_or_else(|| std::path::PathBuf::from("python"));
        let mut command = Command::new(python);
        command
            .args(["-u", "-c", include_str!("native_memory.py")])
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
            .map_err(|_| "python_unavailable".to_string())?;
        let (tx, lines) = mpsc::channel();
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
        })
    }
    pub fn sample(&mut self) -> Observation {
        if writeln!(self.child.stdin.as_mut().unwrap(), "sample").is_err() {
            return Observation::Unavailable("bridge_exited".into());
        }
        let frame = self
            .lines
            .recv_timeout(Duration::from_secs(2))
            .ok()
            .and_then(|line| serde_json::from_str::<Frame>(&line).ok());
        match frame {
            Some(Frame::Snapshot { snapshot: s }) if s.item_present => {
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
                let lyrics = s.raw_ttml.and_then(|raw| {
                    if let Some((old_key, old_raw, lyrics)) = &self.last_lyrics
                        && old_key == &key
                        && old_raw == &raw
                    {
                        return Some(lyrics.clone());
                    }
                    let lyrics = Arc::new(crate::ttml::parse(&raw)?);
                    self.last_lyrics = Some((key, raw, lyrics.clone()));
                    Some(lyrics)
                });
                Observation::Snapshot(Snap {
                    title: s.title,
                    artist: s.artist,
                    album: s.album,
                    duration_ms: duration / 10000,
                    raw_ms: raw / 10000,
                    // Receipt is an upper bound, not a verified native field-update timestamp.
                    sampled_at: Instant::now(),
                    playing: s.playing,
                    source: Source::Native,
                    song_id: id,
                    queue_id: s.play_queue_item_id,
                    position_updated_at: None,
                    timeline_revision: None,
                    native_lyrics: lyrics,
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
            None => Observation::Unavailable("bridge_timeout_or_protocol".into()),
        }
    }
}
impl Drop for Bridge {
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
