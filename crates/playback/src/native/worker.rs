//! Worker lifecycle: exactly one client, version blocking and bounded failure retries.
use super::{
    Error, Frame,
    process::{self, Memory, Process},
    reader::Reader,
};
use std::{
    io::{BufRead, Write},
    time::{Duration, Instant},
};
trait Host {
    type Memory: Memory;
    fn processes(&mut self) -> Result<Vec<u32>, Error>;
    fn open(&mut self, pid: u32) -> Result<(Self::Memory, u64, super::layout::Layout), Error>;
}
struct Windows;
impl Host for Windows {
    type Memory = Process;
    fn processes(&mut self) -> Result<Vec<u32>, Error> {
        process::processes()
    }
    fn open(&mut self, pid: u32) -> Result<(Process, u64, super::layout::Layout), Error> {
        Process::open(pid)
    }
}
struct Controller<H: Host> {
    host: H,
    reader: Option<(u32, Reader<H::Memory>)>,
    blocked: Option<u32>,
    retry: Option<Instant>,
    pid: Option<u32>,
}
impl<H: Host> Controller<H> {
    fn new(host: H) -> Self {
        Self {
            host,
            reader: None,
            blocked: None,
            retry: None,
            pid: None,
        }
    }
    fn sample(&mut self) -> Frame {
        let pids = match self.host.processes() {
            Ok(pids) => pids,
            Err(_) => {
                self.reader = None;
                return unavailable("native_model_unavailable");
            }
        };
        if pids.len() != 1 {
            self.reader = None;
            self.blocked = None;
            self.retry = None;
            self.pid = None;
            return unavailable("no_unique_client");
        }
        let pid = pids[0];
        if self.pid != Some(pid) {
            self.reader = None;
            self.retry = None;
            self.blocked = None;
            self.pid = Some(pid);
        }
        if self.blocked == Some(pid) {
            return unavailable("unsupported_version");
        }
        if self.retry.is_some_and(|at| Instant::now() < at) {
            return unavailable("native_model_unavailable");
        }
        let result = (|| {
            if self.reader.is_none() {
                let (memory, base, layout) = self.host.open(pid)?;
                self.reader = Some((pid, Reader::new(memory, base, layout)));
            }
            self.reader.as_mut().unwrap().1.snapshot()
        })();
        match result {
            Ok(snapshot) => Frame::Snapshot { snapshot },
            Err(Error::Discovering) => Frame::Transition,
            Err(Error::Transition) => {
                if let Some((_, reader)) = &mut self.reader {
                    reader.reset();
                }
                Frame::Transition
            }
            Err(Error::Unsupported) => {
                self.reader = None;
                self.blocked = Some(pid);
                unavailable("unsupported_version")
            }
            Err(Error::Unavailable) => {
                self.reader = None;
                self.retry = Some(Instant::now() + Duration::from_secs(2));
                unavailable("native_model_unavailable")
            }
        }
    }
}
fn unavailable(reason: &str) -> Frame {
    Frame::Unavailable {
        reason: reason.into(),
    }
}
fn serve<H: Host>(host: H, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    let mut controller = Controller::new(host);
    // A valid command is short; never accumulate arbitrary stdin in memory.
    let mut input = input;
    let mut buffer = String::new();
    loop {
        buffer.clear();
        if std::io::Read::take(&mut input, 65).read_line(&mut buffer)? == 0 {
            break;
        }
        if buffer.len() > 64 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "worker command too long",
            ));
        }
        match buffer.trim() {
            "stop" => break,
            "sample" => {
                serde_json::to_writer(&mut output, &controller.sample())?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
            _ => {}
        }
    }
    Ok(())
}
pub fn run() {
    let _ = serve(Windows, std::io::stdin().lock(), std::io::stdout().lock());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::layout::Layout;
    use std::{
        collections::VecDeque,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };
    /// Root discovery only needs the two vtable tags used below.
    fn test_layout() -> Layout {
        Layout {
            factory: 0x30000,
            player: 0x30001,
            item: 0,
            state: 0,
            descriptor: 0,
            lyrics: 0,
            artwork: 0,
            factory_current: 0x8,
            player_item: 0x28,
            player_state: 0xf8,
            item_artwork: 0,
            item_title: 0,
            item_position: 0,
            item_duration: 0,
            item_queue: 0,
            item_lyrics: 0,
            state_flags: 0,
            descriptor_adam_id: 0,
            descriptor_delta: 0x40,
            lyrics_state: 0,
            lyrics_source: 0,
            lyrics_ttml: 0,
            artwork_uri: 0,
        }
    }
    struct Empty {
        drops: Arc<AtomicUsize>,
        usable: bool,
    }
    impl Drop for Empty {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }
    impl Memory for Empty {
        fn read(&mut self, address: u64, size: usize) -> Result<Vec<u8>, Error> {
            if !self.usable {
                return Err(Error::Unavailable);
            }
            let mut bytes = Vec::new();
            for offset in (0..size).step_by(8) {
                let value: u64 = match address + offset as u64 {
                    0x10000 => 0x30000,
                    0x10008 => 0x20000,
                    0x20000 => 0x30001,
                    0x20028 | 0x200f8 => 0,
                    _ => return Err(Error::Transition),
                };
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.truncate(size);
            Ok(bytes)
        }
        fn region(&mut self, address: u64) -> Result<Option<process::Region>, Error> {
            Ok(
                (self.usable && address <= 0x10000).then_some(process::Region {
                    base: 0x10000,
                    size: 16,
                    readable_private: true,
                }),
            )
        }
    }
    struct Mock {
        pids: VecDeque<Vec<u32>>,
        opens: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
        unsupported: bool,
        usable: bool,
    }
    impl Host for Mock {
        type Memory = Empty;
        fn processes(&mut self) -> Result<Vec<u32>, Error> {
            Ok(self.pids.pop_front().unwrap())
        }
        fn open(&mut self, _: u32) -> Result<(Empty, u64, Layout), Error> {
            self.opens.fetch_add(1, Ordering::SeqCst);
            if self.unsupported {
                Err(Error::Unsupported)
            } else {
                Ok((
                    Empty {
                        drops: self.drops.clone(),
                        usable: self.usable,
                    },
                    0,
                    test_layout(),
                ))
            }
        }
    }
    fn host(pids: Vec<Vec<u32>>, unsupported: bool) -> Mock {
        Mock {
            pids: pids.into(),
            opens: Arc::default(),
            drops: Arc::default(),
            unsupported,
            usable: false,
        }
    }
    #[test]
    fn unsupported_version_blocked_until_pid_changes() {
        let mut c = Controller::new(host(vec![vec![1], vec![1], vec![2]], true));
        for _ in 0..3 {
            assert!(
                matches!(c.sample(),Frame::Unavailable{reason} if reason=="unsupported_version")
            );
        }
        assert_eq!(c.host.opens.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn failures_back_off_and_new_process_retries_immediately() {
        let mut c = Controller::new(host(vec![vec![1], vec![1], vec![2]], false));
        for _ in 0..3 {
            assert!(matches!(c.sample(), Frame::Unavailable { .. }));
        }
        assert_eq!(c.host.opens.load(Ordering::SeqCst), 2);
        assert_eq!(c.host.drops.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn process_replacement_and_disappearance_release_live_handles() {
        let mut h = host(vec![vec![1], vec![2], vec![]], false);
        h.usable = true;
        let mut controller = Controller::new(h);
        assert!(matches!(controller.sample(), Frame::Snapshot { .. }));
        assert_eq!(controller.host.drops.load(Ordering::SeqCst), 0);
        assert!(matches!(controller.sample(), Frame::Snapshot { .. }));
        assert_eq!(controller.host.drops.load(Ordering::SeqCst), 1);
        assert!(
            matches!(controller.sample(),Frame::Unavailable{reason} if reason=="no_unique_client")
        );
        assert_eq!(controller.host.drops.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn eof_stop_and_broken_output_release_reader() {
        for commands in ["sample\n", "sample\nstop\nsample\n"] {
            let mut h = host(vec![vec![1]], false);
            h.usable = true;
            let drops = h.drops.clone();
            let opens = h.opens.clone();
            let mut output = Vec::new();
            serve(h, commands.as_bytes(), &mut output).unwrap();
            assert_eq!(opens.load(Ordering::SeqCst), 1);
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert!(
                matches!(serde_json::from_slice::<Frame>(&output).unwrap(),Frame::Snapshot{snapshot} if !snapshot.item_present)
            );
            assert_eq!(output.iter().filter(|b| **b == b'\n').count(), 1);
        }
        let mut h = host(vec![vec![1]], false);
        h.usable = true;
        let drops = h.drops.clone();
        assert!(
            serve(
                h,
                b"sample\n".as_slice(),
                std::io::Cursor::new(&mut [0u8; 0][..])
            )
            .is_err()
        );
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
