//! Subprocess lifecycle checks use the shipped executable, without a Python PATH.
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
struct Worker {
    child: Child,
    frames: mpsc::Receiver<String>,
}
impl Worker {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_amlyric"))
            .arg("--native-worker")
            .env("PATH", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, frames) = mpsc::channel();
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
        Self { child, frames }
    }
    fn send(&mut self, line: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{line}").unwrap();
    }
    fn exit(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < deadline, "worker failed to exit");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[test]
fn rust_worker_needs_no_python_and_closes_on_stop_or_eof() {
    for stop in [false, true] {
        let mut worker = Worker::start();
        worker.send("sample");
        let line = worker
            .frames
            .recv_timeout(Duration::from_secs(3))
            .expect("bounded first sample");
        let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert!(matches!(
            frame["kind"].as_str(),
            Some("snapshot" | "transition" | "unavailable")
        ));
        if stop {
            worker.send("stop");
        } else {
            worker.child.stdin.take();
        }
        worker.exit();
    }
}
#[test]
fn worker_rejects_unbounded_commands_and_ignores_unknown_commands() {
    let mut worker = Worker::start();
    worker.send("unknown command");
    worker.send("sample");
    assert!(worker.frames.recv_timeout(Duration::from_secs(3)).is_ok());
    worker.send(&"x".repeat(100));
    worker.exit();
}
#[test]
fn removed_account_commands_are_rejected_without_launching_an_overlay() {
    for command in ["login", "logout", "probe"] {
        let output = Command::new(env!("CARGO_BIN_EXE_amlyric"))
            .arg(command)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
    let help = Command::new(env!("CARGO_BIN_EXE_amlyric"))
        .arg("help")
        .output()
        .unwrap();
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(help.status.success());
    assert!(
        !["login", "logout", "probe", "--sf"]
            .iter()
            .any(|s| text.contains(s))
    );
}

#[test]
fn disabled_native_reports_unavailability_without_substitution() {
    let directory =
        std::env::temp_dir().join(format!("amlyric-no-account-test-{}", std::process::id()));
    std::fs::create_dir_all(directory.join("amlyric/lyrics/v3/cn")).unwrap();
    std::fs::write(
        directory.join("amlyric/session.bin"),
        b"obsolete invalid session",
    )
    .unwrap();
    std::fs::write(
        directory.join("amlyric/lyrics/v3/cn/123.json"),
        b"obsolete cached lyrics",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_amlyric"))
        .args(["status", "--seconds", "1"])
        .env("AMLYRIC_DISABLE_NATIVE", "1")
        .env("LOCALAPPDATA", &directory)
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(output.status.success());
    for line in String::from_utf8(output.stdout).unwrap().lines() {
        let frame: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(frame["phase"], "source_unavailable");
        assert!(frame["song_id"].is_null());
        assert!(frame["source"].is_null());
        assert_eq!(frame["native_artwork"], false);
    }
    assert_eq!(
        std::fs::read(directory.join("amlyric/session.bin")).unwrap(),
        b"obsolete invalid session"
    );
    std::fs::remove_dir_all(directory).unwrap();
}
