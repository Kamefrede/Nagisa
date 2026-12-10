use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::{Entry, Error, Table};

/// A `.tbl` index and its open pak files.
#[derive(Debug)]
pub struct Archive {
    table: Table,
    paks: BTreeMap<u8, (PathBuf, File)>,
}

impl Archive {
    /// Opens `X.tbl` and every `XNN.pak` beside it that the index refers to.
    ///
    /// # Errors
    ///
    /// Fails when a file can't be read or the index doesn't parse.
    pub fn open(tbl: &Path) -> Result<Self, Error> {
        let bytes = std::fs::read(tbl).map_err(|source| Error::Io {
            path: tbl.to_owned(),
            source,
        })?;
        let table = Table::parse(&bytes)?;
        let mut paks = BTreeMap::new();
        for entry in table.entries() {
            if paks.contains_key(&entry.pak) {
                continue;
            }
            let path = pak_path(tbl, entry.pak);
            let file = File::open(&path).map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?;
            paks.insert(entry.pak, (path, file));
        }
        Ok(Self { table, paks })
    }

    /// The parsed index.
    #[must_use]
    pub const fn table(&self) -> &Table {
        &self.table
    }

    /// Reads the file with this ID.
    ///
    /// # Errors
    ///
    /// Fails when the ID is unknown or the pak can't be read.
    pub fn read(&mut self, id: u32) -> Result<Vec<u8>, Error> {
        let entry = *self.table.get(id).ok_or(Error::UnknownId(id))?;
        self.read_entry(&entry)
    }

    /// Reads the data an entry points at.
    ///
    /// # Errors
    ///
    /// Fails when the entry names a pak the archive lacks or the pak can't be read.
    pub fn read_entry(&mut self, entry: &Entry) -> Result<Vec<u8>, Error> {
        let (path, file) = self.paks.get_mut(&entry.pak).ok_or(Error::MissingPak {
            id: entry.id,
            pak: entry.pak,
        })?;
        let io = |source| Error::Io {
            path: path.clone(),
            source,
        };
        let mut data = vec![0; entry.size as usize];
        file.seek(SeekFrom::Start(entry.offset)).map_err(io)?;
        file.read_exact(&mut data).map_err(io)?;
        Ok(data)
    }
}

/// `dir/imgcg.tbl` with pak 0 is `dir/imgcg00.pak`.
fn pak_path(tbl: &Path, pak: u8) -> PathBuf {
    let stem = tbl.file_stem().unwrap_or_default().to_string_lossy();
    tbl.with_file_name(format!("{stem}{pak:02}.pak"))
}
