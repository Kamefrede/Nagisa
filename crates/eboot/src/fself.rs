//! Fake-signed SELF writer, ported from vita-toolchain's `src/vita-make-fself/vita-make-fself.c`
//! (MIT, github.com/vitasdk/vita-toolchain at c527abce, the build `VitaSDK` ships as of
//! 2026-08-25). It matches `vita-make-fself -c -a 0x210000101cce019f` byte for byte: an NPDRM
//! app SELF with compressed, unencrypted segments. Upstream eacff34 later pads each compressed
//! segment to 4 bytes. The loader accepts both.

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use sha2::{Digest, Sha256};

use crate::bytes::{u16_at, u32_at};
use crate::elf::{Elf, MODULE_NID_OFFSET};

/// `PCSG00415`'s own program authority ID. rePatch loads the eboot with the game's permissions.
const AUTH_ID: u64 = 0x2100_0010_1CCE_019F;
const SELF_TYPE_NPDRM: u32 = 8;
const APP_VERSION: u64 = 0x1_0000_0000_0000;

const HEADER_LEN: usize = 0x1000;
const SCE_HEADER_LEN: usize = 0x80;
const APPINFO_LEN: usize = 0x20;
const ELF_HEADER_LEN: usize = 0x34;
const PROGRAM_HEADER_LEN: usize = 0x20;
const SEGMENT_INFO_LEN: usize = 0x20;
const SCE_VERSION_LEN: usize = 0x10;
const CONTROL_INFO_COMMON_LEN: usize = 0x10;
/// Control info blocks 4 (digest), 5 (NPDRM), 6 (memory budget) and 7 (shared secret).
const CONTROL_INFO_LENS: [(u32, u32); 4] = [(4, 0x50), (5, 0x110), (6, 0x110), (7, 0x50)];
const METADATA_OFFSET: u32 = 0x600;
const SEGMENT_ALIGN: usize = 0x10;
const MAX_FILE_ALIGN: u32 = 0x1000;
const COMPRESSED: u64 = 2;
const PLAIN: u64 = 2;
const E_FLAGS: u32 = 0x0500_0000;

const DIGEST_CONSTANT: [u8; 0x14] = [
    0x62, 0x7C, 0xB1, 0x80, 0x8A, 0xB9, 0x38, 0xE3, 0x2C, 0x8C, 0x09, 0x17, 0x08, 0x72, 0x6A, 0x57,
    0x9E, 0x25, 0x86, 0xE4,
];

impl Elf {
    /// Lays the ELF out and signs it as a fake SELF with the game's authority ID, ready for
    /// `ux0:rePatch/PCSG00415/eboot.bin`. Like vita-make-fself, it first sets `module_info`'s
    /// `module_nid` to a hash of the ELF.
    ///
    /// # Panics
    ///
    /// When the laid-out ELF outgrows 4 GiB.
    #[must_use]
    pub fn to_fself(&self) -> Vec<u8> {
        let mut elf = self.clone();
        let module_nid = module_nid(&self.to_bytes());
        let (segment, offset) = elf
            .module_info_offset()
            .expect("Elf::parse checked module_info");
        elf.segments[segment].data[offset + MODULE_NID_OFFSET..][..4]
            .copy_from_slice(&module_nid.to_le_bytes());
        let input = elf.to_bytes();

        let phnum = elf.segments.len();
        let elf_offset = SCE_HEADER_LEN + APPINFO_LEN;
        let phdr_offset = (elf_offset + ELF_HEADER_LEN).next_multiple_of(0x10);
        let segment_info_offset = phdr_offset + PROGRAM_HEADER_LEN * phnum;
        let version_offset = segment_info_offset + SEGMENT_INFO_LEN * phnum;
        let control_info_offset = version_offset + SCE_VERSION_LEN;
        let control_info_len: u32 = CONTROL_INFO_LENS.iter().map(|&(_, len)| len).sum();

        let mut out = vec![0; HEADER_LEN];
        write_appinfo(&mut out[SCE_HEADER_LEN..]);
        write_elf_header(&mut out[elf_offset..], &input);
        let phoff = u32_at(&input, 0x1c) as usize;
        for index in 0..phnum {
            let mut header =
                input[phoff + index * PROGRAM_HEADER_LEN..][..PROGRAM_HEADER_LEN].to_vec();
            if u32_at(&header, 0x1c) > MAX_FILE_ALIGN {
                header[0x1c..].copy_from_slice(&MAX_FILE_ALIGN.to_le_bytes());
            }
            out[phdr_offset + index * PROGRAM_HEADER_LEN..][..PROGRAM_HEADER_LEN]
                .copy_from_slice(&header);
        }
        put_u32s(&mut out[version_offset..], &[1, 0, 16, 0]);
        write_control_info(&mut out[control_info_offset..], &Sha256::digest(&input));

        for (index, segment) in elf.segments.iter().enumerate() {
            if index > 0 {
                out.resize(out.len().next_multiple_of(SEGMENT_ALIGN), 0);
            }
            let offset = out.len();
            out.extend_from_slice(&compress(&segment.data));
            let info = [
                offset as u64,
                (out.len() - offset) as u64,
                COMPRESSED,
                PLAIN,
            ];
            put_u64s(
                &mut out[segment_info_offset + index * SEGMENT_INFO_LEN..],
                &info,
            );
        }

        let self_len = out.len() as u64;
        let mut header = Vec::with_capacity(SCE_HEADER_LEN);
        header.extend_from_slice(b"SCE\0");
        header.extend_from_slice(&3u32.to_le_bytes());
        header.extend_from_slice(&0xC0u16.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&METADATA_OFFSET.to_le_bytes());
        for field in [
            HEADER_LEN as u64,
            input.len() as u64,
            self_len,
            0,
            4,
            SCE_HEADER_LEN as u64,
            elf_offset as u64,
            phdr_offset as u64,
            0,
            segment_info_offset as u64,
            version_offset as u64,
            control_info_offset as u64,
            u64::from(control_info_len),
            0,
        ] {
            header.extend_from_slice(&field.to_le_bytes());
        }
        out[..SCE_HEADER_LEN].copy_from_slice(&header);
        out
    }
}

