use super::*;
use crate::native::{layout::Layout, process::Region};
use std::collections::BTreeMap;
const BASE: u64 = 0x180000000;
const FACTORY: u64 = 0x100000;
const PLAYER: u64 = 0x110000;
const ITEM: u64 = 0x120000;
const STATE: u64 = 0x130000;
const DESCRIPTOR: u64 = 0x140000;
const LYRICS: u64 = 0x150000;
const CONTAINER: u64 = 0x1d0000;
const STRING: u64 = 0x160000;
const HEADER: u64 = 0x170000;
const TEXT: u64 = 0x180000;
const TTML: &str = "<tt><body><p>fixture</p></body></tt>";

/// The same shape the derivation produces for the shipped client.
fn layout() -> Layout {
    Layout {
        factory: FACTORY as u32,
        player: PLAYER as u32,
        item: ITEM as u32,
        state: STATE as u32,
        descriptor: DESCRIPTOR as u32,
        lyrics: LYRICS as u32,
        artwork: ART as u32,
        factory_current: 0x8,
        player_item: 0x28,
        player_state: 0xf8,
        item_artwork: 0xd0,
        item_title: 0x110,
        item_artist: None,
        item_album: None,
        item_subtitle: None,
        item_position: 0x158,
        item_duration: 0x160,
        item_queue: 0x98,
        item_lyrics: 0x1e8,
        state_flags: 0x28,
        descriptor_adam_id: 0x70,
        descriptor_delta: 0x40,
        lyrics_state: 0x30,
        lyrics_source: 0x34,
        lyrics_ttml: 0x38,
        artwork_uri: 0x38,
    }
}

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
            (FACTORY, FACTORY),
            (PLAYER, PLAYER),
            (ITEM, ITEM),
            (STATE, STATE),
            (DESCRIPTOR, DESCRIPTOR),
            (LYRICS, LYRICS),
            (CONTAINER, DESCRIPTOR),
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
            (ITEM + 0xe0, CONTAINER),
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
    let mut r = Reader::new(Fixture::new(), BASE, layout());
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
fn non_ttml_lyric_string_is_rejected() {
    let mut r = reader();
    r.memory.put(TEXT, &[b'x', 0]);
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
fn descriptor_field_is_identified_by_the_container_pair() {
    // The item exposes its own descriptor and its container's; the derived
    // distance between the two getters picks the item's own field.
    let mut r = reader();
    assert_eq!(r.snapshot().unwrap().adam_id.as_deref(), Some("123456"));
    assert_eq!(r.descriptor, Some(0xa0));
    // Only one descriptor in the object is not enough to identify the field.
    let mut r = reader();
    r.memory.number(ITEM + 0xe0, 0);
    assert_eq!(r.snapshot(), Err(Error::Unavailable));
    // A second matching pair is ambiguous, not a guess.
    let mut r = reader();
    r.memory.number(ITEM + 0x140, DESCRIPTOR);
    r.memory.number(ITEM + 0x180, CONTAINER);
    assert_eq!(r.snapshot(), Err(Error::Unavailable));
}

#[test]
fn discovery_requires_exactly_one_verified_root() {
    let mut r = Reader::new(Fixture::new(), BASE, layout());
    assert!(r.snapshot().is_ok());
    let mut m = Fixture::new();
    let second = 0x190000;
    m.put(second, &[0; 0x300]);
    m.number(second, BASE + u64::from(layout().factory));
    m.number(second + 8, PLAYER);
    m.regions.push((second, 0x300));
    assert_eq!(
        Reader::new(m, BASE, layout()).snapshot(),
        Err(Error::Unavailable)
    );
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
    memory.number(0x5000000, BASE + u64::from(layout().factory));
    memory.number(0x5000008, PLAYER);
    let mut r = Reader::new(Sparse(memory), BASE, layout());
    assert_eq!(r.snapshot(), Err(Error::Discovering));
    assert!(r.scan.bytes <= 64 * 1024 * 1024);
    assert!(r.scan.address > 0x10000);
    assert!(r.snapshot().is_ok());
    let mut r = Reader::new(Fixture::new(), BASE, layout());
    r.scan.bytes = 2 * 1024 * 1024 * 1024;
    assert_eq!(r.snapshot(), Err(Error::Unavailable));
}

const ART: u64 = 0x190000;
const URI: u64 = 0x1a0000;
const URI_TABLE: u64 = 0x7001_0000;
const URI_HEADER: u64 = 0x1b0000;
const URI_TEXT: u64 = 0x1c0000;

fn artwork_reader() -> Reader<Fixture> {
    let mut r = reader();
    r.memory.put(ART, &[0; 0x100]);
    r.memory.put(URI, &[0; 0x100]);
    r.memory.number(ITEM + 0xd0, ART);
    r.memory.number(ART, BASE + u64::from(layout().artwork));
    r.memory.number(ART + 0x38, URI);
    r.memory.number(URI, URI_TABLE);
    r.memory.number(URI_TABLE, 0x7000_1234);
    let text = "amp-artwork-id://42.dbid/874F2145-5D3F-47ED-81AC-797D092DC321_1.1";
    r.memory.put(URI_HEADER, &[0; 24]);
    r.memory
        .put(URI_HEADER + 4, &(text.len() as u32).to_le_bytes());
    r.memory.number(URI_HEADER + 16, URI_TEXT);
    r.memory.put(
        URI_TEXT,
        &text
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    r.memory.number(URI + 0x78, URI_HEADER);
    r
}

#[test]
fn current_artwork_is_optional_gated_and_rechecked_without_losing_lyrics() {
    let mut r = artwork_reader();
    let s = r.snapshot().unwrap();
    assert_eq!(s.artwork.as_ref().unwrap().library_id, 42);
    assert_eq!(r.uri, Some((0x78, 0x80)));
    assert_eq!(s.raw_ttml.as_deref(), Some(TTML));
    r.memory.number(URI + 0x78, 0);
    r.memory.number(URI + 0x80, URI_HEADER);
    assert!(r.snapshot().unwrap().artwork.is_some());
    for (index, change) in [
        (|m: &mut Fixture| m.put(URI_TEXT, &[b'x', 0])) as fn(&mut Fixture),
        |m| m.number(ART, BASE + ITEM),
        |m| m.number(URI + 0x78, 0),
        |m| m.put(URI_HEADER + 4, &513u32.to_le_bytes()),
        |m| m.number(URI, 0x1234),
    ]
    .into_iter()
    .enumerate()
    {
        let mut r = artwork_reader();
        change(&mut r.memory);
        let s = r.snapshot().unwrap();
        assert!(s.artwork.is_none(), "case {index}: {:?}", s.artwork);
        assert_eq!(s.raw_ttml.as_deref(), Some(TTML));
    }
    // The artwork was copied before TTML. Changing it during the latter must
    // discard the old artwork without making the valid current lyrics unusable.
    let mut r = artwork_reader();
    r.memory.change = Some(|m| m.number(URI + 0x78, 0));
    let s = r.snapshot().unwrap();
    assert!(s.artwork.is_none());
    assert!(s.raw_ttml.is_some());
    let mut r = artwork_reader();
    r.memory.change = Some(|m| m.number(ITEM + 0xd0, 0));
    assert!(r.snapshot().unwrap().artwork.is_none());
}

#[test]
fn item_queue_at_end_of_layout_does_not_overread_and_lost_factory_reports_distinct_error() {
    let mut r = reader();
    r.layout.item_queue = 0x200;
    r.memory.number(ITEM + 0x200, 42);
    // Erase bytes immediately after item_queue + 8 so any 16-byte overread fails.
    for b in 0x208..0x210 {
        r.memory.bytes.remove(&(ITEM + b));
    }
    assert_eq!(
        r.snapshot().unwrap().play_queue_item_id.as_deref(),
        Some("42")
    );

    r.memory.number(FACTORY, 0);
    assert_eq!(r.snapshot(), Err(Error::FactoryLost));
}

#[test]
fn optional_artist_and_album_are_read_when_present() {
    let mut r = reader();
    r.layout.item_artist = Some(0x118);
    r.layout.item_album = Some(0x120);
    let write_hstring = |m: &mut Fixture, hdr: u64, txt: u64, val: &str| {
        m.put(hdr, &[0; 24]);
        m.put(hdr + 4, &(val.encode_utf16().count() as u32).to_le_bytes());
        m.number(hdr + 16, txt);
        m.put(
            txt,
            &val.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
    };
    write_hstring(&mut r.memory, 0x200000, 0x210000, "YOASOBI");
    write_hstring(&mut r.memory, 0x220000, 0x230000, "THE BOOK 3");
    r.memory.number(ITEM + 0x118, 0x200000);
    r.memory.number(ITEM + 0x120, 0x220000);
    let snap = r.snapshot().unwrap();
    assert_eq!(snap.artist, "YOASOBI");
    assert_eq!(snap.album, "THE BOOK 3");

    // Subtitle fallback splits `"Artist — Album"` when `artist` and `album` are empty.
    let mut r_sub = reader();
    r_sub.layout.item_subtitle = Some(0x118);
    write_hstring(
        &mut r_sub.memory,
        0x240000,
        0x250000,
        "魏如萱 \u{2014} Have A Nice Day",
    );
    r_sub.memory.number(ITEM + 0x118, 0x240000);
    let snap_sub = r_sub.snapshot().unwrap();
    assert_eq!(snap_sub.artist, "魏如萱");
    assert_eq!(snap_sub.album, "Have A Nice Day");
}
