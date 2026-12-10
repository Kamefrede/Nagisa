//! The eboot's `ET_SCE_RELEXEC` ELF: grow the text segment, redirect calls, overwrite bytes.
//! `reloc.rs` repoints references.
//!
//! Every SCE relocation names a segment and an offset inside it, never a `p_vaddr`, and the
//! `module_info` sits in text at an offset `e_entry` gives. So moving the data segment to a later
//! page needs only its program header changed. The method is proven in `Vita3K` by the code
//! injection spike (`docs/technical.md#growing-the-elf`).

use crate::bytes::{u16_at, u32_at};

const ELF_MAGIC: &[u8; 4] = b"\x7fELF";
const ET_SCE_RELEXEC: u16 = 0xFE04;
const PT_LOAD: u32 = 1;
const PF_X: u32 = 1;
const ELF_HEADER_LEN: usize = 0x34;
const PROGRAM_HEADER_LEN: usize = 0x20;
/// Where `module_nid` sits in `sce_module_info_raw` (vita-toolchain `sce-elf.h`).
pub const MODULE_NID_OFFSET: usize = 0x34;
/// The loader reads segments at any 16-byte file offset. The retail eboot uses this alignment.
const FILE_ALIGN: usize = 0x10;
/// Appended code starts 16-byte aligned, like a function the linker places.
const CODE_ALIGN: u32 = 0x10;
const PAGE: u32 = 0x1000;
/// A Thumb BL or BLX reaches ±16 MiB.
const BRANCH_RANGE: i64 = 1 << 24;

#[derive(Debug, thiserror::Error)]
pub enum ElfError {
    #[error("not a 32-bit little-endian ET_SCE_RELEXEC ELF")]
    NotRelexec,
    #[error("the ELF is truncated or its program headers point outside it")]
    Truncated,
    #[error("the ELF has section headers, which the editor does not lay out")]
    SectionHeaders,
    #[error("the ELF has no executable PT_LOAD segment")]
    NoText,
    #[error("e_entry points outside its segment, so the module_info is missing")]
    ModuleInfo,
}

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("the text segment has {0:#x} bytes of BSS, so code cannot be appended")]
    TextBss(u32),
    #[error("the code is too large for a 32-bit address space")]
    TooLarge,
    #[error("the ELF has no loadable segment above text to hold BSS")]
    NoData,
    #[error("{address:#x}..{end:#x} is not file-backed bytes of one loadable segment")]
    OutOfRange { address: u32, end: u64 },
    #[error("{site:#x} is not a Thumb BL or BLX")]
    NotACall { site: u32 },
    #[error("the call at {site:#x} goes to {found:#x}, not {expected:#x}")]
    UnexpectedTarget {
        site: u32,
        found: u32,
        expected: u32,
    },
    #[error("{target:#x} is out of Thumb BL range from {site:#x}")]
    OutOfBranchRange { site: u32, target: u32 },
    #[error("the relocated site {site:#x} does not hold the value its relocation gives")]
    Relocation { site: u32 },
    #[error("relocation entry {entry:#x} has a format or segment this editor does not handle")]
    RelocationEntry { entry: usize },
    #[error("{site:#x} holds other code than the detour expects to replace")]
    UnexpectedCode { site: u32 },
}

/// A parsed eboot ELF. [`Elf::to_bytes`] lays the file out again with every segment in its
/// original file order at 16-byte alignment, which reproduces the retail file exactly.
#[derive(Debug, Clone)]
pub struct Elf {
    /// The ELF header, program headers and padding before the first segment.
    pub(crate) header: Vec<u8>,
    pub(crate) segments: Vec<Segment>,
    /// Segment indices sorted by file offset.
    file_order: Vec<usize>,
    pub(crate) text: usize,
}

