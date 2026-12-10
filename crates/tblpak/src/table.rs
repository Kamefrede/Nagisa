use crate::{BLOCK_LEN, Error};

/// Index header length. The header is little-endian:
/// u16 magic, u16 header length, u32 entry count, u16 block length, u16 1, u32 0xFF, u32 pak ID,
/// then zeros.
const HEADER_LEN: u16 = 0x20;
const MAGIC: u16 = 0x0150;
const UNKNOWN_ONE: u16 = 1;
const UNKNOWN_FF: u32 = 0xFF;

/// Each entry is a 77-bit big-endian record: ID, pak number, block offset, size.
const ENTRY_BITS: usize = 77;
const ID_BITS: u32 = 28;
const PAK_BITS: u32 = 4;
const BLOCK_BITS: u32 = 20;
const SIZE_BITS: u32 = 25;

/// Where one file of the archive lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// The 28-bit asset ID.
    pub id: u32,
    /// The pak number: entry data lives in `<stem><pak:02>.pak`.
    pub pak: u8,
    /// Byte offset inside the pak, a multiple of [`BLOCK_LEN`].
    pub offset: u64,
    /// File length in bytes, without padding.
    pub size: u32,
}

/// A parsed `.tbl` index. Entries are sorted by ID, as the engine expects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The archive's ID, repeated in every pak header.
    pub pak_id: u32,
    entries: Vec<Entry>,
}

impl Table {
    /// Builds an index, sorting the entries by ID.
    ///
    /// # Errors
    ///
    /// Fails when an ID repeats or a field doesn't fit its bit width.
    pub fn new(pak_id: u32, mut entries: Vec<Entry>) -> Result<Self, Error> {
        entries.sort_unstable_by_key(|entry| entry.id);
        if let Some(pair) = entries.windows(2).find(|pair| pair[0].id == pair[1].id) {
            return Err(Error::DuplicateId(pair[0].id));
        }
        for entry in &entries {
            check_fits(entry)?;
        }
        Ok(Self { pak_id, entries })
    }

    /// Parses a `.tbl` file.
    ///
    /// # Errors
    ///
    /// Fails on an unknown header, a truncated entry list or IDs out of order.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let header_len = usize::from(HEADER_LEN);
        if bytes.len() < header_len {
            return Err(Error::Truncated {
                expected: header_len,
                actual: bytes.len(),
            });
        }
        let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let u32_at = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let expect = |field: &'static str, value: u32, expected: u32| {
            if value == expected {
                Ok(())
            } else {
                Err(Error::UnsupportedHeader {
                    field,
                    value,
                    expected,
                })
            }
        };
        expect("magic", u16_at(0).into(), MAGIC.into())?;
        expect("header length", u16_at(2).into(), HEADER_LEN.into())?;
        expect("block length", u16_at(8).into(), BLOCK_LEN.into())?;
        expect("unknown u16 at 0xA", u16_at(10).into(), UNKNOWN_ONE.into())?;
        expect("unknown u32 at 0xC", u32_at(12), UNKNOWN_FF)?;
        let count = u32_at(4) as usize;
        let pak_id = u32_at(16);

        let expected = count
            .checked_mul(ENTRY_BITS)
            .map_or(usize::MAX, |bits| header_len + bits.div_ceil(8));
        if bytes.len() < expected {
            return Err(Error::Truncated {
                expected,
                actual: bytes.len(),
            });
        }

        let mut bits = BitReader::new(&bytes[header_len..]);
        let mut entries = Vec::with_capacity(count);
        for index in 0..count {
            let id = bits.read(ID_BITS);
            let pak = bits.read(PAK_BITS);
            let block = bits.read(BLOCK_BITS);
            let size = bits.read(SIZE_BITS);
            if entries.last().is_some_and(|last: &Entry| last.id >= id) {
                return Err(Error::Unsorted(index));
            }
            entries.push(Entry {
                id,
                pak: u8::try_from(pak).unwrap_or(u8::MAX),
                offset: u64::from(block) * u64::from(BLOCK_LEN),
                size,
            });
        }
        Ok(Self { pak_id, entries })
    }

    /// Serialises the index.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let header_len = usize::from(HEADER_LEN);
        let count = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let mut out =
            Vec::with_capacity(header_len + (self.entries.len() * ENTRY_BITS).div_ceil(8));
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&HEADER_LEN.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&BLOCK_LEN.to_le_bytes());
        out.extend_from_slice(&UNKNOWN_ONE.to_le_bytes());
        out.extend_from_slice(&UNKNOWN_FF.to_le_bytes());
        out.extend_from_slice(&self.pak_id.to_le_bytes());
        out.resize(header_len, 0);

        let mut bits = BitWriter::new(out);
        for entry in &self.entries {
            let block = u32::try_from(entry.offset / u64::from(BLOCK_LEN)).unwrap_or(u32::MAX);
            bits.write(entry.id, ID_BITS);
            bits.write(entry.pak.into(), PAK_BITS);
            bits.write(block, BLOCK_BITS);
            bits.write(entry.size, SIZE_BITS);
        }
        bits.finish()
    }

    /// Entries sorted by ID.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Entries in the order their data sits in the paks. Repacking in this order reproduces the
    /// original layout.
    #[must_use]
    pub fn in_storage_order(&self) -> Vec<Entry> {
        let mut entries = self.entries.clone();
        entries.sort_unstable_by_key(|entry| (entry.pak, entry.offset));
        entries
    }

    /// The entry with this ID.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Entry> {
        self.entries
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()
            .map(|index| &self.entries[index])
    }
}

