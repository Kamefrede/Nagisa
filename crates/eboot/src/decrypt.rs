// Ported from Vita3K emulator project
// Copyright (C) 2026 Vita3K team
//
// This program is free software; you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation; either version 2 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! NPDRM SELF decryption, ported from `Vita3K`'s `vita3k/packages/src/sce_utils.cpp`
//! (`decrypt_fself` and `get_segments`, GPL-2.0-or-later, github.com/Vita3K/Vita3K at 7babe8b2).

use std::io::Read;

use aes::cipher::array::Array;
use aes::cipher::{BlockModeDecrypt, KeyIvInit, StreamCipher};
use aes::{Aes128, Aes256};
use flate2::read::ZlibDecoder;

use crate::bytes::{u16_at, u32_at, u64_at};

/// The NPDRM key for SELF key revisions 2 and up (`Vita3K` `register_keys`, `KeyType::NPDRM`,
/// revision 1). It unwraps the klicensee. The IV is zero.
const NPDRM_KEY: [u8; 16] = [
    0x16, 0x41, 0x9D, 0xD3, 0xBF, 0xBE, 0x8B, 0xDC, 0x59, 0x69, 0x29, 0xB7, 0x2C, 0xE2, 0x37, 0xCD,
];

/// The APP metadata key and IV for key revision 5 on system versions from 3.63 up (`Vita3K`
/// `register_keys`, `KeyType::METADATA`, revision 5). `PCSG00415`'s eboot uses revision 5.
const METADATA_KEY: [u8; 32] = [
    0x12, 0xD6, 0x4D, 0x01, 0x72, 0x49, 0x52, 0x26, 0x01, 0x0A, 0x68, 0x7D, 0xE2, 0x45, 0xA7, 0x3D,
    0xE0, 0x28, 0xB3, 0x56, 0x1E, 0x25, 0xE6, 0x9B, 0xAB, 0xC3, 0x25, 0x63, 0x6F, 0x3C, 0xAE, 0x0A,
];
const METADATA_IV: [u8; 16] = [
    0xF1, 0x49, 0xEE, 0xD1, 0x75, 0x7E, 0x5A, 0x91, 0x5B, 0x24, 0x30, 0x97, 0x95, 0xBF, 0xC3, 0x80,
];
const KEY_REVISION: u8 = 5;

const SCE_MAGIC: &[u8; 4] = b"SCE\0";
const SCE_HEADER_LEN: usize = 0x80;
const SELF_TYPE_APP: u32 = 8;

const ELF_HEADER_LEN: usize = 0x34;
const PROGRAM_HEADER_LEN: usize = 0x20;
const SEGMENT_INFO_LEN: usize = 0x20;
const METADATA_INFO_LEN: usize = 64;
const METADATA_HEADER_LEN: usize = 32;
const METADATA_SECTION_LEN: usize = 48;
const ENCRYPTION_AES128_CTR: u32 = 3;
const SEGMENT_ENCRYPTED: u64 = 1;
const SEGMENT_COMPRESSED: u64 = 2;

