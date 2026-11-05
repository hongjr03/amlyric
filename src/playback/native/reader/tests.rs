use super::*;
use crate::playback::native::process::Region;
use std::collections::BTreeMap;
const BASE: u64 = 0x180000000;
const FACTORY: u64 = 0x100000;
const PLAYER: u64 = 0x110000;
const ITEM: u64 = 0x120000;
const STATE: u64 = 0x130000;
const DESCRIPTOR: u64 = 0x140000;
const LYRICS: u64 = 0x150000;
const STRING: u64 = 0x160000;
const HEADER: u64 = 0x170000;
const TEXT: u64 = 0x180000;
const TTML: &str = "<tt><body><p>fixture</p></body></tt>";
#[derive(Default)]
struct Fixture {
    bytes: BTreeMap<u64, u8>,
    change: Option<fn(&mut Fixture)>,
    regions: Vec<(u64, u64)>,
}
impl Fixture {
    fn put(&mut self, address: u64, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.bytes.insert(address + i as u64, *b);
        }
    }
    fn number(&mut self, address: u64, value: u64) {
        self.put(address, &value.to_le_bytes());
    }
    fn new() -> Self {
        let mut m = Self::default();
        for (address, kind) in [
            (FACTORY, profile::FACTORY),
            (PLAYER, profile::PLAYER),
            (ITEM, profile::ITEM),
            (STATE, profile::STATE),
            (DESCRIPTOR, profile::DESCRIPTOR),
            (LYRICS, profile::LYRICS),
        ] {
            m.put(address, &[0; 0x300]);
            m.number(address, BASE + kind);
        }
        for (address, value) in [
            (FACTORY + 8, PLAYER),
            (PLAYER + 0x28, ITEM),
            (PLAYER + 0xf8, STATE),
            (ITEM + 0x98, 42),
            (ITEM + 0xa0, DESCRIPTOR),
            (ITEM + 0x158, 123450000),
            (ITEM + 0x160, 2000000000),
            (ITEM + 0x1e8, LYRICS),
            (DESCRIPTOR + 0x78, STRING),
        ] {
            m.number(address, value);
        }
        m.put(STATE + 0x28, &[0, 1, 0]);
        m.number(STRING, 6);
        m.put(STRING + 12, b"123456");
        m.put(HEADER, &[0; 24]);
        m.put(HEADER + 4, &(TTML.len() as u32).to_le_bytes());
        m.number(HEADER + 16, TEXT);
        m.put(
            TEXT,
            &TTML
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        m.put(LYRICS + 0x30, &[3, 0, 0, 0, 2, 0, 0, 0]);
        m.number(LYRICS + 0x38, HEADER);
        m.regions.push((FACTORY, 0x300));
        m
    }
}
impl Memory for Fixture {
    fn read(&mut self, address: u64, size: usize) -> Result<Vec<u8>, Error> {
        if address == TEXT
            && let Some(change) = self.change.take()
        {
            change(self);
        }
        (0..size)
            .map(|i| {
                self.bytes
                    .get(&(address + i as u64))
                    .copied()
                    .ok_or(Error::Transition)
            })
            .collect()
    }
    fn region(&mut self, address: u64) -> Result<Option<Region>, Error> {
        Ok(self
            .regions
            .iter()
            .find(|(base, size)| base + size > address)
            .map(|(base, size)| Region {
                base: *base,
                size: *size,
                readable_private: true,
            }))
    }
}
fn reader() -> Reader<Fixture> {
    let mut r = Reader::new(Fixture::new(), BASE);
    r.factory = Some(FACTORY);
    r
}
#[test]
fn complete_asset_and_identity_from_current_item() {
    let s = reader().snapshot().unwrap();
    assert_eq!(s.adam_id.as_deref(), Some("123456"));
    assert_eq!(s.play_queue_item_id.as_deref(), Some("42"));
    assert_eq!(s.position_100ns, "123450000");
    assert_eq!(s.raw_ttml.as_deref(), Some(TTML));
    assert!(s.playing);
}
#[test]
fn changes_during_lyric_copy_discard_entire_snapshot() {
    for change in [
        (|m: &mut Fixture| m.number(PLAYER + 0x28, 0)) as fn(&mut Fixture),
        |m| m.put(STRING + 12, b"654321"),
        |m| m.put(LYRICS + 0x30, &1u32.to_le_bytes()),
        |m| m.number(ITEM, 0),
        |m| m.number(HEADER + 16, 0),
        |m| m.put(STATE + 0x28, &[1, 0, 0]),
    ] {
        let mut r = reader();
        r.memory.change = Some(change);
        assert_eq!(r.snapshot(), Err(Error::Transition));
    }
}
#[test]
fn pause_gated_asset_and_empty_current_do_not_publish_old_data() {
    let mut r = reader();
    r.memory.put(STATE + 0x28, &[1, 0, 0]);
    assert!(!r.snapshot().unwrap().playing);
    r.memory.put(LYRICS + 0x30, &1u32.to_le_bytes());
    assert!(r.snapshot().unwrap().raw_ttml.is_none());
    r.memory.number(PLAYER + 0x28, 0);
    assert!(!r.snapshot().unwrap().item_present);
}
#[test]
fn oversized_and_malformed_strings_rejected() {
    let mut r = reader();
    r.memory
        .put(HEADER + 4, &(5u32 * 1024 * 1024).to_le_bytes());
    assert_eq!(r.snapshot(), Err(Error::Unavailable));
    let mut r = reader();
    r.memory.put(TEXT, &0xd800u16.to_le_bytes());
    assert_eq!(r.snapshot(), Err(Error::Unavailable));
    let mut r = reader();
    r.memory.put(STRING + 12, b"123x56");
    assert_eq!(r.snapshot(), Err(Error::Unavailable));
}
#[test]
fn already_materialized_wide_song_id_works_without_conversion() {
    let mut r = reader();
    r.memory.number(DESCRIPTOR + 0x78, 0);
    r.memory.number(DESCRIPTOR + 0x70, STRING);
    r.memory.put(
        STRING + 12,
        &"123456"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    assert_eq!(r.snapshot().unwrap().adam_id.as_deref(), Some("123456"));
}
#[test]
fn discovery_requires_exactly_one_verified_root() {
    let mut r = Reader::new(Fixture::new(), BASE);
    assert!(r.snapshot().is_ok());
    let mut m = Fixture::new();
    let second = 0x190000;
    m.put(second, &[0; 0x300]);
    m.number(second, BASE + profile::FACTORY);
    m.number(second + 8, PLAYER);
    m.regions.push((second, 0x300));
    assert_eq!(Reader::new(m, BASE).snapshot(), Err(Error::Unavailable));
}
#[test]
fn discovery_budget_and_continuation_are_bounded() {
    struct Sparse(Fixture);
    impl Memory for Sparse {
        fn read(&mut self, address: u64, size: usize) -> Result<Vec<u8>, Error> {
            if size > 0x300 {
                Err(Error::Transition)
            } else {
                self.0.read(address, size)
            }
        }
        fn region(&mut self, address: u64) -> Result<Option<Region>, Error> {
            Ok(if address < 0x10000 + 65 * 1024 * 1024 {
                Some(Region {
                    base: 0x10000,
                    size: 65 * 1024 * 1024,
                    readable_private: true,
                })
            } else if address <= 0x5000000 {
                Some(Region {
                    base: 0x5000000,
                    size: 16,
                    readable_private: true,
                })
            } else {
                None
            })
        }
    }
    let mut memory = Fixture::new();
    memory.number(0x5000000, BASE + profile::FACTORY);
    memory.number(0x5000008, PLAYER);
    let mut r = Reader::new(Sparse(memory), BASE);
    assert_eq!(r.snapshot(), Err(Error::Discovering));
    assert!(r.scan.bytes <= 64 * 1024 * 1024);
    assert!(r.scan.address > 0x10000);
    assert!(r.snapshot().is_ok());
    let mut r = Reader::new(Fixture::new(), BASE);
    r.scan.bytes = 2 * 1024 * 1024 * 1024;
    assert_eq!(r.snapshot(), Err(Error::Unavailable));
}