#[derive(Debug, Clone)]
pub struct Segment {
    pub header: ProgramHeader,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub struct ProgramHeader {
    pub kind: u32,
    pub offset: u32,
    pub vaddr: u32,
    pub paddr: u32,
    pub file_size: u32,
    pub mem_size: u32,
    pub flags: u32,
    pub align: u32,
}

impl ProgramHeader {
    fn parse(bytes: &[u8]) -> Self {
        Self {
            kind: u32_at(bytes, 0),
            offset: u32_at(bytes, 4),
            vaddr: u32_at(bytes, 8),
            paddr: u32_at(bytes, 0x0c),
            file_size: u32_at(bytes, 0x10),
            mem_size: u32_at(bytes, 0x14),
            flags: u32_at(bytes, 0x18),
            align: u32_at(bytes, 0x1c),
        }
    }

    pub fn to_bytes(self) -> [u8; PROGRAM_HEADER_LEN] {
        let fields = [
            self.kind,
            self.offset,
            self.vaddr,
            self.paddr,
            self.file_size,
            self.mem_size,
            self.flags,
            self.align,
        ];
        let mut bytes = [0; PROGRAM_HEADER_LEN];
        for (chunk, field) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
            chunk.copy_from_slice(&field.to_le_bytes());
        }
        bytes
    }

    const fn is_load(&self) -> bool {
        self.kind == PT_LOAD
    }

    pub(crate) fn file_range(&self, address: u32, len: usize) -> Option<std::ops::Range<usize>> {
        let start = address.checked_sub(self.vaddr)? as usize;
        let end = start.checked_add(len)?;
        (self.is_load() && end <= self.file_size as usize).then_some(start..end)
    }
}

impl Elf {
    /// Parses the ELF header and program headers and copies out each segment.
    ///
    /// # Errors
    ///
    /// Fails when the file is not an `ET_SCE_RELEXEC` ELF, has section headers, has no text
    /// segment, or its program headers or `module_info` point outside it.
    pub fn parse(bytes: &[u8]) -> Result<Self, ElfError> {
        if bytes.len() < ELF_HEADER_LEN
            || &bytes[..4] != ELF_MAGIC
            || bytes[4] != 1
            || bytes[5] != 1
            || u16_at(bytes, 0x10) != ET_SCE_RELEXEC
            || usize::from(u16_at(bytes, 0x2a)) != PROGRAM_HEADER_LEN
        {
            return Err(ElfError::NotRelexec);
        }
        if u16_at(bytes, 0x30) != 0 {
            return Err(ElfError::SectionHeaders);
        }
        let phoff = u32_at(bytes, 0x1c) as usize;
        let phnum = usize::from(u16_at(bytes, 0x2c));
        let headers = bytes
            .get(phoff..phoff + phnum * PROGRAM_HEADER_LEN)
            .ok_or(ElfError::Truncated)?;
        let mut segments = Vec::with_capacity(phnum);
        for header in headers.as_chunks::<PROGRAM_HEADER_LEN>().0 {
            let header = ProgramHeader::parse(header);
            let start = header.offset as usize;
            let data = bytes
                .get(start..start + header.file_size as usize)
                .ok_or(ElfError::Truncated)?;
            segments.push(Segment {
                header,
                data: data.to_vec(),
            });
        }
        let mut file_order: Vec<usize> = (0..phnum).collect();
        file_order.sort_by_key(|&index| segments[index].header.offset);
        let first_offset = file_order
            .first()
            .map_or(bytes.len(), |&index| segments[index].header.offset as usize);
        if first_offset < phoff + phnum * PROGRAM_HEADER_LEN {
            return Err(ElfError::Truncated);
        }
        let text = segments
            .iter()
            .position(|segment| segment.header.is_load() && segment.header.flags & PF_X != 0)
            .ok_or(ElfError::NoText)?;

        let elf = Self {
            header: bytes[..first_offset].to_vec(),
            segments,
            file_order,
            text,
        };
        elf.module_info_offset()
            .filter(|&(segment, offset)| {
                offset + MODULE_NID_OFFSET + 4 <= elf.segments[segment].data.len()
            })
            .ok_or(ElfError::ModuleInfo)?;
        Ok(elf)
    }

    /// The segment index and offset of `module_info`, which `e_entry` encodes for RELEXEC files.
    pub(crate) fn module_info_offset(&self) -> Option<(usize, usize)> {
        let entry = u32_at(&self.header, 0x18);
        let segment = (entry >> 30) as usize;
        self.segments.get(segment)?;
        Some((segment, (entry & 0x3fff_ffff) as usize))
    }

