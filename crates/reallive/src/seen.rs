//! The `Seen.txt` archive: a scene index, then one compressed scene per entry.

use crate::{Error, lz};

/// Scene slots in the index, each an `u32` offset and an `u32` length.
const SCENES: usize = 10_000;
const HEADER_LEN: usize = 0x1D0;
const COMPILER: u32 = 10_002;
/// Each compressed block starts with its compressed and uncompressed lengths.
const BLOCK_HEADER: usize = 8;

/// The `RealLive` XOR key for compressed bytecode, from libreallive's `compression.cc`.
const XOR_MASK: [u8; 256] = [
    0x8b, 0xe5, 0x5d, 0xc3, 0xa1, 0xe0, 0x30, 0x44, 0x00, 0x85, 0xc0, 0x74, 0x09, 0x5f, 0x5e, 0x33,
    0xc0, 0x5b, 0x8b, 0xe5, 0x5d, 0xc3, 0x8b, 0x45, 0x0c, 0x85, 0xc0, 0x75, 0x14, 0x8b, 0x55, 0xec,
    0x83, 0xc2, 0x20, 0x52, 0x6a, 0x00, 0xe8, 0xf5, 0x28, 0x01, 0x00, 0x83, 0xc4, 0x08, 0x89, 0x45,
    0x0c, 0x8b, 0x45, 0xe4, 0x6a, 0x00, 0x6a, 0x00, 0x50, 0x53, 0xff, 0x15, 0x34, 0xb1, 0x43, 0x00,
    0x8b, 0x45, 0x10, 0x85, 0xc0, 0x74, 0x05, 0x8b, 0x4d, 0xec, 0x89, 0x08, 0x8a, 0x45, 0xf0, 0x84,
    0xc0, 0x75, 0x78, 0xa1, 0xe0, 0x30, 0x44, 0x00, 0x8b, 0x7d, 0xe8, 0x8b, 0x75, 0x0c, 0x85, 0xc0,
    0x75, 0x44, 0x8b, 0x1d, 0xd0, 0xb0, 0x43, 0x00, 0x85, 0xff, 0x76, 0x37, 0x81, 0xff, 0x00, 0x00,
    0x04, 0x00, 0x6a, 0x00, 0x76, 0x43, 0x8b, 0x45, 0xf8, 0x8d, 0x55, 0xfc, 0x52, 0x68, 0x00, 0x00,
    0x04, 0x00, 0x56, 0x50, 0xff, 0x15, 0x2c, 0xb1, 0x43, 0x00, 0x6a, 0x05, 0xff, 0xd3, 0xa1, 0xe0,
    0x30, 0x44, 0x00, 0x81, 0xef, 0x00, 0x00, 0x04, 0x00, 0x81, 0xc6, 0x00, 0x00, 0x04, 0x00, 0x85,
    0xc0, 0x74, 0xc5, 0x8b, 0x5d, 0xf8, 0x53, 0xe8, 0xf4, 0xfb, 0xff, 0xff, 0x8b, 0x45, 0x0c, 0x83,
    0xc4, 0x04, 0x5f, 0x5e, 0x5b, 0x8b, 0xe5, 0x5d, 0xc3, 0x8b, 0x55, 0xf8, 0x8d, 0x4d, 0xfc, 0x51,
    0x57, 0x56, 0x52, 0xff, 0x15, 0x2c, 0xb1, 0x43, 0x00, 0xeb, 0xd8, 0x8b, 0x45, 0xe8, 0x83, 0xc0,
    0x20, 0x50, 0x6a, 0x00, 0xe8, 0x47, 0x28, 0x01, 0x00, 0x8b, 0x7d, 0xe8, 0x89, 0x45, 0xf4, 0x8b,
    0xf0, 0xa1, 0xe0, 0x30, 0x44, 0x00, 0x83, 0xc4, 0x08, 0x85, 0xc0, 0x75, 0x56, 0x8b, 0x1d, 0xd0,
    0xb0, 0x43, 0x00, 0x85, 0xff, 0x76, 0x49, 0x81, 0xff, 0x00, 0x00, 0x04, 0x00, 0x6a, 0x00, 0x76,
];

/// The `Seen.txt` archive.
#[derive(Debug, Clone)]
pub struct Seen {
    data: Vec<u8>,
}

/// One scene's decompressed bytecode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    pub number: u16,
    pub bytecode: Vec<u8>,
}

impl Seen {
    /// Wraps the bytes of `Seen.txt`.
    ///
    /// # Errors
    ///
    /// Fails when the file is too short to hold the scene index.
    pub fn new(data: Vec<u8>) -> Result<Self, Error> {
        if data.len() < SCENES * 8 {
            return Err(Error::NoIndex { len: data.len() });
        }
        Ok(Self { data })
    }

