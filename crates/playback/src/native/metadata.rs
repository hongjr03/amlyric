//! Minimal ECMA-335 reader for the client's shipped `AMP.Services.winmd`.
//!
//! Only what the layout derivation needs: the ordered method names of an
//! interface. WinRT places interface methods in declaration order after the six
//! `IInspectable` slots, so that order *is* the vtable slot order.
pub(super) struct Metadata<'a> {
    tables_bytes: &'a [u8],
    strings: &'a [u8],
    types: Table,
    methods: Table,
    type_name_at: usize,
    type_methods_at: usize,
    type_methods_size: usize,
    method_name_at: usize,
    index_size: usize,
}

#[derive(Clone, Copy, Default)]
struct Table {
    rows: u32,
    offset: usize,
    size: usize,
}

const TYPE_DEF: usize = 0x02;
const METHOD_DEF: usize = 0x06;

impl<'a> Metadata<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let sections = Sections::parse(bytes)?;
        let pe = u32_at(bytes, 0x3c)? as usize;
        let coff = pe.checked_add(4)?;
        let optional = coff.checked_add(20)?;
        let magic = u16_at(bytes, optional)?;
        let directories = optional + if magic == 0x20b { 112 } else { 96 };
        let cli_rva = u32_at(bytes, directories + 14 * 8)?;
        let cli = sections.offset(cli_rva)?;
        let metadata_rva = u32_at(bytes, cli + 8)?;
        let metadata = sections.offset(metadata_rva)?;
        if u32_at(bytes, metadata)? != 0x424a_5342 {
            return None;
        }
        let version_length = u32_at(bytes, metadata + 12)? as usize;
        let mut cursor = align4(metadata.checked_add(16)?.checked_add(version_length)?);
        let streams = u16_at(bytes, cursor + 2)? as usize;
        cursor = cursor.checked_add(4)?;
        let (mut strings, mut tables) = (None, None);
        for _ in 0..streams.min(16) {
            let offset = u32_at(bytes, cursor)? as usize;
            let size = u32_at(bytes, cursor + 4)? as usize;
            let start = cursor.checked_add(8)?;
            let end = start + bytes.get(start..)?.iter().position(|b| *b == 0)?;
            let name = std::str::from_utf8(bytes.get(start..end)?).ok()?;
            let base = metadata.checked_add(offset)?;
            let slice = bytes.get(base..base.checked_add(size)?)?;
            match name {
                "#Strings" => strings = Some(slice),
                "#~" | "#-" => tables = Some(slice),
                _ => {}
            }
            cursor = align4(end + 1);
        }
        let strings = strings?;
        let tables = tables?;
        let heap = *tables.get(6)?;
        let valid = u64_at(tables, 8)?;
        let mut rows = [0u32; 64];
        let mut cursor = 24;
        for (index, row) in rows.iter_mut().enumerate() {
            if valid & (1 << index) != 0 {
                *row = u32_at(tables, cursor)?;
                cursor += 4;
            }
        }
        let string = if heap & 1 != 0 { 4 } else { 2 };
        let guid = if heap & 2 != 0 { 4 } else { 2 };
        let blob = if heap & 4 != 0 { 4 } else { 2 };
        let rid = |table: usize| if rows[table] < 0x1_0000 { 2 } else { 4 };
        let coded = |bits: u32, list: &[usize]| {
            let max = list.iter().map(|table| rows[*table]).max().unwrap_or(0) as u64;
            if max < (1u64 << (16 - bits)) { 2 } else { 4 }
        };
        let resolution_scope = coded(2, &[0x00, 0x1a, 0x23, 0x01]);
        let type_def_or_ref = coded(2, &[0x02, 0x01, 0x1b]);
        let sizes = [
            2 + string + guid * 3,
            resolution_scope + string * 2,
            4 + string * 2 + type_def_or_ref + rid(0x04) + rid(METHOD_DEF),
            rid(0x04),
            2 + string + blob,
            rid(METHOD_DEF),
            4 + 2 + 2 + string + blob + rid(0x08),
        ];
        let mut offset = cursor;
        let mut table = [Table::default(); 7];
        for (index, size) in sizes.iter().enumerate() {
            table[index] = Table {
                rows: rows[index],
                offset,
                size: *size,
            };
            offset = offset.checked_add(rows[index] as usize * size)?;
        }
        Some(Self {
            tables_bytes: tables,
            strings,
            types: table[TYPE_DEF],
            methods: table[METHOD_DEF],
            type_name_at: 4,
            type_methods_at: 4 + string * 2 + type_def_or_ref + rid(0x04),
            type_methods_size: rid(METHOD_DEF),
            method_name_at: 8,
            index_size: string,
        })
    }

    /// Index of `method` in the declaration order of `interface`.
    pub fn method_index(&self, interface: &str, method: &str) -> Option<usize> {
        for row in 0..self.types.rows as usize {
            let base = self
                .types
                .offset
                .checked_add(row.checked_mul(self.types.size)?)?;
            if self.string(self.read(base + self.type_name_at)?)? != interface {
                continue;
            }
            let start =
                self.read_sized(base + self.type_methods_at, self.type_methods_size)? as usize;
            let next = self
                .types
                .offset
                .checked_add((row + 1).checked_mul(self.types.size)?)
                .and_then(|next| {
                    self.read_sized(next + self.type_methods_at, self.type_methods_size)
                })
                .map(|next| next as usize)
                .unwrap_or(self.methods.rows as usize + 1);
            if start == 0 || next <= start || next > self.methods.rows as usize + 1 {
                return None;
            }
            for (index, row) in (start..next).enumerate() {
                let base = self
                    .methods
                    .offset
                    .checked_add((row - 1).checked_mul(self.methods.size)?)?;
                if self.string(self.read(base + self.method_name_at)?)? == method {
                    return Some(index);
                }
            }
            return None;
        }
        None
    }

    fn read(&self, offset: usize) -> Option<u32> {
        self.read_sized(offset, self.index_size)
    }

    fn read_sized(&self, offset: usize, size: usize) -> Option<u32> {
        match size {
            2 => Some(u16::from_le_bytes(
                self.tables_bytes.get(offset..offset + 2)?.try_into().ok()?,
            ) as u32),
            _ => u32_at(self.tables_bytes, offset),
        }
    }

    fn string(&self, index: u32) -> Option<&'a str> {
        let tail = self.strings.get(index as usize..)?;
        let end = tail.iter().position(|b| *b == 0)?;
        std::str::from_utf8(&tail[..end]).ok()
    }
}