#[derive(Debug, thiserror::Error)]
pub enum DecryptError {
    #[error("the eboot is not a SELF file")]
    NotSelf,
    #[error("the eboot is truncated or its headers point outside it")]
    Truncated,
    #[error("the eboot uses key revision {0}, but only revision {KEY_REVISION} is supported")]
    KeyRevision(u8),
    #[error("the eboot is not an application SELF (type {0})")]
    NotApp(u32),
    #[error(transparent)]
    License(#[from] npdrm::LicenseError),
    #[error("the license does not unlock this eboot")]
    WrongLicense,
    #[error("segment {0} has no key in the SELF metadata")]
    MissingKey(usize),
    #[error("segment {segment} inflates to {actual} bytes, but its program header says {expected}")]
    SegmentSize {
        segment: usize,
        expected: usize,
        actual: usize,
    },
    #[error("segment {segment} does not inflate: {source}")]
    Inflate {
        segment: usize,
        source: std::io::Error,
    },
}

/// Decrypts an NPDRM SELF into its ELF with the klicensee from a `NoNpDrm` license (`work.bin`
/// or `.rif`). A SELF whose segments are already plain, such as a fake-signed one, needs no key.
///
/// # Errors
///
/// Fails when the SELF is malformed, uses another key revision, or the license does not unlock
/// it.
pub fn decrypt(self_file: &[u8], license: &[u8]) -> Result<Vec<u8>, DecryptError> {
    if self_file.len() < SCE_HEADER_LEN || &self_file[..4] != SCE_MAGIC {
        return Err(DecryptError::NotSelf);
    }
    let elf_offset = offset_at(self_file, 0x40)?;
    let phdr_offset = offset_at(self_file, 0x48)?;
    let segment_info_offset = offset_at(self_file, 0x58)?;
    let elf_header = slice(self_file, elf_offset, ELF_HEADER_LEN)?;
    let phnum = usize::from(u16_at(elf_header, 0x2c));
    let program_headers = slice(self_file, phdr_offset, phnum * PROGRAM_HEADER_LEN)?;
    let segment_infos = slice(self_file, segment_info_offset, phnum * SEGMENT_INFO_LEN)?;

    let encrypted =
        (0..phnum).any(|i| u64_at(segment_infos, i * SEGMENT_INFO_LEN + 0x18) == SEGMENT_ENCRYPTED);
    let keys = if encrypted {
        segment_keys(self_file, &npdrm::klicensee(license)?)?
    } else {
        Vec::new()
    };

    let mut elf = [elf_header, program_headers].concat();
    for segment in 0..phnum {
        let header = &program_headers[segment * PROGRAM_HEADER_LEN..][..PROGRAM_HEADER_LEN];
        let file_offset = u32_at(header, 4) as usize;
        let file_size = u32_at(header, 0x10) as usize;
        if file_size == 0 {
            continue;
        }
        let info = &segment_infos[segment * SEGMENT_INFO_LEN..][..SEGMENT_INFO_LEN];
        let mut data = slice(self_file, offset_at(info, 0)?, offset_at(info, 8)?)?.to_vec();
        if u64_at(info, 0x18) == SEGMENT_ENCRYPTED {
            let (key, iv) = keys
                .iter()
                .find(|key| key.segment == segment)
                .map(|key| (key.key, key.iv))
                .ok_or(DecryptError::MissingKey(segment))?;
            ctr::Ctr128BE::<Aes128>::new(&key.into(), &iv.into()).apply_keystream(&mut data);
        }
        if u64_at(info, 0x10) == SEGMENT_COMPRESSED {
            data = inflate(segment, &data)?;
        }
        if data.len() != file_size {
            return Err(DecryptError::SegmentSize {
                segment,
                expected: file_size,
                actual: data.len(),
            });
        }
        let end = file_offset + file_size;
        if elf.len() < end {
            elf.resize(end, 0);
        }
        elf[file_offset..end].copy_from_slice(&data);
    }
    Ok(elf)
}

struct SegmentKey {
    segment: usize,
    key: [u8; 16],
    iv: [u8; 16],
}

/// Unlocks the metadata with the klicensee and reads each encrypted segment's AES-CTR key and IV
/// from its key vault.
fn segment_keys(self_file: &[u8], klicensee: &[u8; 16]) -> Result<Vec<SegmentKey>, DecryptError> {
    let key_revision = self_file[9];
    if key_revision != KEY_REVISION {
        return Err(DecryptError::KeyRevision(key_revision));
    }
    let appinfo_offset = offset_at(self_file, 0x38)?;
    let self_type = u32_at(slice(self_file, appinfo_offset, 0x20)?, 0x0c);
    if self_type != SELF_TYPE_APP {
        return Err(DecryptError::NotApp(self_type));
    }
    let metadata_offset = u32_at(self_file, 0x0c) as usize + 48;
    let header_len = offset_at(self_file, 0x10)?;
    let metadata = self_file
        .get(metadata_offset..header_len)
        .filter(|metadata| metadata.len() >= METADATA_INFO_LEN + METADATA_HEADER_LEN)
        .ok_or(DecryptError::Truncated)?;

    let zero = [0; 16];
    let mut metadata_key = *klicensee;
    cbc128_decrypt(&NPDRM_KEY, &zero, &mut metadata_key);
    let mut info = metadata[..METADATA_INFO_LEN].to_vec();
    cbc128_decrypt(&metadata_key, &zero, &mut info);
    let (blocks, _) = Array::slice_as_chunks_mut(&mut info);
    cbc::Decryptor::<Aes256>::new(&METADATA_KEY.into(), &METADATA_IV.into()).decrypt_blocks(blocks);
    if info[16..32] != zero || info[48..64] != zero {
        return Err(DecryptError::WrongLicense);
    }
    let mut sections_key = [0; 16];
    sections_key.copy_from_slice(&info[0..16]);
    let mut sections_iv = [0; 16];
    sections_iv.copy_from_slice(&info[32..48]);

    let mut body = metadata[METADATA_INFO_LEN..].to_vec();
    cbc128_decrypt(&sections_key, &sections_iv, &mut body);
    let section_count = u32_at(&body, 12) as usize;
    let key_count = u32_at(&body, 16) as usize;
    let vault_offset = METADATA_HEADER_LEN + section_count * METADATA_SECTION_LEN;
    let vault = slice(&body, vault_offset, key_count * 16)?;
    let vault_entry = |index: u32| -> Result<[u8; 16], DecryptError> {
        let mut entry = [0; 16];
        entry.copy_from_slice(slice(vault, index as usize * 16, 16)?);
        Ok(entry)
    };

    let mut keys = Vec::new();
    for section in body[METADATA_HEADER_LEN..vault_offset]
        .as_chunks::<METADATA_SECTION_LEN>()
        .0
    {
        if u32_at(section, 0x20) != ENCRYPTION_AES128_CTR {
            continue;
        }
        keys.push(SegmentKey {
            segment: u32_at(section, 0x14) as usize,
            key: vault_entry(u32_at(section, 0x24))?,
            iv: vault_entry(u32_at(section, 0x28))?,
        });
    }
    Ok(keys)
}

/// Decrypts the whole 16-byte blocks of `data` in place, as OpenSSL does without padding.
fn cbc128_decrypt(key: &[u8; 16], iv: &[u8; 16], data: &mut [u8]) {
    let (blocks, _) = Array::slice_as_chunks_mut(data);
    cbc::Decryptor::<Aes128>::new(key.into(), iv.into()).decrypt_blocks(blocks);
}

fn inflate(segment: usize, data: &[u8]) -> Result<Vec<u8>, DecryptError> {
    let mut inflated = Vec::new();
    ZlibDecoder::new(data)
        .read_to_end(&mut inflated)
        .map_err(|source| DecryptError::Inflate { segment, source })?;
    Ok(inflated)
}

fn offset_at(bytes: &[u8], offset: usize) -> Result<usize, DecryptError> {
    usize::try_from(u64_at(bytes, offset)).map_err(|_| DecryptError::Truncated)
}

fn slice(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], DecryptError> {
    bytes
        .get(offset..offset.checked_add(len).ok_or(DecryptError::Truncated)?)
        .ok_or(DecryptError::Truncated)
}