/// Checks that an entry fits the bit widths of an index record. Pak numbers come from parsed
/// records or from the writer, which only writes pak 0.
pub fn check_fits(entry: &Entry) -> Result<(), Error> {
    if entry.id >> ID_BITS != 0 {
        return Err(Error::IdOutOfRange(entry.id));
    }
    if entry.size >> SIZE_BITS != 0 {
        return Err(Error::FileTooLarge {
            id: entry.id,
            size: entry.size as usize,
        });
    }
    if (entry.offset / u64::from(BLOCK_LEN)) >> BLOCK_BITS != 0 {
        return Err(Error::PakFull(entry.id));
    }
    Ok(())
}

/// Reads big-endian bit fields of up to 32 bits. The caller checks the length up front.
struct BitReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> BitReader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn read(&mut self, width: u32) -> u32 {
        let mut value = 0;
        for _ in 0..width {
            let byte = self.bytes[self.position / 8];
            let bit = (byte >> (7 - self.position % 8)) & 1;
            value = value << 1 | u32::from(bit);
            self.position += 1;
        }
        value
    }
}

/// Appends big-endian bit fields, zero-padding the last byte.
struct BitWriter {
    out: Vec<u8>,
    pending: u8,
    filled: u32,
}

impl BitWriter {
    const fn new(out: Vec<u8>) -> Self {
        Self {
            out,
            pending: 0,
            filled: 0,
        }
    }

    fn write(&mut self, value: u32, width: u32) {
        for shift in (0..width).rev() {
            let bit = u8::from(value >> shift & 1 == 1);
            self.pending = self.pending << 1 | bit;
            self.filled += 1;
            if self.filled == 8 {
                self.out.push(self.pending);
                self.pending = 0;
                self.filled = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.filled > 0 {
            self.out.push(self.pending << (8 - self.filled));
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_round_trip_through_the_bitstream() {
        let entries = vec![
            Entry {
                id: 0x0FFF_FFFF,
                pak: 15,
                offset: 0xF_FFFF * u64::from(BLOCK_LEN),
                size: 0x1FF_FFFF,
            },
            Entry {
                id: 3,
                pak: 0,
                offset: u64::from(BLOCK_LEN),
                size: 1,
            },
        ];
        let table = Table::new(0xDEAD_BEEF, entries).unwrap();
        let bytes = table.to_bytes();
        assert_eq!(
            bytes.len(),
            usize::from(HEADER_LEN) + (2 * ENTRY_BITS).div_ceil(8)
        );
        let parsed = Table::parse(&bytes).unwrap();
        assert_eq!(parsed, table);
        assert_eq!(parsed.entries()[0].id, 3);
        assert_eq!(parsed.get(0x0FFF_FFFF).unwrap().pak, 15);
    }

    #[test]
    fn rejects_out_of_range_fields() {
        let entry = |id, offset| Entry {
            id,
            pak: 0,
            offset,
            size: 0,
        };
        assert!(matches!(
            Table::new(0, vec![entry(1 << 28, 0)]),
            Err(Error::IdOutOfRange(_))
        ));
        assert!(matches!(
            Table::new(0, vec![entry(1, (1 << 20) * u64::from(BLOCK_LEN))]),
            Err(Error::PakFull(1))
        ));
        assert!(matches!(
            Table::new(0, vec![entry(1, 0), entry(1, 0)]),
            Err(Error::DuplicateId(1))
        ));
    }
}
