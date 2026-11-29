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
    transition_streak: u8,
}
impl<H: Host> Controller<H> {
    fn new(host: H) -> Self {
        Self {
            host,
            reader: None,
            blocked: None,
            retry: None,
            pid: None,
            transition_streak: 0,
        }
    }
    fn sample(&mut self) -> Frame {
        let pids = match self.host.processes() {
            Ok(pids) => pids,
            Err(_) => {
                self.reader = None;
                self.transition_streak = 0;
                return unavailable("native_model_unavailable");
            }
        };
        if pids.len() != 1 {
            self.reader = None;
            self.blocked = None;
            self.retry = None;
            self.pid = None;
            self.transition_streak = 0;
            return unavailable("no_unique_client");
        }
        let pid = pids[0];
        if self.pid != Some(pid) {
            self.reader = None;
            self.retry = None;
            self.blocked = None;
            self.pid = Some(pid);
            self.transition_streak = 0;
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
            Ok(snapshot) => {
                self.transition_streak = 0;
                Frame::Snapshot {
                    snapshot: Box::new(snapshot),
                }
            }
            Err(Error::Discovering) => Frame::Transition,
            Err(Error::Transition) => {
                self.transition_streak = self.transition_streak.saturating_add(1);
                if self.transition_streak >= 4 {
                    self.transition_streak = 0;
                    if let Some((_, reader)) = &mut self.reader {
                        reader.reset();
                    }
                }
                Frame::Transition
            }
            Err(Error::FactoryLost) => {
                self.transition_streak = 0;
                if let Some((_, reader)) = &mut self.reader {
                    reader.reset();
                }
                Frame::Transition
            }
            Err(Error::Unsupported) => {
                self.transition_streak = 0;
                self.reader = None;
                self.blocked = Some(pid);
                unavailable("unsupported_version")
            }
            Err(Error::Unavailable) => {
                self.transition_streak = 0;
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
            item_artist: None,
            item_album: None,
            item_subtitle: None,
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

    #[test]
    fn brief_transitions_preserve_discovered_factory_until_streak_exceeds_limit() {
        struct SharedTransient {
            fail_reads: Arc<AtomicUsize>,
            allow_discovery: Arc<std::sync::atomic::AtomicBool>,
        }
        impl Memory for SharedTransient {
            fn read(&mut self, address: u64, size: usize) -> Result<Vec<u8>, Error> {
                if address == 0x20000
                    && self
                        .fail_reads
                        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                        .is_ok()
                {
                    return Err(Error::Transition);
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
                    (self.allow_discovery.load(Ordering::SeqCst) && address <= 0x10000).then_some(
                        process::Region {
                            base: 0x10000,
                            size: 16,
                            readable_private: true,
                        },
                    ),
                )
            }
        }
        struct SharedHost {
            fail_reads: Arc<AtomicUsize>,
            allow_discovery: Arc<std::sync::atomic::AtomicBool>,
        }
        impl Host for SharedHost {
            type Memory = SharedTransient;
            fn processes(&mut self) -> Result<Vec<u32>, Error> {
                Ok(vec![1])
            }
            fn open(&mut self, _: u32) -> Result<(SharedTransient, u64, Layout), Error> {
                Ok((
                    SharedTransient {
                        fail_reads: self.fail_reads.clone(),
                        allow_discovery: self.allow_discovery.clone(),
                    },
                    0,
                    test_layout(),
                ))
            }
        }

        let fail_reads = Arc::new(AtomicUsize::new(0));
        let allow_discovery = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let mut c = Controller::new(SharedHost {
            fail_reads: fail_reads.clone(),
            allow_discovery: allow_discovery.clone(),
        });
        assert!(matches!(c.sample(), Frame::Snapshot { .. }));
        allow_discovery.store(false, Ordering::SeqCst);

        fail_reads.store(2, Ordering::SeqCst);
        assert!(matches!(c.sample(), Frame::Transition));
        assert!(matches!(c.sample(), Frame::Transition));
        assert!(matches!(c.sample(), Frame::Snapshot { .. }));

        // 4 consecutive transitions reset the reader (and with discovery disabled, fails).
        fail_reads.store(4, Ordering::SeqCst);
        for _ in 0..4 {
            assert!(matches!(c.sample(), Frame::Transition));
        }
        assert!(matches!(c.sample(), Frame::Unavailable { .. }));
    }
}
