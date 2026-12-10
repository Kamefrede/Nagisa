//! The LZW codec of the 0x80, 0x81 and 0xA8 pixel formats.
//!
//! Codes are fixed-width u16 LE. Codes 0..=256 are literals: code `c` is byte `c - 1`, and code 0
//! is byte 0xFF too (the v1.0 fan patch tool writes it). Dictionary entries start at 257. The
//! dictionary resets at every chunk, and the original encoder cuts a chunk after
//! [`CHUNK_CODES`] codes so codes stay below 0x10000.
//!
//! With the vertical delta filter, each byte is stored minus the byte one row up. The delta
//! restarts at every chunk: the first row's worth of bytes in a chunk is stored as is. Chunks
//! are not row-aligned.

use crate::Error;

/// Codes per chunk in the original encoder. A greedy encoder with this cut reproduces every
/// original image byte for byte.
pub const CHUNK_CODES: usize = 0xFEFE;
const FIRST_ENTRY: u16 = 257;

/// Decodes one chunk, appending to `out`, and undoes the delta filter inside it when `stride`
/// is given.
pub fn decode_chunk(
    codes: &[u8],
    stride: Option<usize>,
    out: &mut Vec<u8>,
    chunk: usize,
) -> Result<(), Error> {
    let base = out.len();
    // Every dictionary entry is a run of this chunk's output, so it is stored as (start, len).
    let mut entries: Vec<(usize, usize)> = Vec::new();
    let mut previous: Option<(usize, usize)> = None;
    for &pair in codes.as_chunks::<2>().0 {
        let code = u16::from_le_bytes(pair);
        let start = out.len();
        let len = if code < FIRST_ENTRY {
            out.push(code.to_le_bytes()[0].wrapping_sub(1));
            1
        } else {
            let index = usize::from(code - FIRST_ENTRY);
            if let Some(&(from, len)) = entries.get(index) {
                out.extend_from_within(from..from + len);
                len
            } else if let (true, Some((from, len))) = (index == entries.len(), previous) {
                out.extend_from_within(from..from + len);
                out.push(out[from]);
                len + 1
            } else {
                return Err(Error::BadCode {
                    chunk,
                    code,
                    next: entries.len() + usize::from(FIRST_ENTRY),
                });
            }
        };
        // The current string directly follows the previous one, so the previous string plus
        // the current first byte is a run of the output too.
        if let Some((from, previous_len)) = previous {
            entries.push((from, previous_len + 1));
        }
        previous = Some((start, len));
    }
    if let Some(stride) = stride {
        let chunk_out = &mut out[base..];
        for at in stride..chunk_out.len() {
            chunk_out[at] = chunk_out[at].wrapping_add(chunk_out[at - stride]);
        }
    }
    Ok(())
}

/// One encoded chunk: u16 LE codes, and how many raw bytes they decode to.
pub struct Chunk {
    pub codes: Vec<u8>,
    pub raw_len: usize,
}

/// Encodes `raw` greedily into chunks, applying the delta filter when `stride` is given.
pub fn encode(raw: &[u8], stride: Option<usize>) -> Vec<Chunk> {
    let mut dictionary = Dictionary::new();
    let mut chunks = Vec::new();
    let mut at = 0;
    while at < raw.len() {
        let chunk_start = at;
        let byte_at = |at: usize| match stride {
            Some(stride) if at - chunk_start >= stride => raw[at].wrapping_sub(raw[at - stride]),
            _ => raw[at],
        };
        dictionary.clear();
        let mut next = FIRST_ENTRY;
        let mut codes = Vec::new();
        let mut code_count = 0;
        let mut current = literal(byte_at(at));
        at += 1;
        loop {
            if at == raw.len() {
                codes.extend_from_slice(&current.to_le_bytes());
                break;
            }
            let byte = byte_at(at);
            if let Some(code) = dictionary.get(current, byte) {
                current = code;
                at += 1;
                continue;
            }
            codes.extend_from_slice(&current.to_le_bytes());
            code_count += 1;
            if code_count == CHUNK_CODES {
                break;
            }
            dictionary.insert(current, byte, next);
            next += 1;
            current = literal(byte);
            at += 1;
        }
        chunks.push(Chunk {
            codes,
            raw_len: at - chunk_start,
        });
    }
    chunks
}

