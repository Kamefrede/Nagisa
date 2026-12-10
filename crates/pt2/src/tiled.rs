//! The tiled LZSS codec of pixel formats 0x01 (linear) and 0x02 (PSP-swizzled), 8bpp only.
//!
//! A tile stream is a u24 LE raw size and a parameter byte whose low nibble is the length-field
//! width. Then come groups of a u16 LE flag word (LSB first, 1 = literal byte, 0 = match) and
//! up to 16 tokens. A match is a u16 LE: length in the low bits, distance in the rest. A length
//! field of all ones is extended by bytes until one is not 0xFF. Lengths start at 3.

use crate::Error;

/// Decodes one tile stream to `expected` bytes.
pub fn decode(src: &[u8], expected: usize, tile: usize) -> Result<Vec<u8>, Error> {
    let corrupt = |reason: &'static str| Error::Lzss { tile, reason };
    let [s0, s1, s2, parameter, ..] = *src else {
        return Err(corrupt("missing stream header"));
    };
    let size = usize::from(s0) | usize::from(s1) << 8 | usize::from(s2) << 16;
    if size != expected {
        return Err(corrupt("stream size differs from the tile size"));
    }
    let length_bits = parameter & 0xF;
    let length_mask = (1_u16 << length_bits) - 1;
    let mut bytes = src[4..].iter().copied();
    let mut next = || bytes.next().ok_or_else(|| corrupt("stream ends early"));
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let flags = u16::from_le_bytes([next()?, next()?]);
        for bit in 0..16 {
            if out.len() >= size {
                break;
            }
            if flags >> bit & 1 == 1 {
                out.push(next()?);
                continue;
            }
            let token = u16::from_le_bytes([next()?, next()?]);
            let mut length = usize::from(token & length_mask);
            let distance = usize::from(token >> length_bits);
            if length == usize::from(length_mask) {
                loop {
                    let extra = next()?;
                    length += usize::from(extra);
                    if extra != 0xFF {
                        break;
                    }
                }
            }
            length += 3;
            if distance == 0 || distance > out.len() {
                return Err(corrupt("match reaches before the tile"));
            }
            if out.len() + length > size {
                return Err(corrupt("match runs past the tile"));
            }
            let from = out.len() - distance;
            for at in from..from + length {
                out.push(out[at]);
            }
        }
    }
    Ok(out)
}

/// Undoes the PSP swizzle: 16×8-pixel blocks in row-major order, linear inside.
pub fn unswizzle(
    swizzled: &[u8],
    width: usize,
    height: usize,
    tile: usize,
) -> Result<Vec<u8>, Error> {
    const BLOCK_W: usize = 16;
    const BLOCK_H: usize = 8;
    if !width.is_multiple_of(BLOCK_W) || !height.is_multiple_of(BLOCK_H) {
        return Err(Error::Lzss {
            tile,
            reason: "swizzled tile is not a whole number of 16×8 blocks",
        });
    }
    let blocks_per_row = width / BLOCK_W;
    let mut out = vec![0; width * height];
    for (block, data) in swizzled
        .as_chunks::<{ BLOCK_W * BLOCK_H }>()
        .0
        .iter()
        .enumerate()
    {
        let x = block % blocks_per_row * BLOCK_W;
        let y = block / blocks_per_row * BLOCK_H;
        for (row, line) in data.as_chunks::<BLOCK_W>().0.iter().enumerate() {
            let at = (y + row) * width + x;
            out[at..at + BLOCK_W].copy_from_slice(line);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_literals_matches_and_extended_lengths() {
        // Two literals, a 4-byte match at distance 2, then a match whose 2-bit length field is
        // all ones and extends by 0xFF + 1.
        let mut stream = vec![0, 0, 0, 2];
        stream.extend_from_slice(&0b0011_u16.to_le_bytes());
        stream.extend_from_slice(b"ab");
        stream.extend_from_slice(&(2 << 2 | 1_u16).to_le_bytes());
        stream.extend_from_slice(&(1 << 2 | 3_u16).to_le_bytes());
        stream.extend_from_slice(&[0xFF, 1]);
        let size = 2 + 4 + (3 + 0xFF + 1 + 3);
        stream[..2].copy_from_slice(&u16::try_from(size).unwrap().to_le_bytes());
        let out = decode(&stream, size, 0).unwrap();
        assert_eq!(&out[..6], b"ababab");
        assert!(out[6..].iter().all(|&byte| byte == b'b'));
    }

    #[test]
    fn unswizzles_blocks_row_major() {
        let swizzled: Vec<u8> = (0..=255).collect();
        let linear = unswizzle(&swizzled, 32, 8, 0).unwrap();
        assert_eq!(&linear[..16], &swizzled[..16]);
        assert_eq!(&linear[16..32], &swizzled[128..144]);
        assert_eq!(&linear[32..48], &swizzled[16..32]);
    }
}