/// vita-make-fself's `sha256_32_file`: the first four bytes of SHA-256 over the file's SHA-256,
/// read big-endian.
fn module_nid(elf: &[u8]) -> u32 {
    let hash = Sha256::digest(Sha256::digest(elf));
    u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]])
}

fn write_appinfo(out: &mut [u8]) {
    out[..8].copy_from_slice(&AUTH_ID.to_le_bytes());
    put_u32s(&mut out[8..], &[0, SELF_TYPE_NPDRM]);
    out[0x10..0x18].copy_from_slice(&APP_VERSION.to_le_bytes());
}

fn write_elf_header(out: &mut [u8], input: &[u8]) {
    out[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
    out[0x10..0x12].copy_from_slice(&u16_at(input, 0x10).to_le_bytes());
    out[0x12..0x14].copy_from_slice(&0x28u16.to_le_bytes());
    put_u32s(
        &mut out[0x14..],
        &[1, u32_at(input, 0x18), 0x34, 0, E_FLAGS],
    );
    let phnum = u16_at(input, 0x2c);
    for (field, value) in [(0x28, 0x34), (0x2a, 0x20), (0x2c, phnum)] {
        out[field..field + 2].copy_from_slice(&u16::to_le_bytes(value));
    }
}

fn write_control_info(out: &mut [u8], elf_digest: &[u8]) {
    let mut at = 0;
    for (kind, len) in CONTROL_INFO_LENS {
        let block = &mut out[at..at + len as usize];
        // Block 7 leaves the `unk` word clear.
        let unknown = u32::from(kind != 7);
        put_u32s(block, &[kind, len, unknown, 0]);
        let body = &mut block[CONTROL_INFO_COMMON_LEN..];
        match kind {
            4 => {
                body[..0x14].copy_from_slice(&DIGEST_CONSTANT);
                body[0x14..0x34].copy_from_slice(elf_digest);
            }
            // `is_used`.
            6 => body[..4].copy_from_slice(&1u32.to_le_bytes()),
            _ => {}
        }
        at += len as usize;
    }
}

fn compress(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(data)
        .expect("compressing into memory cannot fail");
    encoder
        .finish()
        .expect("compressing into memory cannot fail")
}

fn put_u32s(out: &mut [u8], fields: &[u32]) {
    for (chunk, field) in out.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
        chunk.copy_from_slice(&field.to_le_bytes());
    }
}

fn put_u64s(out: &mut [u8], fields: &[u64]) {
    for (chunk, field) in out.as_chunks_mut::<8>().0.iter_mut().zip(fields) {
        chunk.copy_from_slice(&field.to_le_bytes());
    }
}
