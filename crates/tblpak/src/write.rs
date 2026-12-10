use std::io::Write;

use crate::table::check_fits;
use crate::{BLOCK_LEN, Entry, Error, Table};

/// The pak header: magic, the archive's pak ID, then zeros up to the first block.
const PAK_MAGIC: [u8; 4] = [0x44, 0x01, 0x10, 0x00];
const ZEROS: [u8; BLOCK_LEN as usize] = [0; BLOCK_LEN as usize];

/// Streams files into a new pak 0 and builds the matching index.
///
/// Files land in the pak in the order they are added. The index lists them by ID.
#[derive(Debug)]
pub struct Writer<W: Write> {
    pak: W,
    pak_id: u32,
    entries: Vec<Entry>,
    offset: u64,
}

impl<W: Write> Writer<W> {
    /// Writes the pak header.
    ///
    /// # Errors
    ///
    /// Fails when the pak can't be written.
    pub fn new(mut pak: W, pak_id: u32) -> Result<Self, Error> {
        let mut header = ZEROS;
        header[..4].copy_from_slice(&PAK_MAGIC);
        header[4..8].copy_from_slice(&pak_id.to_le_bytes());
        pak.write_all(&header).map_err(Error::Write)?;
        Ok(Self {
            pak,
            pak_id,
            entries: Vec::new(),
            offset: u64::from(BLOCK_LEN),
        })
    }

    /// Appends a file, padded with zeros to the next block.
    ///
    /// # Errors
    ///
    /// Fails when the ID, size or offset doesn't fit the index, or the pak can't be written.
    pub fn add(&mut self, id: u32, data: &[u8]) -> Result<(), Error> {
        let size = u32::try_from(data.len()).map_err(|_| Error::FileTooLarge {
            id,
            size: data.len(),
        })?;
        let entry = Entry {
            id,
            pak: 0,
            offset: self.offset,
            size,
        };
        check_fits(&entry)?;
        let padding = data.len().next_multiple_of(BLOCK_LEN.into()) - data.len();
        self.pak.write_all(data).map_err(Error::Write)?;
        self.pak
            .write_all(&ZEROS[..padding])
            .map_err(Error::Write)?;
        self.offset += (data.len() + padding) as u64;
        self.entries.push(entry);
        Ok(())
    }

    /// Flushes the pak and returns it with the serialised index.
    ///
    /// # Errors
    ///
    /// Fails when an ID was added twice or the pak can't be flushed.
    pub fn finish(mut self) -> Result<(W, Vec<u8>), Error> {
        self.pak.flush().map_err(Error::Write)?;
        let table = Table::new(self.pak_id, self.entries)?;
        Ok((self.pak, table.to_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_files_read_back_by_id() {
        let files: [(u32, Vec<u8>); 3] = [
            (0x0AB_CDEF, vec![7; 0x801]),
            (0x12, b"hello".to_vec()),
            (0x0FF_FFFF, Vec::new()),
        ];
        let mut writer = Writer::new(Vec::new(), 0x1CFD_E7F3).unwrap();
        for (id, data) in &files {
            writer.add(*id, data).unwrap();
        }
        let (pak, tbl) = writer.finish().unwrap();
        assert_eq!(pak.len(), 0x800 + 0x1000 + 0x800);
        assert_eq!(&pak[..8], &[0x44, 0x01, 0x10, 0x00, 0xF3, 0xE7, 0xFD, 0x1C]);

        let table = Table::parse(&tbl).unwrap();
        assert_eq!(table.pak_id, 0x1CFD_E7F3);
        let ids: Vec<u32> = table.entries().iter().map(|entry| entry.id).collect();
        assert_eq!(ids, [0x12, 0x0AB_CDEF, 0x0FF_FFFF]);
        let stored: Vec<u32> = table
            .in_storage_order()
            .iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(stored, files.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        for (id, data) in &files {
            let entry = table.get(*id).unwrap();
            let start = usize::try_from(entry.offset).unwrap();
            assert_eq!(&pak[start..start + data.len()], data.as_slice());
        }
    }

    #[test]
    fn rejects_a_repeated_id() {
        let mut writer = Writer::new(Vec::new(), 0).unwrap();
        writer.add(5, b"a").unwrap();
        writer.add(5, b"b").unwrap();
        assert!(matches!(writer.finish(), Err(Error::DuplicateId(5))));
    }
}
