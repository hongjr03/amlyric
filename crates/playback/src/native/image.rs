//! Reads the client's own on-disk image: PE sections, MSVC RTTI vtable names and
//! the property getters that reveal implementation field offsets.
//!
//! Nothing here is pinned per version. The interface name comes from metadata,
//! the vtable is located through RTTI, and every field offset is decoded from
//! the getter that returns it.
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

/// A loaded module image as found on disk.
pub(super) struct Image<'a> {
    bytes: &'a [u8],
    image_base: u64,
    sections: Vec<Section>,
}

struct Section {
    name: String,
    virtual_address: u32,
    virtual_size: u32,
    raw_pointer: u32,
    raw_size: u32,
}

impl Section {
    fn span(&self) -> u32 {
        self.virtual_size.max(self.raw_size)
    }
    fn contains(&self, rva: u32) -> bool {
        rva >= self.virtual_address && rva - self.virtual_address < self.span()
    }
}

/// A vtable found through RTTI, with its mangled type name.
pub(super) struct Vtable {
    pub rva: u32,
    pub name: String,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let pe = u32_at(bytes, 0x3c)? as usize;
        if bytes.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let coff = pe + 4;
        let count = u16_at(bytes, coff + 2)? as usize;
        let optional_size = u16_at(bytes, coff + 16)? as usize;
        let optional = coff + 20;
        let image_base = match u16_at(bytes, optional)? {
            0x20b => u64_at(bytes, optional + 24)?,
            0x10b => u32_at(bytes, optional + 28)? as u64,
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
            sections,
        })
    }

    fn section(&self, rva: u32) -> Option<&Section> {
        self.sections.iter().find(|s| s.contains(rva))
    }

    fn offset(&self, rva: u32) -> Option<usize> {
        let section = self.section(rva)?;
        let delta = rva.checked_sub(section.virtual_address)?;
        if delta >= section.raw_size {
            return None;
        }
        let offset = section.raw_pointer.checked_add(delta)? as usize;
        (offset < self.bytes.len()).then_some(offset)
    }

    fn slice(&self, rva: u32, length: usize) -> Option<&'a [u8]> {
        let offset = self.offset(rva)?;
        self.bytes.get(offset..offset.checked_add(length)?)
    }

    fn u32(&self, rva: u32) -> Option<u32> {
        u32_at(self.slice(rva, 4)?, 0)
    }

    fn u64(&self, rva: u32) -> Option<u64> {
        u64_at(self.slice(rva, 8)?, 0)
    }

    /// NUL-terminated ASCII at `rva`.
    fn text(&self, rva: u32) -> Option<&'a str> {
        let offset = self.offset(rva)?;
        let tail = self.bytes.get(offset..)?;
        let end = tail.iter().position(|b| *b == 0)?;
        std::str::from_utf8(&tail[..end]).ok()
    }

    /// Every vtable reachable through a complete object locator.
    pub fn vtables(&self) -> Vec<Vtable> {
        let mut found = Vec::new();
        for section in &self.sections {
            if !matches!(section.name.as_str(), ".rdata" | ".data") {
                continue;
            }
            let Some(bytes) = self.slice(section.virtual_address, section.raw_size as usize) else {
                continue;
            };
            let base = section.virtual_address;
            for index in 0..bytes.len().saturating_div(8) {
                let offset = index * 8;
                let Some(pointer) = u64_at(bytes, offset) else {
                    continue;
                };
                let Some(locator) = pointer.checked_sub(self.image_base) else {
                    continue;
                };
                let Ok(locator) = u32::try_from(locator) else {
                    continue;
                };
                if self.section(locator).is_none_or(|s| s.name != ".rdata")
                    || self.u32(locator) != Some(1)
                {
                    continue;
                }
                let Some(descriptor) = self.u32(locator + 12) else {
                    continue;
                };
                let Some(name) = self.text(descriptor.wrapping_add(16)) else {
                    continue;
                };
                let vtable = base.wrapping_add(offset as u32).wrapping_add(8);
                found.push(Vtable {
                    rva: vtable,
                    name: name.to_string(),
                });
            }
        }
        found
    }

    /// RVA of the function in `slot` of `vtable`.
    pub fn slot(&self, vtable: u32, slot: usize) -> Option<u32> {
        let offset = u32::try_from(slot).ok()?.checked_mul(8)?;
        let entry = self.u64(vtable.checked_add(offset)?)?;
        let rva = u32::try_from(entry.checked_sub(self.image_base)?).ok()?;
        self.section(rva).filter(|s| s.name == ".text")?;
        Some(rva)
    }

    /// Field offset of the property whose getter starts at `getter`.
    ///
    /// WinRT getters hand the interface pointer to the implementation, so the
    /// displacement they address is the field offset. A getter that first
    /// adjusts `rcx` forwards to a shared copier; the adjustment is added back.
    pub fn field_offset(&self, getter: u32) -> Option<usize> {
        let (adjust, callee) = self.adjusted_call(getter);
        let start = callee.unwrap_or(getter);
        let mut shift = if callee.is_some() { adjust } else { 0 };
        for instruction in self.decode(start, 48)? {
            if instruction.mnemonic() == Mnemonic::Ret {
                return None;
            }
            if let Some(displacement) = rcx_disp(&instruction)
                && displacement != 0
            {
                let field = shift.checked_add(displacement)?;
                return usize::try_from(field).ok();
            }
            if let Some(delta) = rcx_adjust(&instruction) {
                shift = shift.checked_add(delta)?;
                continue;
            }
            if instruction.mnemonic() == Mnemonic::Call {
                // The getter adjusted `this` and hands it to a copier.
                return if shift != 0 {
                    usize::try_from(shift).ok()
                } else {
                    None
                };
            }
        }
        None
    }

    /// Offsets of a getter that returns a string only when a state field equals
    /// three: `(state, string)`. Used for `ILyricsInfo.GetTTML`.
    pub fn state_gated_field(&self, getter: u32) -> Option<(usize, usize)> {
        let (adjust, callee) = self.adjusted_call(getter);
        let callee = callee?;
        let mut state = None;
        let mut text = None;
        for instruction in self.decode(callee, 48)? {
            if instruction.mnemonic() == Mnemonic::Cmp
                && instruction.op0_kind() == OpKind::Memory
                && is_immediate(instruction.op1_kind())
                && instruction.immediate(1) == 3
            {
                state = rcx_disp(&instruction)
                    .and_then(|d| d.checked_add(adjust))
                    .and_then(|d| usize::try_from(d).ok());
            }
            if instruction.mnemonic() == Mnemonic::Mov
                && instruction.op0_kind() == OpKind::Register
                && instruction.op0_register() == Register::RCX
                && let Some(displacement) = rcx_disp(&instruction)
            {
                text = displacement
                    .checked_add(adjust)
                    .and_then(|d| usize::try_from(d).ok());
            }
        }
        match (state, text) {
            (Some(state), Some(text)) if text > state => Some((state, text)),
            _ => None,
        }
    }

    /// The single vtable whose RTTI name is the `produce` implementation of
    /// `interface`, optionally restricted to one implementation class. More
    /// than one candidate is treated as unknown.
    pub fn lookup(tables: &[Vtable], class: Option<&str>, interface: &str) -> Option<u32> {
        let needle = format!("U{interface}@");
        let class = class.map(|class| format!("U{class}@implementation"));
        let mut hit = None;
        for vtable in tables {
            if !vtable.name.starts_with(".?AU?$produce@") || !vtable.name.contains(&needle) {
                continue;
            }
            if class
                .as_ref()
                .is_some_and(|class| !vtable.name.contains(class.as_str()))
            {
                continue;
            }
            match hit {
                None => hit = Some(vtable.rva),
                Some(existing) if existing == vtable.rva => {}
                Some(_) => return None,
            }
        }
        hit
    }

    fn decode(&self, rva: u32, limit: usize) -> Option<Vec<Instruction>> {
        let bytes = self.slice(rva, 192)?;
        let ip = self.image_base.wrapping_add(u64::from(rva));
        let mut decoder = Decoder::with_ip(64, bytes, ip, DecoderOptions::NONE);
        let mut out = Vec::with_capacity(limit);
        while decoder.can_decode() && out.len() < limit {
            out.push(decoder.decode());
        }
        Some(out)
    }

    /// An `lea rax, [rcx + adjust]` followed by a direct call: returns the
    /// adjustment and the callee's RVA.
    fn adjusted_call(&self, getter: u32) -> (i64, Option<u32>) {
        let Some(instructions) = self.decode(getter, 24) else {
            return (0, None);
        };
        let mut adjust = 0i64;
        for instruction in instructions {
            if let Some(delta) = rcx_lea(&instruction) {
                adjust = delta;
                continue;
            }
            // Only an adjusted `this` forwards to a shared copier; a getter that
            // addresses the field itself must be decoded in place.
            if instruction.mnemonic() == Mnemonic::Call
                && instruction.op0_kind() == OpKind::NearBranch64
                && adjust != 0
            {
                let target = instruction.near_branch64();
                let rva = target.checked_sub(self.image_base);
                return (adjust, rva.and_then(|rva| u32::try_from(rva).ok()));
            }
            if instruction.mnemonic() == Mnemonic::Ret {
                break;
            }
        }
        (0, None)
    }
}