    /// Writes the ELF with every segment in its original file order, each at the next 16-byte
    /// offset.
    ///
    /// # Panics
    ///
    /// When the laid-out file outgrows the 4 GiB a 32-bit ELF can address.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut headers: Vec<ProgramHeader> =
            self.segments.iter().map(|segment| segment.header).collect();
        let mut out = self.header.clone();
        for &index in &self.file_order {
            out.resize(out.len().next_multiple_of(FILE_ALIGN), 0);
            headers[index].offset =
                u32::try_from(out.len()).expect("a 32-bit ELF stays under 4 GiB");
            out.extend_from_slice(&self.segments[index].data);
        }
        let phoff = u32_at(&self.header, 0x1c) as usize;
        for (index, header) in headers.iter().enumerate() {
            let start = phoff + index * PROGRAM_HEADER_LEN;
            out[start..start + PROGRAM_HEADER_LEN].copy_from_slice(&header.to_bytes());
        }
        out
    }

    /// Appends `code` to the end of the text segment at the next 16-byte address and returns
    /// that address. Every loadable segment above text moves up by whole pages when text would
    /// overlap it, so their page offsets and relative distances stay the same.
    ///
    /// # Errors
    ///
    /// Fails when text has BSS (its memory size exceeds its file size) or the code does not fit
    /// in 32 bits.
    pub fn append_to_text(&mut self, code: &[u8]) -> Result<u32, EditError> {
        let text = self.segments[self.text].header;
        if text.mem_size != text.file_size {
            return Err(EditError::TextBss(text.mem_size - text.file_size));
        }
        let code_len = u32::try_from(code.len()).map_err(|_| EditError::TooLarge)?;
        let address = text
            .vaddr
            .checked_add(text.file_size)
            .and_then(|end| end.checked_next_multiple_of(CODE_ALIGN))
            .ok_or(EditError::TooLarge)?;
        let end = address.checked_add(code_len).ok_or(EditError::TooLarge)?;

        let above_text = |header: &ProgramHeader| header.is_load() && header.vaddr > text.vaddr;
        let lowest_above = self
            .segments
            .iter()
            .map(|segment| segment.header)
            .filter(above_text)
            .map(|header| header.vaddr)
            .min();
        let shift = lowest_above
            .filter(|&lowest| lowest < end)
            .map_or(0, |lowest| (end - lowest).next_multiple_of(PAGE));
        let highest_end = self
            .segments
            .iter()
            .map(|segment| segment.header)
            .filter(above_text)
            .map(|header| u64::from(header.vaddr) + u64::from(header.mem_size))
            .max()
            .unwrap_or(0);
        if highest_end + u64::from(shift) > u64::from(u32::MAX) {
            return Err(EditError::TooLarge);
        }

        for segment in &mut self.segments {
            if above_text(&segment.header) {
                segment.header.vaddr += shift;
            }
        }
        let text = &mut self.segments[self.text];
        text.data.resize((address - text.header.vaddr) as usize, 0);
        text.data.extend_from_slice(code);
        text.header.file_size = end - text.header.vaddr;
        text.header.mem_size = text.header.file_size;
        Ok(address)
    }

    /// Grows the BSS of the highest loadable segment by `len` zeroed bytes at the next 16-byte
    /// boundary, and returns where they start as an offset into that segment. Nothing lies above
    /// that segment, so its growth moves nothing.
    ///
    /// # Errors
    ///
    /// Fails when no loadable segment lies above text, or the segment would leave the 32-bit
    /// address space.
    pub fn append_bss(&mut self, len: u32) -> Result<u32, EditError> {
        let text = self.segments[self.text].header.vaddr;
        let data = self
            .segments
            .iter_mut()
            .filter(|segment| segment.header.is_load() && segment.header.vaddr > text)
            .max_by_key(|segment| segment.header.vaddr)
            .ok_or(EditError::NoData)?;
        let start = data
            .header
            .mem_size
            .checked_next_multiple_of(CODE_ALIGN)
            .ok_or(EditError::TooLarge)?;
        let mem_size = start.checked_add(len).ok_or(EditError::TooLarge)?;
        data.header
            .vaddr
            .checked_add(mem_size)
            .ok_or(EditError::TooLarge)?;
        data.header.mem_size = mem_size;
        Ok(start)
    }

    /// Rewrites the Thumb BL or BLX at `site` that calls `expected` into a Thumb BL to `target`.
    /// Addresses are load addresses without the Thumb bit. `target` must be Thumb code.
    ///
    /// # Errors
    ///
    /// Fails when `site` is not a BL or BLX to `expected`, or `target` is out of BL range.
    pub fn redirect_call(
        &mut self,
        site: u32,
        expected: u32,
        target: u32,
    ) -> Result<(), EditError> {
        let (segment, range) = self.file_range(site, 4)?;
        let bytes = &mut self.segments[segment].data[range];
        let found = decode_call(site, bytes).ok_or(EditError::NotACall { site })?;
        if found != expected {
            return Err(EditError::UnexpectedTarget {
                site,
                found,
                expected,
            });
        }
        let instruction = encode_branch(site, target, CALL)
            .ok_or(EditError::OutOfBranchRange { site, target })?;
        bytes.copy_from_slice(&instruction);
        Ok(())
    }

    /// Replaces the 4-byte Thumb instruction `original` at `site` with a B.W to `target`, so
    /// the code there runs `target` instead. `target` must run `original` itself before it
    /// continues at `site + 4`.
    ///
    /// # Errors
    ///
    /// Fails when `site` holds other bytes than `original`, or `target` is out of branch range.
    pub fn detour(&mut self, site: u32, original: [u8; 4], target: u32) -> Result<(), EditError> {
        let (segment, range) = self.file_range(site, 4)?;
        let bytes = &mut self.segments[segment].data[range];
        if *bytes != original {
            return Err(EditError::UnexpectedCode { site });
        }
        let instruction = encode_branch(site, target, JUMP)
            .ok_or(EditError::OutOfBranchRange { site, target })?;
        bytes.copy_from_slice(&instruction);
        Ok(())
    }

    /// The loaded bytes at `address`.
    ///
    /// # Errors
    ///
    /// Fails when the range is not inside the file-backed part of one loadable segment.
    pub fn read(&self, address: u32, len: usize) -> Result<&[u8], EditError> {
        let (segment, range) = self.file_range(address, len)?;
        Ok(&self.segments[segment].data[range])
    }

    /// Overwrites the loaded bytes at `address`, such as a string in read-only data.
    ///
    /// # Errors
    ///
    /// Fails when the range is not inside the file-backed part of one loadable segment.
    pub fn write(&mut self, address: u32, bytes: &[u8]) -> Result<(), EditError> {
        let (segment, range) = self.file_range(address, bytes.len())?;
        self.segments[segment].data[range].copy_from_slice(bytes);
        Ok(())
    }

    pub(crate) fn file_range(
        &self,
        address: u32,
        len: usize,
    ) -> Result<(usize, std::ops::Range<usize>), EditError> {
        self.segments
            .iter()
            .enumerate()
            .find_map(|(index, segment)| Some((index, segment.header.file_range(address, len)?)))
            .ok_or_else(|| EditError::OutOfRange {
                address,
                end: u64::from(address) + len as u64,
            })
    }
}

