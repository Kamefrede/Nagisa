//! The Dangopedia's entries, from Steam's `dat/dangopedia.dbs`.
//!
//! A `.dbs` file is a `RealLive` database: a `u32` text flag (0 for Shift-JIS), then dwords
//! under the XOR key [`FILE_KEY`], holding an LZ block. The unpacked table is under one of two
//! more dword keys per dword, picked by [`KEY_PATTERN`]. The keys and the pattern are those of
//! yanhua0518's `GALgameScriptTools` (`SiglusEngine/Decryption.cpp`, `decrypt3`), also posted in
//! the Fuwanovel forum's `RealLive` and `SiglusEngine` threads. This reader is written from the
//! format alone.
//!
//! The table starts with seven `u32`s: its size, the row count, the column count, and the
//! offsets of the row IDs, the column formats, the cells and the text. A column is `S` (a string
//! offset into the text) or `V` (an integer). The last row is an `EOL` marker.

use encoding_rs::SHIFT_JIS;

use crate::{Error, lz};

/// The dword key over the whole file after its first `u32`.
const FILE_KEY: u32 = 0x89F4_622D;
/// The two dword keys of the unpacked table.
const TABLE_KEYS: [u32; 2] = [0x7190_C70E, 0x499B_F135];
/// Which of [`TABLE_KEYS`] each dword of the unpacked table takes, repeating every 80 dwords.
const KEY_PATTERN: [u8; 80] = [
    0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0, 0, 1, 1,
    0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1, 1,
    1, 1, 1, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0, 0, 1,
];
/// The LZ block's compressed and unpacked lengths.
const BLOCK_HEADER: usize = 8;
const TABLE_HEADER: usize = 7 * 4;
const STRING: u32 = b'S' as u32;
const INTEGER: u32 = b'V' as u32;
/// The Dangopedia's columns: term, description, scene and number.
const COLUMNS: [u32; 4] = [STRING, STRING, INTEGER, INTEGER];
const END_OF_TABLE: &str = "EOL";

/// One Dangopedia entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The number `farcall_with(9820, 4, id)` unlocks the entry by.
    pub id: i32,
    pub term: String,
    pub description: String,
    /// The Steam scene and line number the entry belongs to, 0 for none.
    pub scene: i32,
    pub number: i32,
}

/// Reads the entries of `dangopedia.dbs`, without its end marker.
///
/// # Errors
///
/// Fails when the file is not a Shift-JIS database with the Dangopedia's four columns, or its
/// data is damaged.
pub fn dangopedia(dbs: &[u8]) -> Result<Vec<Entry>, Error> {
    let table = unpack(dbs)?;
    let field = |index: usize| u32_at(&table, index * 4).ok_or(Error::Database("short header"));
    let rows = field(1)? as usize;
    let columns = field(2)? as usize;
    let (ids_at, formats_at, cells_at, text_at) = (
        field(3)? as usize,
        field(4)? as usize,
        field(5)? as usize,
        field(6)? as usize,
    );
    let formats: Option<Vec<u32>> = (0..columns)
        .map(|column| u32_at(&table, formats_at + column * 8 + 4))
        .collect();
    if formats.as_deref() != Some(&COLUMNS[..]) {
        return Err(Error::Database("not the Dangopedia's columns"));
    }
    let cell = |row: usize, column: usize| {
        u32_at(&table, cells_at + (row * columns + column) * 4)
            .ok_or(Error::Database("a cell lies outside the table"))
    };
    let string = |row: usize, column: usize| {
        let start = text_at + cell(row, column)? as usize;
        let bytes = table
            .get(start..)
            .and_then(|rest| Some(&rest[..rest.iter().position(|&byte| byte == 0)?]))
            .ok_or(Error::Database("a string lies outside the table"))?;
        Ok(SHIFT_JIS.decode_without_bom_handling(bytes).0.into_owned())
    };
    let integer = |row: usize, column: usize| cell(row, column).map(u32::cast_signed);

    let mut entries = Vec::with_capacity(rows);
    for row in 0..rows {
        let id = u32_at(&table, ids_at + row * 4)
            .ok_or(Error::Database("a row ID lies outside the table"))?
            .cast_signed();
        let term = string(row, 0)?;
        if term == END_OF_TABLE {
            return Ok(entries);
        }
        entries.push(Entry {
            id,
            term,
            description: string(row, 1)?,
            scene: integer(row, 2)?,
            number: integer(row, 3)?,
        });
    }
    Err(Error::Database("the table has no end marker"))
}

