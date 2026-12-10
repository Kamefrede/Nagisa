//! Repacking the Vita's `.tbl`/`.pak` archives into the rePatch folder.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum RepackError {
    #[error("{name}: {source}")]
    Archive {
        name: &'static str,
        source: tblpak::Error,
    },
    #[error("couldn't write {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
}

/// Writes the Vita's archive `name` (`<name>.tbl` with `<name>00.pak`) into `out`, with the files
/// in `changed` replaced. Files of `changed` the archive lacks are added.
///
/// # Errors
///
/// Fails when the archive does not read or the output does not write.
pub fn repack(
    vita: &Path,
    name: &'static str,
    changed: &BTreeMap<u32, Vec<u8>>,
    out: &Path,
) -> Result<(), RepackError> {
    let archive_error = |source| RepackError::Archive { name, source };
    let mut archive =
        tblpak::Archive::open(&vita.join(format!("{name}.tbl"))).map_err(archive_error)?;
    fs::create_dir_all(out).map_err(|source| RepackError::Write {
        path: out.to_owned(),
        source,
    })?;
    let pak_path = out.join(format!("{name}00.pak"));
    let pak = File::create(&pak_path).map_err(|source| RepackError::Write {
        path: pak_path,
        source,
    })?;
    let mut writer =
        tblpak::Writer::new(BufWriter::new(pak), archive.table().pak_id).map_err(archive_error)?;
    for entry in archive.table().in_storage_order() {
        let bytes = match changed.get(&entry.id) {
            Some(bytes) => bytes.clone(),
            None => archive.read_entry(&entry).map_err(archive_error)?,
        };
        writer.add(entry.id, &bytes).map_err(archive_error)?;
    }
    for (&id, bytes) in changed {
        if archive.table().get(id).is_none() {
            writer.add(id, bytes).map_err(archive_error)?;
        }
    }
    let (_, tbl) = writer.finish().map_err(archive_error)?;
    let tbl_path = out.join(format!("{name}.tbl"));
    fs::write(&tbl_path, tbl).map_err(|source| RepackError::Write {
        path: tbl_path,
        source,
    })
}
