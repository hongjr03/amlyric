//! Copy a validated current-item snapshot; never invoke private media functions.
use super::{Error, Sample, process::Memory, profile};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
fn i64_at(bytes: &[u8], offset: usize) -> i64 {
    i64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
type LyricKey = (u64, i64, u64, u32, u32, u64);
struct Discovery {
    address: u64,
    candidates: BTreeSet<u64>,
    bytes: usize,
}
impl Default for Discovery {
    fn default() -> Self {
        Self {
            address: 0x10000,
            candidates: BTreeSet::new(),
            bytes: 0,
        }
    }
}
pub(super) struct Reader<M> {
    memory: M,
    base: u64,
    factory: Option<u64>,
    scan: Discovery,
    lyrics: Option<(LyricKey, String)>,
}
impl<M: Memory> Reader<M> {
    pub fn new(memory: M, base: u64) -> Self {
        Self {
            memory,
            base,
            factory: None,
            scan: Discovery::default(),
            lyrics: None,
        }
    }
    pub fn reset(&mut self) {
        self.factory = None;
        self.lyrics = None;
        self.scan = Discovery::default();
    }
    fn number(&mut self, address: u64) -> Result<u64, Error> {
        Ok(u64_at(&self.memory.read(address, 8)?, 0))
    }
    fn typed(&mut self, address: u64, kind: u64) -> Result<(), Error> {
        if address == 0 || self.number(address)? != self.base + kind {
            return Err(Error::Transition);
        }
        Ok(())
    }
    fn discover(&mut self) -> Result<(), Error> {
        let needle = (self.base + profile::FACTORY).to_le_bytes();
        let deadline = Instant::now() + Duration::from_millis(350);
        let mut batch = 0;
        while self.scan.address < 0x7fffffffffff {
            let Some(region) = self.memory.region(self.scan.address)? else {
                break;
            };
            let start = region.base.max(self.scan.address);
            let end = region
                .base
                .checked_add(region.size)
                .ok_or(Error::Unavailable)?;
            if end <= self.scan.address {
                return Err(Error::Unavailable);
            }
            if region.readable_private {
                let mut cursor = start;
                while cursor < end {
                    if Instant::now() >= deadline || batch >= 64 * 1024 * 1024 {
                        self.scan.address = cursor;
                        return Err(Error::Discovering);
                    }
                    let size = (end - cursor).min(1024 * 1024) as usize;
                    self.scan.bytes += size;
                    batch += size;
                    if self.scan.bytes > 2 * 1024 * 1024 * 1024 {
                        return Err(Error::Unavailable);
                    }
                    match self.memory.read(cursor, size) {
                        Ok(raw) => {
                            // Vtables and objects are pointer-aligned; scan every
                            // aligned word, including the final complete word.
                            let first = ((8 - cursor % 8) % 8) as usize;
                            for offset in (first..raw.len().saturating_sub(7)).step_by(8) {
                                if raw[offset..offset + 8] == needle {
                                    let candidate = cursor + offset as u64;
                                    if let Ok(player) = self.number(candidate + 8)
                                        && self.typed(player, profile::PLAYER).is_ok()
                                    {
                                        self.scan.candidates.insert(candidate);
                                    }
                                }
                            }
                        }
                        Err(Error::Transition) => {}
                        Err(error) => return Err(error),
                    }
                    cursor += size as u64;
                }
            }
            self.scan.address = end;
        }
        let mut roots = Vec::new();
        for candidate in self.scan.candidates.clone() {
            if self.typed(candidate, profile::FACTORY).is_ok()
                && let Ok(player) = self.number(candidate + 8)
                && self.typed(player, profile::PLAYER).is_ok()
            {
                roots.push(candidate);
            }
        }
        self.scan = Discovery::default();
        if roots.len() != 1 {
            return Err(Error::Unavailable);
        }
        self.factory = Some(roots[0]);
        Ok(())
    }
    fn hstring(&mut self, handle: u64, limit: usize) -> Result<String, Error> {
        if handle == 0 {
            return Ok(String::new());
        }
        let header = self.memory.read(handle, 24)?;
        let length = u32_at(&header, 4) as usize;
        if length > limit {
            return Err(Error::Unavailable);
        }
        let bytes = if length > 0 {
            self.memory.read(u64_at(&header, 16), length * 2)?
        } else {
            Vec::new()
        };
        let value = String::from_utf16(
            &bytes
                .chunks_exact(2)
                .map(|s| u16::from_le_bytes([s[0], s[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| Error::Unavailable)?;
        if self.memory.read(handle, 24)? != header {
            return Err(Error::Transition);
        }
        Ok(value)
    }
    fn adam_id(&mut self, descriptor: u64) -> Result<String, Error> {
        let twins = self.memory.read(descriptor + 0x70, 16)?;
        let (wide, narrow) = (u64_at(&twins, 0), u64_at(&twins, 8));
        let pointer = if narrow != 0 { narrow } else { wide };
        let value = if pointer == 0 {
            String::new()
        } else {
            let length = self.number(pointer)? as usize;
            if length > 32 {
                return Err(Error::Unavailable);
            }
            if length == 0 {
                String::new()
            } else if narrow != 0 {
                String::from_utf8(self.memory.read(pointer + 12, length)?)
                    .map_err(|_| Error::Unavailable)?
            } else {
                let bytes = self.memory.read(pointer + 12, length * 2)?;
                String::from_utf16(
                    &bytes
                        .chunks_exact(2)
                        .map(|s| u16::from_le_bytes([s[0], s[1]]))
                        .collect::<Vec<_>>(),
                )
                .map_err(|_| Error::Unavailable)?
            }
        };
        if self.memory.read(descriptor + 0x70, 16)? != twins {
            return Err(Error::Transition);
        }
        if !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::Unavailable);
        }
        Ok(value)
    }
    /// Optional artwork failure never invalidates otherwise usable lyrics/time.
    fn artwork(
        &mut self,
        item: u64,
        artwork: u64,
    ) -> Result<Option<crate::playback::NativeArtwork>, Error> {
        let Some((uri_base, uri_size)) = self.memory.uri_module() else {
            return Ok(None);
        };
        if artwork == 0 {
            return Ok(None);
        }
        self.typed(artwork, profile::ARTWORK)?;
        let uri = self.number(artwork + 0x38)?;
        if uri == 0 {
            return Ok(None);
        }
        let vtable = self.number(uri)?;
        if vtable < uri_base
            || vtable
                .checked_add(17 * 8)
                .is_none_or(|end| end > uri_base + uri_size)
            || self.number(vtable + 16 * 8)? != uri_base + profile::URI_RAW_GETTER
            || self.number(vtable + 6 * 8)? != uri_base + profile::URI_ABSOLUTE_GETTER
        {
            return Ok(None);
        }
        // Copy only a cached string; never call a getter to materialize one.
        let raw = self.number(uri + 0x78)?;
        let offset = if raw != 0 { 0x78 } else { 0x80 };
        let handle = if raw != 0 {
            raw
        } else {
            self.number(uri + offset)?
        };
        if handle == 0 {
            return Ok(None);
        }
        let text = self.hstring(handle, 512)?;
        let key = crate::playback::NativeArtwork::parse(&text);
        if self.number(item + 0xd0)? != artwork
            || self.number(artwork)? != self.base + profile::ARTWORK
            || self.number(artwork + 0x38)? != uri
            || self.number(uri)? != vtable
            || self.number(uri + offset)? != handle
        {
            return Ok(None);
        }
        Ok(key)
    }
    pub fn snapshot(&mut self) -> Result<Sample, Error> {
        if self.factory.is_none() {
            self.discover()?;
        }
        let factory = self.factory.unwrap();
        self.typed(factory, profile::FACTORY)?;
        let player = self.number(factory + 8)?;
        self.typed(player, profile::PLAYER)?;
        let item = self.number(player + 0x28)?;
        let state = self.number(player + 0xf8)?;
        if item == 0 {
            if self.number(factory + 8)? != player || self.number(player + 0x28)? != 0 {
                return Err(Error::Transition);
            }
            self.lyrics = None;
            return Ok(Sample::default());
        }
        self.typed(item, profile::ITEM)?;
        self.typed(state, profile::STATE)?;
        let fields = self.memory.read(item, 0x1f0)?;
        let queue = i64_at(&fields, 0x98);
        let descriptor = u64_at(&fields, 0xa0);
        self.typed(descriptor, profile::DESCRIPTOR)?;
        let flags = self.memory.read(state + 0x28, 3)?;
        if flags.iter().any(|b| *b > 1) {
            return Err(Error::Transition);
        }
        let position = i64_at(&fields, 0x158);
        let duration = i64_at(&fields, 0x160);
        if position < 0 || duration < 0 {
            return Err(Error::Transition);
        }
        let mut sample = Sample {
            item_present: true,
            adam_id: Some(self.adam_id(descriptor)?),
            play_queue_item_id: Some(queue.to_string()),
            title: self.hstring(u64_at(&fields, 0x110), 4096)?,
            position_100ns: position.to_string(),
            duration_100ns: duration.to_string(),
            playing: flags[1] != 0 || (flags[0] == 0 && flags[2] != 0),
            raw_ttml: None,
            artwork: None,
        };
        sample.artwork = self.artwork(item, u64_at(&fields, 0xd0)).ok().flatten();
        let lyrics = u64_at(&fields, 0x1e8);
        if lyrics != 0 {
            self.typed(lyrics, profile::LYRICS)?;
            let lyric_fields = self.memory.read(lyrics + 0x30, 16)?;
            let (status, source, handle) = (
                u32_at(&lyric_fields, 0),
                u32_at(&lyric_fields, 4),
                u64_at(&lyric_fields, 8),
            );
            let key = (item, queue, lyrics, status, source, handle);
            if status == 3 {
                if self.lyrics.as_ref().is_none_or(|(old, _)| *old != key) {
                    self.lyrics = Some((key, self.hstring(handle, 4 * 1024 * 1024)?));
                }
                sample.raw_ttml = self.lyrics.as_ref().map(|(_, raw)| raw.clone());
            }
            if self.memory.read(lyrics + 0x30, 16)? != lyric_fields {
                return Err(Error::Transition);
            }
        }
        for (address, kind) in [
            (factory, profile::FACTORY),
            (player, profile::PLAYER),
            (item, profile::ITEM),
            (state, profile::STATE),
            (descriptor, profile::DESCRIPTOR),
        ] {
            self.typed(address, kind)?;
        }
        if self.number(factory + 8)? != player
            || self.number(player + 0x28)? != item
            || self.number(player + 0xf8)? != state
            || self.memory.read(item + 0x98, 16)? != fields[0x98..0xa8]
            || self.number(item + 0x1e8)? != lyrics
            || self.memory.read(state + 0x28, 3)? != flags
            || self.number(item + 0x110)? != u64_at(&fields, 0x110)
            || Some(self.adam_id(descriptor)?) != sample.adam_id
        {
            return Err(Error::Transition);
        }
        // A replacement artwork object during the rest of this copy is a miss.
        if self.number(item + 0xd0)? != u64_at(&fields, 0xd0)
            || self.artwork(item, u64_at(&fields, 0xd0)).ok().flatten() != sample.artwork
        {
            sample.artwork = None;
        }
        Ok(sample)
    }
}

#[cfg(test)]
mod tests;