const fn literal(byte: u8) -> u16 {
    byte as u16 + 1
}

/// Open-addressed map from (prefix code, next byte) to code. A chunk holds fewer than 0x10000
/// entries, so 2¹⁷ slots keep the load under one half.
struct Dictionary {
    keys: Vec<u32>,
    codes: Vec<u16>,
}

const SLOT_BITS: u32 = 17;
const EMPTY: u32 = u32::MAX;

impl Dictionary {
    fn new() -> Self {
        Self {
            keys: vec![EMPTY; 1 << SLOT_BITS],
            codes: vec![0; 1 << SLOT_BITS],
        }
    }

    fn clear(&mut self) {
        self.keys.fill(EMPTY);
    }

    const fn slot(key: u32) -> usize {
        (key.wrapping_mul(0x9E37_79B1) >> (32 - SLOT_BITS)) as usize
    }

    fn get(&self, prefix: u16, byte: u8) -> Option<u16> {
        let key = u32::from(prefix) << 8 | u32::from(byte);
        let mask = self.keys.len() - 1;
        let mut slot = Self::slot(key);
        loop {
            match self.keys[slot] {
                EMPTY => return None,
                found if found == key => return Some(self.codes[slot]),
                _ => slot = (slot + 1) & mask,
            }
        }
    }

    fn insert(&mut self, prefix: u16, byte: u8, code: u16) {
        let key = u32::from(prefix) << 8 | u32::from(byte);
        let mask = self.keys.len() - 1;
        let mut slot = Self::slot(key);
        while self.keys[slot] != EMPTY {
            slot = (slot + 1) & mask;
        }
        self.keys[slot] = key;
        self.codes[slot] = code;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(raw: &[u8], stride: Option<usize>) -> Vec<Chunk> {
        let chunks = encode(raw, stride);
        let mut out = Vec::new();
        for (index, chunk) in chunks.iter().enumerate() {
            let before = out.len();
            decode_chunk(&chunk.codes, stride, &mut out, index).unwrap();
            assert_eq!(out.len() - before, chunk.raw_len);
        }
        assert!(out == raw);
        chunks
    }

    #[test]
    fn round_trips_repetitive_and_noisy_data() {
        let mut state = 0x1234_5678_u32;
        let noise: Vec<u8> = (0..300_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            })
            .collect();
        let chunks = round_trip(&noise, None);
        assert!(chunks.len() > 2, "noise needs several chunks");
        assert!(
            chunks[..chunks.len() - 1]
                .iter()
                .all(|chunk| chunk.codes.len() == 2 * CHUNK_CODES)
        );
        round_trip(&noise, Some(96));
        let ramp: Vec<u8> = (0..200_000_u32).map(|n| (n % 251) as u8).collect();
        round_trip(&ramp, Some(64));
        round_trip(&[0xFF, 0xFF, 0xFF, 0, 0xFF], None);
        assert!(encode(&[], None).is_empty());
    }

    #[test]
    fn code_zero_is_byte_ff() {
        let mut out = Vec::new();
        decode_chunk(&[0, 0, 0, 1, 1, 0], None, &mut out, 0).unwrap();
        assert_eq!(out, [0xFF, 0xFF, 0x00]);
    }

    #[test]
    fn rejects_a_code_past_the_dictionary() {
        let mut out = Vec::new();
        let error = decode_chunk(&[1, 0, 2, 1], None, &mut out, 0).unwrap_err();
        assert!(matches!(error, Error::BadCode { code: 0x102, .. }));
    }
}