/// Strips both XOR layers and the LZ packing.
fn unpack(dbs: &[u8]) -> Result<Vec<u8>, Error> {
    let (flag, body) = dbs
        .split_first_chunk::<4>()
        .ok_or(Error::Database("no header"))?;
    if *flag != [0; 4] {
        return Err(Error::Database("the text is not Shift-JIS"));
    }
    let block: Vec<u8> = body
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|word| (u32::from_le_bytes(*word) ^ FILE_KEY).to_le_bytes())
        .collect();
    let plain_len = u32_at(&block, 4).ok_or(Error::Database("no block header"))? as usize;
    let packed = block.iter().skip(BLOCK_HEADER).copied();
    let mut table =
        lz::decompress(packed, plain_len).ok_or(Error::Database("compressed data is damaged"))?;
    for (index, byte) in table.iter_mut().enumerate() {
        let key = TABLE_KEYS[usize::from(KEY_PATTERN[(index / 4) % KEY_PATTERN.len()])];
        *byte ^= key.to_le_bytes()[index % 4];
    }
    if table.len() < TABLE_HEADER {
        return Err(Error::Database("short header"));
    }
    Ok(table)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(word.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(table: &mut Vec<u8>, value: u32) {
        table.extend_from_slice(&value.to_le_bytes());
    }

    /// Builds a `.dbs` with Dangopedia columns, the text packed as LZ literals.
    fn dbs(rows: &[(u32, &str, &str, u32, u32)]) -> Vec<u8> {
        let mut text = Vec::new();
        let mut cells = Vec::new();
        for &(_, term, description, scene, number) in rows {
            for string in [term, description] {
                cells.push(u32::try_from(text.len()).unwrap());
                text.extend_from_slice(&SHIFT_JIS.encode(string).0);
                text.push(0);
            }
            cells.extend([scene, number]);
        }
        let count = u32::try_from(rows.len()).unwrap();
        let ids_at = u32::try_from(TABLE_HEADER).unwrap();
        let formats_at = ids_at + 4 * count;
        let cells_at = formats_at + 8 * 4;
        let text_at = cells_at + 4 * u32::try_from(cells.len()).unwrap();
        let mut table = Vec::new();
        let size = text_at + u32::try_from(text.len()).unwrap();
        for value in [size, count, 4, ids_at, formats_at, cells_at, text_at] {
            push(&mut table, value);
        }
        for &(id, ..) in rows {
            push(&mut table, id);
        }
        for (column, format) in (0..).zip(COLUMNS) {
            push(&mut table, column);
            push(&mut table, format);
        }
        for cell in cells {
            push(&mut table, cell);
        }
        table.extend_from_slice(&text);
        for (index, byte) in table.iter_mut().enumerate() {
            let key = TABLE_KEYS[usize::from(KEY_PATTERN[(index / 4) % KEY_PATTERN.len()])];
            *byte ^= key.to_le_bytes()[index % 4];
        }

        let mut block = vec![0; BLOCK_HEADER];
        for chunk in table.chunks(8) {
            block.push(u8::MAX >> (8 - chunk.len()));
            block.extend_from_slice(chunk);
        }
        let packed_len = u32::try_from(block.len()).unwrap();
        block[..4].copy_from_slice(&packed_len.to_le_bytes());
        block[4..8].copy_from_slice(&size.to_le_bytes());
        block.resize(block.len().next_multiple_of(4), 0);
        let mut file = vec![0; 4];
        for word in block.as_chunks::<4>().0 {
            push(&mut file, u32::from_le_bytes(*word) ^ FILE_KEY);
        }
        file
    }

    #[test]
    fn reads_entries_up_to_the_end_marker() {
        let file = dbs(&[
            (0, "団子", "first", 415, 12),
            (1, "term", "second", 0, 0),
            (2, END_OF_TABLE, "", 0, 0),
        ]);
        let entries = dangopedia(&file).unwrap();
        assert_eq!(
            entries,
            [
                Entry {
                    id: 0,
                    term: "団子".to_owned(),
                    description: "first".to_owned(),
                    scene: 415,
                    number: 12,
                },
                Entry {
                    id: 1,
                    term: "term".to_owned(),
                    description: "second".to_owned(),
                    scene: 0,
                    number: 0,
                },
            ]
        );
    }

    #[test]
    fn rejects_a_table_without_its_end_marker() {
        let file = dbs(&[(0, "term", "text", 0, 0)]);
        assert!(matches!(dangopedia(&file), Err(Error::Database(_))));
    }

    #[test]
    fn rejects_utf16_text() {
        let mut file = dbs(&[(0, END_OF_TABLE, "", 0, 0)]);
        file[0] = 1;
        assert!(matches!(dangopedia(&file), Err(Error::Database(_))));
    }
}
