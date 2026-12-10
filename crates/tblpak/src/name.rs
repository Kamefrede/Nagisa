//! Asset IDs from asset paths, as the engine computes them (`0x810371f0` in the eboot).

/// The CRC-32 polynomial, reflected.
const POLYNOMIAL: u32 = 0xEDB8_8320;
/// The CRC's starting value: the `0xFF` field of every index header.
const SEED: u32 = 0xFF;
const ID_MASK: u32 = (1 << 28) - 1;

const TABLE: [u32; 256] = table();

const fn table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut byte: u32 = 0;
    while byte < 256 {
        let mut crc = byte;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ POLYNOMIAL
            };
            bit += 1;
        }
        table[byte as usize] = crc;
        byte += 1;
    }
    table
}

const fn is_lead_byte(byte: u8) -> bool {
    matches!(byte, 0x81..=0x9F | 0xE0..=0xEF)
}

/// The 28-bit ID an archive files `path` under, such as `SYSCGVITA/dango_page.pt2`.
///
/// The engine upper-cases ASCII letters, reads `\` as `/` and takes Shift-JIS characters as they
/// are. Then it runs a CRC-32 without the final inversion from [`SEED`], and keeps 28 bits. The
/// index header also names a rotation, which is 0 in every header this crate reads.
#[must_use]
pub fn path_id(path: &[u8]) -> u32 {
    let mut crc = SEED;
    let mut bytes = path.iter().copied();
    while let Some(byte) = bytes.next() {
        let units = if is_lead_byte(byte) {
            [Some(byte), bytes.next()]
        } else if byte == b'\\' {
            [Some(b'/'), None]
        } else {
            [Some(byte.to_ascii_uppercase()), None]
        };
        for unit in units.into_iter().flatten() {
            crc = TABLE[usize::from(crc.to_le_bytes()[0] ^ unit)] ^ (crc >> 8);
        }
    }
    crc & ID_MASK
}

#[cfg(test)]
mod tests {
    use super::path_id;

    #[test]
    fn matches_the_ids_the_eboot_looks_up() {
        assert_eq!(path_id(b"SYSCGVITA/cnf_auto.pt2"), 0x417_4fe8);
        assert_eq!(path_id(b"SYSCGVITA/backlog.pt2"), 0xdfa_02bd);
        assert_eq!(path_id(b"SYSCGVITA/autosave.pt2"), 0x017_b67d);
    }

    #[test]
    fn folds_case_and_backslashes() {
        assert_eq!(
            path_id(b"syscgvita\\CNF_AUTO.PT2"),
            path_id(b"SYSCGVITA/cnf_auto.pt2")
        );
    }

    #[test]
    fn keeps_shift_jis_trail_bytes() {
        // The trail byte 0x5C of `表` is not a separator.
        assert_ne!(path_id(b"\x95\x5c"), path_id(b"\x95/"));
    }
}