fn is_immediate(kind: OpKind) -> bool {
    matches!(
        kind,
        OpKind::Immediate8
            | OpKind::Immediate8to16
            | OpKind::Immediate8to32
            | OpKind::Immediate8to64
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate32to64
            | OpKind::Immediate64
    )
}

fn displacement(instruction: &Instruction) -> i64 {
    let raw = instruction.memory_displacement64();
    match instruction.memory_displ_size() {
        1 => raw as u8 as i8 as i64,
        4 => raw as u32 as i32 as i64,
        _ => raw as i64,
    }
}

/// `[rcx + disp]` with no index register.
fn rcx_disp(instruction: &Instruction) -> Option<i64> {
    for index in 0..instruction.op_count() {
        if instruction.op_kind(index) == OpKind::Memory
            && instruction.memory_base() == Register::RCX
            && instruction.memory_index() == Register::None
        {
            return Some(displacement(instruction));
        }
    }
    None
}

/// `lea <reg>, [rcx + disp]`: the getter forwarding an adjusted `this`.
fn rcx_lea(instruction: &Instruction) -> Option<i64> {
    if instruction.mnemonic() != Mnemonic::Lea
        || instruction.op_count() != 2
        || instruction.op0_kind() != OpKind::Register
    {
        return None;
    }
    rcx_disp(instruction).filter(|displacement| *displacement != 0)
}