/// The target of a Thumb BL (to Thumb) or BLX (to ARM) at `site`, or `None` for other
/// instructions.
fn decode_call(site: u32, instruction: &[u8]) -> Option<u32> {
    let high = u32::from(u16_at(instruction, 0));
    let low = u32::from(u16_at(instruction, 2));
    if high & 0xF800 != 0xF000 || low & 0xC000 != 0xC000 {
        return None;
    }
    let sign = (high >> 10) & 1;
    let i1 = !(((low >> 13) & 1) ^ sign) & 1;
    let i2 = !(((low >> 11) & 1) ^ sign) & 1;
    let offset =
        (sign << 24) | (i1 << 23) | (i2 << 22) | ((high & 0x3FF) << 12) | ((low & 0x7FF) << 1);
    // Sign-extend the 25-bit offset.
    let offset = ((offset << 7).cast_signed() >> 7).cast_unsigned();
    let is_bl = low & 0x1000 != 0;
    let pc = site.wrapping_add(4);
    let base = if is_bl { pc } else { pc & !3 };
    Some(base.wrapping_add(offset))
}

/// The second half-word's fixed bits of a Thumb BL and of a Thumb B.W.
const CALL: u32 = 0xD000;
const JUMP: u32 = 0x9000;

fn encode_branch(site: u32, target: u32, kind: u32) -> Option<[u8; 4]> {
    let offset = i64::from(target) - (i64::from(site) + 4);
    if !(-BRANCH_RANGE..BRANCH_RANGE).contains(&offset) || offset % 2 != 0 {
        return None;
    }
    let offset = u32::try_from(offset & 0x1FF_FFFF).ok()?;
    let sign = (offset >> 24) & 1;
    let j1 = !(((offset >> 23) & 1) ^ sign) & 1;
    let j2 = !(((offset >> 22) & 1) ^ sign) & 1;
    let high = 0xF000 | (sign << 10) | ((offset >> 12) & 0x3FF);
    let low = kind | (j1 << 13) | (j2 << 11) | ((offset >> 1) & 0x7FF);
    let mut instruction = [0; 4];
    instruction[..2].copy_from_slice(&u16::try_from(high).ok()?.to_le_bytes());
    instruction[2..].copy_from_slice(&u16::try_from(low).ok()?.to_le_bytes());
    Some(instruction)
}

