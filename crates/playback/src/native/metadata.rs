//! Minimal ECMA-335 reader for the client's shipped `AMP.Services.winmd`.
//!
//! Only what the layout derivation needs: the ordered method names of an
//! interface. WinRT places interface methods in declaration order after the six
//! `IInspectable` slots, so that order *is* the vtable slot order.
use super::pe::{PeImage, u16_at, u32_at, u64_at};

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
        let pe = PeImage::parse(bytes)?;
        let cli_rva = pe.data_directory_rva(14)?;
        let cli = pe.offset(cli_rva)?;
        let metadata_rva = u32_at(bytes, cli + 8)?;
        let metadata = pe.offset(metadata_rva)?;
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
        let type_count = self.types.rows as usize;
        for row in 0..type_count {
            let base = self
                .types
                .offset
                .checked_add(row.checked_mul(self.types.size)?)?;
            if self.string(self.read(base + self.type_name_at)?)? != interface {
                continue;
            }
            let start =
                self.read_sized(base + self.type_methods_at, self.type_methods_size)? as usize;
            let next = if row + 1 < type_count {
                let next_base = self
                    .types
                    .offset
                    .checked_add((row + 1).checked_mul(self.types.size)?)?;
                self.read_sized(next_base + self.type_methods_at, self.type_methods_size)? as usize
            } else {
                self.methods.rows as usize + 1
            };
            if start == 0 || next <= start || next > self.methods.rows as usize + 1 {
                return None;
            }
            for (index, method_row) in (start..next).enumerate() {
                let method_base = self
                    .methods
                    .offset
                    .checked_add((method_row - 1).checked_mul(self.methods.size)?)?;
                if self.string(self.read(method_base + self.method_name_at)?)? == method {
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
            2 => Some(u16_at(self.tables_bytes, offset)? as u32),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_index_on_final_typedef_row_uses_method_table_end_not_next_table() {
        // Synthetic minimal metadata directly constructed in-memory to exercise
        // `row + 1 == self.types.rows`.
        let mut strings = vec![0u8];
        let mut add_str = |s: &str| -> u16 {
            let idx = strings.len() as u16;
            strings.extend_from_slice(s.as_bytes());
            strings.push(0);
            idx
        };
        let iface_name = add_str("ILast");
        let m1_name = add_str("First");
        let m2_name = add_str("Second");

        // TypeDef has 1 row (14 bytes when all heaps/rids are 2-byte);
        // Field table (0x04) sits right after TypeDef and starts with bogus 0x0001
        // that must NEVER be read as the next TypeDef's MethodList.
        let mut tables = vec![0u8; 24];
        let valid: u64 = (1 << TYPE_DEF) | (1 << 0x04) | (1 << METHOD_DEF);
        tables[8..16].copy_from_slice(&valid.to_le_bytes());
        tables.extend_from_slice(&1u32.to_le_bytes()); // TypeDef rows = 1
        tables.extend_from_slice(&1u32.to_le_bytes()); // Field rows = 1
        tables.extend_from_slice(&2u32.to_le_bytes()); // MethodDef rows = 2

        // TypeDef row 0 (14 bytes): flags(4), name(2), ns(2), extends(2), field_list(2), method_list(2)
        tables.extend_from_slice(&0u32.to_le_bytes());
        tables.extend_from_slice(&iface_name.to_le_bytes());
        tables.extend_from_slice(&0u16.to_le_bytes());
        tables.extend_from_slice(&0u16.to_le_bytes());
        tables.extend_from_slice(&1u16.to_le_bytes());
        tables.extend_from_slice(&1u16.to_le_bytes()); // MethodList = 1

        // Field row 0 (6 bytes): would collide with offset 12..14 if TypeDef overflowed.
        tables.extend_from_slice(&[0x01; 6]);

        // MethodDef rows 0..1 (14 bytes each): rva(4), impl(2), flags(2), name(2), sig(2), param(2)
        for name in [m1_name, m2_name] {
            tables.extend_from_slice(&0u32.to_le_bytes());
            tables.extend_from_slice(&0u16.to_le_bytes());
            tables.extend_from_slice(&0u16.to_le_bytes());
            tables.extend_from_slice(&name.to_le_bytes());
            tables.extend_from_slice(&0u16.to_le_bytes());
            tables.extend_from_slice(&1u16.to_le_bytes());
        }

        let meta = Metadata {
            tables_bytes: &tables,
            strings: &strings,
            types: Table {
                rows: 1,
                offset: 36,
                size: 14,
            },
            methods: Table {
                rows: 2,
                offset: 36 + 14 + 6,
                size: 14,
            },
            type_name_at: 4,
            type_methods_at: 12,
            type_methods_size: 2,
            method_name_at: 8,
            index_size: 2,
        };
        assert_eq!(meta.method_index("ILast", "First"), Some(0));
        assert_eq!(meta.method_index("ILast", "Second"), Some(1));
    }
}
