//! The LZ77 variant `RealLive` packs scenes and databases with.

/// Decompresses `plain_len` bytes. A flag byte holds eight bits, low bit first: 1 copies a
/// literal byte, 0 copies `(c & 15) + 2` bytes from `c >> 4` back, where `c` is the next
/// little-endian `u16`. `None` when the data runs out or points before the start.
pub fn decompress(mut packed: impl Iterator<Item = u8>, plain_len: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(plain_len);
    let mut flags = 0u8;
    let mut bit = 8;
    while out.len() < plain_len {
        if bit == 8 {
            let Some(byte) = packed.next() else { break };
            flags = byte;
            bit = 0;
        }
        let literal = flags & (1 << bit) != 0;
        bit += 1;
        if literal {
            out.push(packed.next()?);
            continue;
        }
        let low = packed.next()?;
        let high = packed.next()?;
        let code = usize::from(u16::from_le_bytes([low, high]));
        let distance = code >> 4;
        let start = out.len().checked_sub(distance).filter(|_| distance > 0)?;
        for index in start..start + (code & 0xF) + 2 {
            out.push(out[index]);
        }
    }
    out.truncate(plain_len);
    (out.len() == plain_len).then_some(out)
}
