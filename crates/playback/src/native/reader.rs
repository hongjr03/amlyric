//! Copy a validated current-item snapshot; never invoke private media functions.
//!
//! Every vtable tag and field offset comes from [`Layout`], which is derived
//! from the client's own binaries. Two offsets are discovered from live objects
//! because the client exposes no getter for them: the content descriptor held by
//! the current item, and the two string fields of the system URI object.
use super::{Error, Sample, layout::Layout, process::Memory};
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
    layout: Layout,
    factory: Option<u64>,
    scan: Discovery,
    lyrics: Option<(LyricKey, String)>,
    descriptor: Option<usize>,
    uri: Option<(usize, usize)>,
}
impl<M: Memory> Reader<M> {
    pub fn new(memory: M, base: u64, layout: Layout) -> Self {
        Self {
            memory,
            base,
            layout,
            factory: None,
            scan: Discovery::default(),
            lyrics: None,
            descriptor: None,
            uri: None,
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
    fn typed(&mut self, address: u64, kind: u32) -> Result<(), Error> {
        if address == 0 || self.number(address)? != self.base + u64::from(kind) {
            return Err(Error::Transition);
        }
        Ok(())
    }
    fn discover(&mut self) -> Result<(), Error> {
        let needle = self.base + u64::from(self.layout.factory);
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
                            // Vtables and objects are pointer-aligned, so only
                            // aligned words are compared. A whole-word compare per
                            // step keeps the scan near memory bandwidth.
                            let first = ((8 - cursor % 8) % 8) as usize;
                            let body = &raw[first..];
                            for (index, word) in body.chunks_exact(8).enumerate() {
                                let Ok(word) = <[u8; 8]>::try_from(word) else {
                                    continue;
                                };
                                if u64::from_le_bytes(word) != needle {
                                    continue;
                                }
                                let candidate = cursor + first as u64 + index as u64 * 8;
                                if let Ok(player) = self.number(candidate + 8)
                                    && self.typed(player, self.layout.player).is_ok()
                                {
                                    self.scan.candidates.insert(candidate);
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
            if self.typed(candidate, self.layout.factory).is_ok()
                && let Ok(player) = self.number(candidate + 8)
                && self.typed(player, self.layout.player).is_ok()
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
        let at = descriptor + self.layout.descriptor_adam_id as u64;
        let twins = self.memory.read(at, 16)?;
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
        if self.memory.read(at, 16)? != twins {
            return Err(Error::Transition);
        }
        if !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::Unavailable);
        }
        Ok(value)
    }
    /// The item holds two descriptors: its own and its container's. The two
    /// getters in `IContentDescriptorDriven` differ by a fixed displacement, so
    /// the matching live pair identifies which field is the item's own.
    fn descriptor_offset(&mut self, fields: &[u8]) -> Result<usize, Error> {
        if let Some(offset) = self.descriptor {
            return Ok(offset);
        }
        let wanted = self.base + u64::from(self.layout.descriptor);
        let mut hits = Vec::new();
        for offset in (0x40..fields.len().saturating_sub(7)).step_by(8) {
            let pointer = u64_at(fields, offset);
            if pointer != 0 && self.number(pointer).ok() == Some(wanted) {
                hits.push(offset);
            }
        }
        let delta = self.layout.descriptor_delta;
        let mut own = None;
        for offset in &hits {
            if !hits.contains(&(offset + delta)) {
                continue;
            }
            if own.is_some() {
                return Err(Error::Unavailable);
            }
            own = Some(*offset);
        }
        let offset = own.ok_or(Error::Unavailable)?;
        self.descriptor = Some(offset);
        Ok(offset)
    }
    /// The artwork URI is one of two adjacent cached strings on the system URI
    /// object. No getter names the field, so it is found by content: the only
    /// string that parses as an artwork URI. The offsets are then reused.
    fn uri_handle(&mut self, uri: u64) -> Option<(usize, u64)> {
        if let Some((raw, absolute)) = self.uri {
            let first = self.number(uri + raw as u64).ok()?;
            if first != 0 {
                return Some((raw, first));
            }
            let second = self.number(uri + absolute as u64).ok()?;
            return (second != 0).then_some((absolute, second));
        }
        // The URI object must at least be a live COM object: its vtable and the
        // first entry of that vtable have to be readable.
        let vtable = self.number(uri).ok()?;
        self.number(vtable).ok()?;
        for offset in (0x20usize..0x200).step_by(8) {
            let Some(handle) = self.number(uri + offset as u64).ok().filter(|h| *h != 0) else {
                continue;
            };
            let Ok(text) = self.hstring(handle, 512) else {
                continue;
            };
            if crate::NativeArtwork::parse(&text).is_some() {
                self.uri = Some((offset, offset + 8));
                return Some((offset, handle));
            }
        }
        None
    }
    /// Optional artwork failure never invalidates otherwise usable lyrics/time.
    fn artwork(&mut self, item: u64, artwork: u64) -> Result<Option<crate::NativeArtwork>, Error> {
        if artwork == 0 {
            return Ok(None);
        }
        self.typed(artwork, self.layout.artwork)?;
        let uri = self.number(artwork + self.layout.artwork_uri as u64)?;
        if uri == 0 {
            return Ok(None);
        }
        // Copy only a cached string; never call a getter to materialize one.
        let Some((offset, handle)) = self.uri_handle(uri) else {
            return Ok(None);
        };
        let text = self.hstring(handle, 512)?;
        let key = crate::NativeArtwork::parse(&text);
        if self.number(item + self.layout.item_artwork as u64)? != artwork
            || self.number(artwork)? != self.base + u64::from(self.layout.artwork)
            || self.number(artwork + self.layout.artwork_uri as u64)? != uri
            || self.number(uri + offset as u64)? != handle
        {
            return Ok(None);
        }
        Ok(key)
    }
    pub fn snapshot(&mut self) -> Result<Sample, Error> {
        let layout = self.layout;
        if self.factory.is_none() {
            self.discover()?;
        }
        let factory = self.factory.unwrap();
        if self.typed(factory, layout.factory).is_err() {
            return Err(Error::FactoryLost);
        }
        let player = self.number(factory + layout.factory_current as u64)?;
        self.typed(player, layout.player)?;
        let item = self.number(player + layout.player_item as u64)?;
        let state = self.number(player + layout.player_state as u64)?;
        if item == 0 {
            if self.number(factory + layout.factory_current as u64)? != player
                || self.number(player + layout.player_item as u64)? != 0
            {
                return Err(Error::Transition);
            }
            self.lyrics = None;
            return Ok(Sample::default());
        }
        self.typed(item, layout.item)?;
        self.typed(state, layout.state)?;
        let span = [
            layout.item_queue,
            layout.item_title,
            layout.item_artist.unwrap_or(0),
            layout.item_album.unwrap_or(0),
            layout.item_subtitle.unwrap_or(0),
            layout.item_position,
            layout.item_duration,
            layout.item_lyrics,
            layout.item_artwork,
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
            + 8;
        let fields = self.memory.read(item, span)?;
        let queue = i64_at(&fields, layout.item_queue);
        let desc_offset = self.descriptor_offset(&fields)?;
        let descriptor = u64_at(&fields, desc_offset);
        self.typed(descriptor, layout.descriptor)?;
        let flags = self.memory.read(state + layout.state_flags as u64, 3)?;
        if flags.iter().any(|b| *b > 1) {
            return Err(Error::Transition);
        }
        let position = i64_at(&fields, layout.item_position);
        let duration = i64_at(&fields, layout.item_duration);
        if position < 0 || duration < 0 {
            return Err(Error::Transition);
        }
        let mut sample = Sample {
            item_present: true,
            adam_id: Some(self.adam_id(descriptor)?),
            play_queue_item_id: Some(queue.to_string()),
            title: self.hstring(u64_at(&fields, layout.item_title), 4096)?,
            artist: layout
                .item_artist
                .and_then(|off| self.hstring(u64_at(&fields, off), 4096).ok())
                .unwrap_or_default(),
            album: layout
                .item_album
                .and_then(|off| self.hstring(u64_at(&fields, off), 4096).ok())
                .unwrap_or_default(),
            position_100ns: position.to_string(),
            duration_100ns: duration.to_string(),
            playing: flags[1] != 0 || (flags[0] == 0 && flags[2] != 0),
            raw_ttml: None,
            artwork: None,
        };
        if sample.artist.is_empty()
            && sample.album.is_empty()
            && let Some(off) = layout.item_subtitle
            && let Ok(sub) = self.hstring(u64_at(&fields, off), 4096)
        {
            let trimmed = sub.trim();
            if let Some((artist, album)) = trimmed.split_once(" \u{2014} ") {
                sample.artist = artist.trim().to_string();
                sample.album = album.trim().to_string();
            } else if !trimmed.is_empty() {
                sample.artist = trimmed.to_string();
            }
        }
        let artwork = u64_at(&fields, layout.item_artwork);
        sample.artwork = self.artwork(item, artwork).ok().flatten();
        let lyrics = u64_at(&fields, layout.item_lyrics);
        if lyrics != 0 {
            self.typed(lyrics, layout.lyrics)?;
            let status = u32_at(
                &self.memory.read(lyrics + layout.lyrics_state as u64, 4)?,
                0,
            );
            let source = u32_at(
                &self.memory.read(lyrics + layout.lyrics_source as u64, 4)?,
                0,
            );
            let handle = self.number(lyrics + layout.lyrics_ttml as u64)?;
            let key = (item, queue, lyrics, status, source, handle);
            if status == 3 {
                if self.lyrics.as_ref().is_none_or(|(old, _)| *old != key) {
                    let raw = self.hstring(handle, 4 * 1024 * 1024)?;
                    if !raw.trim_start().starts_with('<') {
                        return Err(Error::Unavailable);
                    }
                    self.lyrics = Some((key, raw));
                }
                sample.raw_ttml = self.lyrics.as_ref().map(|(_, raw)| raw.clone());
            }
            if u32_at(
                &self.memory.read(lyrics + layout.lyrics_state as u64, 4)?,
                0,
            ) != status
                || self.number(lyrics + layout.lyrics_ttml as u64)? != handle
            {
                return Err(Error::Transition);
            }
        }
        if self.typed(factory, layout.factory).is_err() {
            return Err(Error::FactoryLost);
        }
        for (address, kind) in [
            (player, layout.player),
            (item, layout.item),
            (state, layout.state),
            (descriptor, layout.descriptor),
        ] {
            self.typed(address, kind)?;
        }
        if self.number(factory + layout.factory_current as u64)? != player
            || self.number(player + layout.player_item as u64)? != item
            || self.number(player + layout.player_state as u64)? != state
            || i64_at(&self.memory.read(item + layout.item_queue as u64, 8)?, 0) != queue
            || self.number(item + desc_offset as u64)? != descriptor
            || self.number(item + layout.item_lyrics as u64)? != lyrics
            || self.memory.read(state + layout.state_flags as u64, 3)? != flags
            || self.number(item + layout.item_title as u64)? != u64_at(&fields, layout.item_title)
            || Some(self.adam_id(descriptor)?) != sample.adam_id
        {
            return Err(Error::Transition);
        }
        // A replacement artwork object during the rest of this copy is a miss.
        if self.number(item + layout.item_artwork as u64)? != artwork
            || self.artwork(item, artwork).ok().flatten() != sample.artwork
        {
            sample.artwork = None;
        }
        Ok(sample)
    }
}

#[cfg(test)]
mod tests;
