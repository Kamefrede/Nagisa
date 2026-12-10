//! Repointing the references to an address, through the SCE relocations that the loader applies.
//!
//! The loader writes every relocated word and `MOVW`/`MOVT` immediate from its relocation entry,
//! never from the bytes already there. Moving a reference therefore means changing the entry's
//! addend. The bytes at the site are rewritten as well, so the file reads back consistently.
//!
//! The eboot uses only the two self-contained formats (vita-toolchain `sce-elf.h`):
//!
//! - Format 0, 12 bytes: `format:4 symseg:4 code:8 datseg:4 code2:8 dist2:4`, then the addend
//!   and the offset. `code2`, when set, patches a second site `dist2` half-words further on with
//!   the same symbol: the `MOVT` of a `MOVW`/`MOVT` pair.
//! - Format 1, 8 bytes: `format:4 symseg:4 code:8 datseg:4 offset_lo:12`, then
//!   `offset_hi:10 addend:22`.

use crate::bytes::{u16_at, u32_at};
use crate::elf::{EditError, Elf};

const PT_SCE_RELA: u32 = 0x6000_0000;
const R_ARM_ABS32: u32 = 2;
const R_ARM_THM_MOVW_ABS_NC: u32 = 47;
const R_ARM_THM_MOVT_ABS: u32 = 48;
const LONG_LEN: usize = 12;
const SHORT_LEN: usize = 8;
const SHORT_ADDEND_BITS: u32 = 22;

/// One relocation entry that points at the address being moved.
struct Reference {
    segment: usize,
    entry: usize,
    long: bool,
    sites: Vec<(u32, u32)>,
}

