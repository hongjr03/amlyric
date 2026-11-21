//! Minimal read-only PE32/PE32+ image parser shared by RTTI/getter decoding and WinMD metadata.

pub(super) struct Section {
    pub name: String,
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_pointer: u32,
    pub raw_size: u32,
}

impl Section {
    pub fn span(&self) -> u32 {
        self.virtual_size.max(self.raw_size)
    }

    pub fn contains(&self, rva: u32) -> bool {
        rva >= self.virtual_address && rva - self.virtual_address < self.span()
    }
}

pub(super) struct PeImage<'a> {
    bytes: &'a [u8],
    image_base: u64,
    data_directories_offset: usize,
    sections: Vec<Section>,
}

impl<'a> PeImage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let pe = u32_at(bytes, 0x3c)? as usize;
        if bytes.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let coff = pe.checked_add(4)?;
        let count = u16_at(bytes, coff + 2)? as usize;
        let optional_size = u16_at(bytes, coff + 16)? as usize;
        let optional = coff.checked_add(20)?;
        let (image_base, data_directories_offset) = match u16_at(bytes, optional)? {
            0x20b => (u64_at(bytes, optional + 24)?, optional + 112),
            0x10b => (u32_at(bytes, optional + 28)? as u64, optional + 96),
            _ => return None,
        };
        let table = optional.checked_add(optional_size)?;
        let mut sections = Vec::with_capacity(count.min(64));
        for index in 0..count.min(64) {
            let row = table.checked_add(index.checked_mul(40)?)?;
            let raw = bytes.get(row..row + 40)?;
            sections.push(Section {
                name: String::from_utf8_lossy(&raw[..8])
                    .trim_end_matches('\0')
                    .to_string(),
                virtual_size: u32_at(raw, 8)?,
                virtual_address: u32_at(raw, 12)?,
                raw_size: u32_at(raw, 16)?,
                raw_pointer: u32_at(raw, 20)?,
            });
        }
        Some(Self {
            bytes,
            image_base,
            data_directories_offset,
            sections,
        })
    }

    pub fn image_base(&self) -> u64 {
        self.image_base
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn section(&self, rva: u32) -> Option<&Section> {
        self.sections.iter().find(|s| s.contains(rva))
    }

    pub fn data_directory_rva(&self, index: usize) -> Option<u32> {
        u32_at(self.bytes, self.data_directories_offset + index * 8)
    }

    pub fn offset(&self, rva: u32) -> Option<usize> {
        let section = self.section(rva)?;
        let delta = rva.checked_sub(section.virtual_address)?;
        if delta >= section.raw_size {
            return None;
        }
        let offset = section.raw_pointer.checked_add(delta)? as usize;
        (offset < self.bytes.len()).then_some(offset)
    }

    pub fn slice(&self, rva: u32, length: usize) -> Option<&'a [u8]> {
        let offset = self.offset(rva)?;
        self.bytes.get(offset..offset.checked_add(length)?)
    }

    pub fn u32(&self, rva: u32) -> Option<u32> {
        u32_at(self.slice(rva, 4)?, 0)
    }

    pub fn u64(&self, rva: u32) -> Option<u64> {
        u64_at(self.slice(rva, 8)?, 0)
    }

    pub fn c_str(&self, rva: u32) -> Option<&'a str> {
        let offset = self.offset(rva)?;
        let tail = self.bytes.get(offset..)?;
        let end = tail.iter().position(|b| *b == 0)?;
        std::str::from_utf8(&tail[..end]).ok()
    }
}

pub(super) fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

pub(super) fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

pub(super) fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}