/// `add rcx, imm` or `lea rcx, [rcx + disp]`.
fn rcx_adjust(instruction: &Instruction) -> Option<i64> {
    if instruction.op_count() != 2
        || instruction.op0_kind() != OpKind::Register
        || instruction.op0_register() != Register::RCX
    {
        return None;
    }
    match instruction.mnemonic() {
        Mnemonic::Add if is_immediate(instruction.op1_kind()) => {
            Some(instruction.immediate(1) as i64)
        }
        Mnemonic::Lea
            if instruction.op1_kind() == OpKind::Memory
                && instruction.memory_base() == Register::RCX
                && instruction.memory_index() == Register::None =>
        {
            Some(displacement(instruction))
        }
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_pe_bytes() {
        assert!(Image::parse(b"not an image").is_none());
    }

    #[test]
    fn displacement_sign_extends() {
        // `lea rax, [rcx - 0x10]` encodes a negative disp8.
        let bytes = [0x48, 0x8d, 0x41, 0xf0];
        let mut decoder = Decoder::with_ip(64, &bytes, 0x1000, DecoderOptions::NONE);
        let instruction = decoder.decode();
        assert_eq!(rcx_disp(&instruction), Some(-0x10));
    }

    #[test]
    fn reads_add_adjustment() {
        // `add rcx, 0x110`
        let bytes = [0x48, 0x81, 0xc1, 0x10, 0x01, 0x00, 0x00];
        let mut decoder = Decoder::with_ip(64, &bytes, 0x1000, DecoderOptions::NONE);
        let instruction = decoder.decode();
        assert_eq!(rcx_adjust(&instruction), Some(0x110));
    }
}