impl Elf {
    /// Points every relocated reference to the text address `old` at the text address `new`,
    /// such as a string moved into appended space. Returns how many relocation entries changed.
    /// References to other addresses inside the old object are left alone.
    ///
    /// # Errors
    ///
    /// Fails when an address is outside text, a relocation entry has a format or type this
    /// editor does not handle, or a site does not hold the value its entry produces.
    pub fn retarget(&mut self, old: u32, new: u32) -> Result<usize, EditError> {
        let text_base = self.segments[self.text].header.vaddr;
        let in_text = |address: u32| {
            self.segments[self.text]
                .header
                .file_range(address, 1)
                .map(|_| address - text_base)
                .ok_or_else(|| EditError::OutOfRange {
                    address,
                    end: u64::from(address) + 1,
                })
        };
        let old_addend = in_text(old)?;
        let new_addend = in_text(new)?;

        let references = self.references_to(old_addend)?;
        for reference in &references {
            for &(site, code) in &reference.sites {
                let (segment, range) = self.file_range(site, 4)?;
                let bytes = &mut self.segments[segment].data[range];
                let found = read_site(code, bytes).ok_or(EditError::Relocation { site })?;
                let expected = match code {
                    R_ARM_THM_MOVW_ABS_NC => old & 0xffff,
                    R_ARM_THM_MOVT_ABS => old >> 16,
                    _ => old,
                };
                if found != expected {
                    return Err(EditError::Relocation { site });
                }
                write_site(code, bytes, new);
            }
            let data = &mut self.segments[reference.segment].data;
            if reference.long {
                data[reference.entry + 4..reference.entry + 8]
                    .copy_from_slice(&new_addend.to_le_bytes());
            } else {
                if new_addend >> SHORT_ADDEND_BITS != 0 {
                    return Err(EditError::TooLarge);
                }
                let at = reference.entry + 4;
                let word = (u32_at(data, at) & ((1 << (32 - SHORT_ADDEND_BITS)) - 1))
                    | (new_addend << (32 - SHORT_ADDEND_BITS));
                data[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
        Ok(references.len())
    }

    fn references_to(&self, addend: u32) -> Result<Vec<Reference>, EditError> {
        let mut references = Vec::new();
        for (segment, relocations) in self.segments.iter().enumerate() {
            if relocations.header.kind != PT_SCE_RELA {
                continue;
            }
            let data = &relocations.data;
            let mut entry = 0;
            while entry + SHORT_LEN <= data.len() {
                let word = u32_at(data, entry);
                let symbol_segment = (word >> 4) & 0xf;
                let code = (word >> 8) & 0xff;
                let patch_segment = ((word >> 16) & 0xf) as usize;
                let patch_base = self
                    .segments
                    .get(patch_segment)
                    .ok_or(EditError::RelocationEntry { entry })?
                    .header
                    .vaddr;
                let (long, entry_addend, offset, second) = match word & 0xf {
                    0 if entry + LONG_LEN <= data.len() => {
                        let code2 = (word >> 20) & 0xff;
                        let dist2 = word >> 28;
                        let offset = u32_at(data, entry + 8);
                        (
                            true,
                            u32_at(data, entry + 4),
                            offset,
                            (code2 != 0).then_some((dist2, code2)),
                        )
                    }
                    1 => {
                        let high = u32_at(data, entry + 4);
                        let offset = (word >> 20) | ((high & 0x3ff) << 12);
                        (false, high >> 10, offset, None)
                    }
                    _ => return Err(EditError::RelocationEntry { entry }),
                };
                if symbol_segment as usize == self.text && entry_addend == addend {
                    let site = patch_base.wrapping_add(offset);
                    let mut sites = vec![(site, code)];
                    if let Some((dist2, code2)) = second {
                        sites.push((site + dist2 * 2, code2));
                    }
                    references.push(Reference {
                        segment,
                        entry,
                        long,
                        sites,
                    });
                }
                entry += if long { LONG_LEN } else { SHORT_LEN };
            }
        }
        Ok(references)
    }
}

/// The value a relocation type left at its site: the whole word, or a Thumb `MOVW`/`MOVT`
/// immediate.
fn read_site(code: u32, bytes: &[u8]) -> Option<u32> {
    match code {
        R_ARM_ABS32 => Some(u32_at(bytes, 0)),
        R_ARM_THM_MOVW_ABS_NC | R_ARM_THM_MOVT_ABS => {
            let high = u32::from(u16_at(bytes, 0));
            let low = u32::from(u16_at(bytes, 2));
            Some(
                ((high & 0xf) << 12)
                    | (((high >> 10) & 1) << 11)
                    | (((low >> 12) & 7) << 8)
                    | (low & 0xff),
            )
        }
        _ => None,
    }
}

fn write_site(code: u32, bytes: &mut [u8], value: u32) {
    if code == R_ARM_ABS32 {
        bytes.copy_from_slice(&value.to_le_bytes());
        return;
    }
    let immediate = if code == R_ARM_THM_MOVW_ABS_NC {
        value & 0xffff
    } else {
        value >> 16
    };
    let high = u32::from(u16_at(bytes, 0)) & !0x040f;
    let low = u32::from(u16_at(bytes, 2)) & !0x70ff;
    let high = high | (immediate >> 12) | (((immediate >> 11) & 1) << 10);
    let low = low | (((immediate >> 8) & 7) << 12) | (immediate & 0xff);
    bytes[..2].copy_from_slice(&high.to_le_bytes()[..2]);
    bytes[2..].copy_from_slice(&low.to_le_bytes()[..2]);
}

#[cfg(test)]
mod tests {
    use super::{R_ARM_THM_MOVT_ABS, R_ARM_THM_MOVW_ABS_NC, read_site, write_site};

    #[test]
    fn movw_and_movt_immediates_round_trip() {
        // `movw r3, #0x2da8` at 0x81007260 and `movt r1, #0x810b` at 0x8100726c in the retail eboot.
        let mut low_half = [0x42, 0xf6, 0xa8, 0x53];
        let mut high_half = [0xc8, 0xf2, 0x0b, 0x11];
        assert_eq!(read_site(R_ARM_THM_MOVW_ABS_NC, &low_half), Some(0x2da8));
        assert_eq!(read_site(R_ARM_THM_MOVT_ABS, &high_half), Some(0x810b));
        for value in [0x810c_f8a4, 0x8100_0000, 0xffff_ffff] {
            write_site(R_ARM_THM_MOVW_ABS_NC, &mut low_half, value);
            write_site(R_ARM_THM_MOVT_ABS, &mut high_half, value);
            assert_eq!(
                read_site(R_ARM_THM_MOVW_ABS_NC, &low_half),
                Some(value & 0xffff)
            );
            assert_eq!(read_site(R_ARM_THM_MOVT_ABS, &high_half), Some(value >> 16));
        }
        // The register field survives.
        assert_eq!(low_half[3] & 0x0f, 0x03);
        assert_eq!(high_half[3] & 0x0f, 0x01);
    }
}