    /// The numbers of the scenes the archive holds, in ascending order.
    pub fn scene_numbers(&self) -> impl Iterator<Item = u16> + '_ {
        (0..SCENES).filter_map(|slot| {
            let (_, len) = self.slot(slot);
            let number = u16::try_from(slot).ok()?;
            (len != 0).then_some(number)
        })
    }

    /// Decompresses scene `number`. `None` when the archive has no such scene.
    ///
    /// # Errors
    ///
    /// Fails when the scene's header or compressed data is damaged.
    pub fn scene(&self, number: u16) -> Result<Option<Scene>, Error> {
        let slot = usize::from(number);
        if slot >= SCENES {
            return Ok(None);
        }
        let (offset, len) = self.slot(slot);
        if len == 0 {
            return Ok(None);
        }
        let raw = offset
            .checked_add(len)
            .and_then(|end| self.data.get(offset..end))
            .ok_or(Error::SceneOutOfBounds { scene: number })?;
        let bytecode = decompress_scene(number, raw)?;
        Ok(Some(Scene { number, bytecode }))
    }

    fn slot(&self, slot: usize) -> (usize, usize) {
        let field = |at: usize| u32_le(&self.data, at).map_or(0, |value| value as usize);
        (field(slot * 8), field(slot * 8 + 4))
    }
}

fn decompress_scene(scene: u16, raw: &[u8]) -> Result<Vec<u8>, Error> {
    let corrupt = |what| Error::Corrupt { scene, what };
    if raw.len() < HEADER_LEN {
        return Err(corrupt("header is truncated"));
    }
    let field = |at| u32_le(raw, at).map_or(0, |value| value as usize);
    let version = u32_le(raw, 4).unwrap_or(0);
    if version != COMPILER {
        return Err(Error::UnsupportedCompiler { scene, version });
    }
    let (start, plain_len, packed_len) = (field(0x20), field(0x24), field(0x28));
    let packed = start
        .checked_add(packed_len)
        .and_then(|end| raw.get(start..end))
        .ok_or_else(|| corrupt("compressed data lies outside the scene"))?;
    decompress(packed, plain_len).ok_or_else(|| corrupt("compressed data is damaged"))
}

/// LZ77 with an XOR key over the whole block, as libreallive's `Decompress`.
fn decompress(packed: &[u8], plain_len: usize) -> Option<Vec<u8>> {
    let unmasked = packed
        .iter()
        .enumerate()
        .skip(BLOCK_HEADER)
        .map(|(index, byte)| byte ^ XOR_MASK[index % XOR_MASK.len()]);
    lz::decompress(unmasked, plain_len)
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes(word.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Packs bytes as literals only, under the XOR key.
    fn pack_literals(plain: &[u8]) -> Vec<u8> {
        let mut packed = vec![0; BLOCK_HEADER];
        for chunk in plain.chunks(8) {
            let flags = u8::MAX >> (8 - chunk.len());
            packed.push(flags);
            packed.extend_from_slice(chunk);
        }
        for (index, byte) in packed.iter_mut().enumerate().skip(BLOCK_HEADER) {
            *byte ^= XOR_MASK[index % XOR_MASK.len()];
        }
        packed
    }

    #[test]
    fn decompresses_literals_and_back_references() {
        let plain = b"0123456789";
        assert_eq!(
            decompress(&pack_literals(plain), plain.len()).unwrap(),
            plain
        );

        // Literal "ab", then a copy of 4 bytes from 2 back: "ababab".
        let mut packed = vec![0; BLOCK_HEADER];
        packed.extend_from_slice(&[0b011, b'a', b'b']);
        packed.extend_from_slice(&((2u16 << 4) | 2).to_le_bytes());
        for (index, byte) in packed.iter_mut().enumerate().skip(BLOCK_HEADER) {
            *byte ^= XOR_MASK[index % XOR_MASK.len()];
        }
        assert_eq!(decompress(&packed, 6).unwrap(), b"ababab");
    }

    #[test]
    fn rejects_a_reference_before_the_start() {
        let mut packed = vec![0; BLOCK_HEADER];
        packed.extend_from_slice(&[0, 0x50, 0]);
        for (index, byte) in packed.iter_mut().enumerate().skip(BLOCK_HEADER) {
            *byte ^= XOR_MASK[index % XOR_MASK.len()];
        }
        assert!(decompress(&packed, 4).is_none());
    }
}