#[cfg(test)]
mod tests {
    use super::{CALL, EditError, Elf, JUMP, decode_call, encode_branch};

    fn encode_bl(site: u32, target: u32) -> Option<[u8; 4]> {
        encode_branch(site, target, CALL)
    }

    const TEXT: u32 = 0x8100_0000;
    const DATA: u32 = 0x8100_1000;

    /// An ELF shaped like the retail eboot: text with `module_info` at 0, a page-aligned data
    /// segment with BSS right after text, and a relocation segment.
    fn tiny_elf() -> Vec<u8> {
        let mut elf = vec![0; 0x34];
        elf[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        elf[0x10..0x12].copy_from_slice(&0xFE04u16.to_le_bytes());
        elf[0x1c..0x20].copy_from_slice(&0x34u32.to_le_bytes());
        elf[0x2a..0x2c].copy_from_slice(&0x20u16.to_le_bytes());
        elf[0x2c..0x2e].copy_from_slice(&3u16.to_le_bytes());
        let segments: [(u32, u32, u32, u32, u32); 3] = [
            (1, TEXT, 0xff4, 0xff4, 5),
            (1, DATA, 0x10, 0x100, 6),
            (0x6000_0000, 0, 0x8, 0, 0),
        ];
        let mut offset = 0xa0;
        for (kind, vaddr, file_size, mem_size, flags) in segments {
            for field in [kind, offset, vaddr, 0, file_size, mem_size, flags, 0x10] {
                elf.extend_from_slice(&field.to_le_bytes());
            }
            offset = (offset + file_size).next_multiple_of(0x10);
        }
        elf.resize(0xa0, 0);
        elf.extend((0..0xff4u32).flat_map(u32::to_le_bytes).take(0xff4));
        elf.resize(0xa0 + 0x1000, 0);
        elf.extend([0xDA; 0x10]);
        elf.extend([0xEE; 8]);
        elf
    }

    #[test]
    fn appending_code_moves_data_by_whole_pages() {
        let original = tiny_elf();
        let mut elf = Elf::parse(&original).expect("parses");
        assert!(elf.to_bytes() == original);

        assert_eq!(
            elf.append_to_text(&[0xC0; 0x20]).expect("appends"),
            TEXT + 0x1000
        );
        elf.write(TEXT + 0x10, b"patched").expect("writes text");
        assert_eq!(elf.read(TEXT + 0x10, 7).expect("reads text"), b"patched");
        elf.write(DATA + 0x1000, &[0xAB])
            .expect("writes moved data");
        assert!(matches!(
            elf.write(DATA + 0x40, &[0]),
            Err(EditError::OutOfRange { .. })
        ));
        assert!(matches!(
            elf.write(DATA + 0x1000 + 0x10, &[0]),
            Err(EditError::OutOfRange { .. })
        ));

        let grown = Elf::parse(&elf.to_bytes()).expect("parses");
        let headers: Vec<_> = grown
            .segments
            .iter()
            .map(|segment| segment.header)
            .collect();
        assert_eq!(
            (headers[0].file_size, headers[0].mem_size),
            (0x1020, 0x1020)
        );
        assert_eq!(headers[1].vaddr, DATA + 0x1000);
        assert_eq!((headers[1].file_size, headers[1].mem_size), (0x10, 0x100));
        assert_eq!(headers[2].offset, headers[1].offset + 0x10);
        let text = &grown.segments[0].data;
        assert_eq!(&text[0x10..0x17], b"patched");
        assert_eq!(&text[0xff4..0x1000], &[0; 12]);
        assert_eq!(&text[0x1000..], &[0xC0; 0x20]);
        assert_eq!(grown.segments[1].data[0], 0xAB);
        assert_eq!(grown.segments[2].data, [0xEE; 8]);
    }

    #[test]
    fn bss_grows_at_the_end_of_data() {
        let mut elf = Elf::parse(&tiny_elf()).expect("parses");
        elf.append_to_text(&[0xC0; 0x20]).expect("appends");
        assert_eq!(elf.append_bss(0x24).expect("grows"), 0x100);
        let grown = Elf::parse(&elf.to_bytes()).expect("parses");
        let data = grown.segments[1].header;
        assert_eq!(
            (data.vaddr, data.file_size, data.mem_size),
            (DATA + 0x1000, 0x10, 0x124)
        );
    }

    #[test]
    fn bl_round_trips_both_directions() {
        for (site, target) in [
            (0x8100_ba72, 0x810c_7000),
            (0x810c_7000, 0x8103_a25a),
            (0x8100_0000, 0x8100_0000 + (1 << 24) - 2),
            (0x8100_0000 + (1 << 24), 0x8100_0004),
        ] {
            let instruction = encode_bl(site, target).expect("in range");
            assert_eq!(decode_call(site, &instruction), Some(target));
        }
    }

    #[test]
    fn blx_targets_the_word_aligned_pc() {
        // A BLX at a half-word site branches from the PC rounded down to a word.
        let mut instruction = encode_bl(0x8100_0002, 0x8100_0102).expect("in range");
        instruction[3] &= !0x10;
        assert_eq!(decode_call(0x8100_0002, &instruction), Some(0x8100_0100));
    }

    #[test]
    fn a_detour_jumps_where_a_call_would_go() {
        let mut elf = Elf::parse(&tiny_elf()).expect("parses");
        let push = [0x2d, 0xe9, 0xf0, 0x47];
        elf.write(TEXT + 0x20, &push).expect("writes");
        assert!(matches!(
            elf.detour(TEXT + 0x24, push, TEXT + 0x200),
            Err(EditError::UnexpectedCode { .. })
        ));
        elf.detour(TEXT + 0x20, push, TEXT + 0x200)
            .expect("detours");
        let jump = elf.read(TEXT + 0x20, 4).expect("reads");
        let call = encode_bl(TEXT + 0x20, TEXT + 0x200).expect("in range");
        // B.W and BL share their encoding but for bit 14 of the second half-word.
        assert_eq!(jump[..3], call[..3]);
        assert_eq!(jump[3], call[3] & !0x40);
        assert_eq!(
            encode_branch(TEXT, TEXT + 4, JUMP),
            Some([0x00, 0xf0, 0x00, 0xb8])
        );
    }

    #[test]
    fn rejects_out_of_range_targets() {
        assert_eq!(encode_bl(0x8100_0000, 0x8100_0004 + (1 << 24)), None);
    }
}
