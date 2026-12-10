//! Prototype engine `.tbl`/`.pak` archive pairs, as the CLANNAD Vita release ships them.
//!
//! A `.tbl` file indexes one or more `NN.pak` data files. The index has no file names: each entry
//! holds a 28-bit ID (a hash of the asset name), a pak number, a block offset and a size. Files sit
//! in the paks uncompressed, each padded with zeros to the next 0x800-byte block.
//!
//! [`Table`] parses and serialises the index. [`Archive`] reads entries from a `.tbl` and its paks
//! on disk. [`Writer`] streams a new pak and builds the matching index, so entries may grow or
//! shrink freely. [`path_id`] gives the ID an asset path files under.

mod archive;
mod name;
mod table;
mod write;

pub use archive::Archive;
pub use name::path_id;
pub use table::{Entry, Table};
pub use write::Writer;

/// Data alignment inside a pak, and the unit of an entry's block offset.
pub const BLOCK_LEN: u16 = 0x800;

/// Errors from reading or writing an archive.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("couldn't write the pak: {0}")]
    Write(#[source] std::io::Error),
    #[error("the index is {actual} bytes, but its header needs {expected}")]
    Truncated { expected: usize, actual: usize },
    #[error("index header field {field} is {value:#x}, expected {expected:#x}")]
    UnsupportedHeader {
        field: &'static str,
        value: u32,
        expected: u32,
    },
    #[error("the index lists IDs out of order at entry {0}")]
    Unsorted(usize),
    #[error("the archive lists file ID {0:#x} twice")]
    DuplicateId(u32),
    #[error("the archive has no file with ID {0:#x}")]
    UnknownId(u32),
    #[error("file ID {0:#x} does not fit 28 bits")]
    IdOutOfRange(u32),
    #[error("file {id:#x} is {size} bytes, more than the 25-bit size field holds")]
    FileTooLarge { id: u32, size: usize },
    #[error("file {0:#x} would start past the 20-bit block offset limit of a pak")]
    PakFull(u32),
    #[error("entry {id:#x} points at pak {pak}, which the archive does not have")]
    MissingPak { id: u32, pak: u8 },
}