fn align4(value: usize) -> usize {
    (value + 3) & !3
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

/// RVA to file offset mapping for the image that carries the metadata.
struct Sections {
    sections: Vec<(u32, u32, u32, u32)>,
}

impl Sections {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let pe = u32_at(bytes, 0x3c)? as usize;
        if bytes.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let coff = pe.checked_add(4)?;
        let count = u16_at(bytes, coff + 2)? as usize;
        let optional_size = u16_at(bytes, coff + 16)? as usize;
        let table = coff.checked_add(20)?.checked_add(optional_size)?;
        let mut sections = Vec::with_capacity(count.min(64));
        for index in 0..count.min(64) {
            let row = table.checked_add(index.checked_mul(40)?)?;
            sections.push((
                u32_at(bytes, row + 12)?,
                u32_at(bytes, row + 8)?,
                u32_at(bytes, row + 20)?,
                u32_at(bytes, row + 16)?,
            ));
        }
        Some(Self { sections })
    }

    fn offset(&self, rva: u32) -> Option<usize> {
        for (address, size, raw, raw_size) in &self.sections {
            if rva >= *address && rva - *address < (*size).max(*raw_size) {
                let delta = rva.checked_sub(*address)?;
                if delta >= *raw_size {
                    return None;
                }
                return Some(raw.checked_add(delta)? as usize);
            }
        }
        None
    }
}
