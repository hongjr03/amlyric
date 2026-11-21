//! Reads the client's own on-disk image: MSVC RTTI vtable names and the
//! property getters that reveal implementation field offsets.
use super::pe::{PeImage, u32_at};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

/// A loaded module image as found on disk.
pub(super) struct Image<'a>(PeImage<'a>);

/// A vtable found through RTTI, with its mangled type name.
pub(super) struct Vtable {
    pub rva: u32,
    pub name: String,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        PeImage::parse(bytes).map(Self)
    }

    /// Every vtable reachable through a complete object locator.
    pub fn vtables(&self) -> Vec<Vtable> {
        let mut found = Vec::new();
        for section in self.0.sections() {
            if !matches!(section.name.as_str(), ".rdata" | ".data") {
                continue;
            }
            let Some(bytes) = self
                .0
                .slice(section.virtual_address, section.raw_size as usize)
            else {
                continue;
            };
            let base = section.virtual_address;
            for index in 0..bytes.len().saturating_div(8) {
                let offset = index * 8;
                let Some(raw_ptr) = super::pe::u64_at(bytes, offset) else {
                    continue;
                };
                let Some(locator) = raw_ptr.checked_sub(self.0.image_base()) else {
                    continue;
                };
                let Ok(locator) = u32::try_from(locator) else {
                    continue;
                };
                if self.0.section(locator).is_none_or(|s| s.name != ".rdata")
                    || self.0.u32(locator) != Some(1)
                {
                    continue;
                }
                let Some(descriptor) = self.0.u32(locator + 12) else {
                    continue;
                };
                let Some(name) = self.0.c_str(descriptor.wrapping_add(16)) else {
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
        let entry = self.0.u64(vtable.checked_add(offset)?)?;
        let rva = u32::try_from(entry.checked_sub(self.0.image_base())?).ok()?;
        self.0.section(rva).filter(|s| s.name == ".text")?;
        Some(rva)
    }

    /// Field offset of the property whose getter starts at `getter`.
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
                return if shift != 0 {
                    usize::try_from(shift).ok()
                } else {
                    None
                };
            }
        }
        None
    }

    /// Offsets of a getter that returns a string only when a state field equals three.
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

    /// The single vtable whose RTTI name is the `produce` implementation of `interface`.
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
        let bytes = self.0.slice(rva, 192)?;
        let ip = self.0.image_base().wrapping_add(u64::from(rva));
        let mut decoder = Decoder::with_ip(64, bytes, ip, DecoderOptions::NONE);
        let mut out = Vec::with_capacity(limit);
        while decoder.can_decode() && out.len() < limit {
            out.push(decoder.decode());
        }
        Some(out)
    }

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
            if instruction.mnemonic() == Mnemonic::Call
                && instruction.op0_kind() == OpKind::NearBranch64
                && adjust != 0
            {
                let target = instruction.near_branch64();
                let rva = target.checked_sub(self.0.image_base());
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

fn rcx_lea(instruction: &Instruction) -> Option<i64> {
    if instruction.mnemonic() != Mnemonic::Lea
        || instruction.op_count() != 2
        || instruction.op0_kind() != OpKind::Register
    {
        return None;
    }
    rcx_disp(instruction).filter(|displacement| *displacement != 0)
}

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

// Re-use `u32_at` to avoid unused import warning if needed, or drop import:
const _: fn(&[u8], usize) -> Option<u32> = u32_at;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_pe_and_decodes_displacement_and_adjust() {
        assert!(Image::parse(b"not an image").is_none());
        let lea = [0x48, 0x8d, 0x41, 0xf0]; // `lea rax, [rcx - 0x10]`
        let inst = Decoder::with_ip(64, &lea, 0x1000, DecoderOptions::NONE).decode();
        assert_eq!(rcx_disp(&inst), Some(-0x10));
        let add = [0x48, 0x81, 0xc1, 0x10, 0x01, 0x00, 0x00]; // `add rcx, 0x110`
        let inst = Decoder::with_ip(64, &add, 0x1000, DecoderOptions::NONE).decode();
        assert_eq!(rcx_adjust(&inst), Some(0x110));
    }
}
