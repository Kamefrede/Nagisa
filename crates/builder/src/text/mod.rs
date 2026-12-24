//! The text pipeline: Steam's English lines into the Vita scripts.
//!
//! [`build`] reads the player's Vita scripts and Steam scenes, lines them up (`align`), writes
//! the English into every story script (`insert`), fits partial reveals to it (`reveal`), puts
//! the save labels into English (`labels`) and repacks `imgscr` into a rePatch folder.

pub mod align;
mod cues;
pub mod english;
#[cfg(test)]
mod golden;
pub mod insert;
pub mod labels;
pub mod overrides;
pub mod reveal;
pub mod speakers;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use font::Pro;
use psb::Script;
use reallive::Seen;
use translation::Translation;

use align::{Steam, align_all};
use insert::{InsertError, Report, Sources};
use labels::LabelError;
use overrides::OverrideError;
use speakers::Speakers;

use crate::split::Fit;
use crate::strings::SPEAKER_JOINER;

/// The script archive, as `imgscr.tbl` with its one data file `imgscr00.pak`.
pub const SCRIPTS: &str = "imgscr";
const PSB_MAGIC: [u8; 4] = [0x04, 0x18, 0x01, 0x00];

#[derive(Debug, thiserror::Error)]
pub enum TextError {
    #[error("couldn't read {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("couldn't write {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("{SCRIPTS}: {0}")]
    Archive(#[from] tblpak::Error),
    #[error("script {id:#x}: {source}")]
    Parse { id: u32, source: psb::ParseError },
    #[error("script {id:#x}: {source}")]
    Encode { id: u32, source: psb::EncodeError },
    #[error("Seen.txt: {0}")]
    Seen(#[from] reallive::Error),
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error(transparent)]
    Overrides(#[from] OverrideError),
    #[error(transparent)]
    Insert(#[from] InsertError),
    #[error(transparent)]
    Label(#[from] LabelError),
}

/// Every script of the Vita's `imgscr` archive, by archive ID. `vita` is the decrypted
/// `PCSG00415` folder.
///
/// # Errors
///
/// Fails when the archive or a script does not read.
pub fn read_scripts(vita: &Path) -> Result<Vec<(u32, Script)>, TextError> {
    let mut archive = tblpak::Archive::open(&vita.join(format!("{SCRIPTS}.tbl")))?;
    let entries = archive.table().entries().to_vec();
    let mut scripts = Vec::new();
    for entry in entries {
        let bytes = archive.read_entry(&entry)?;
        if !bytes.starts_with(&PSB_MAGIC) {
            continue;
        }
        let script = Script::parse(&bytes).map_err(|source| TextError::Parse {
            id: entry.id,
            source,
        })?;
        scripts.push((entry.id, script));
    }
    Ok(scripts)
}

/// Steam's scenes and `Gameexe.ini`'s speaker names. `steam` is the Steam CLANNAD folder.
///
/// # Errors
///
/// Fails when `Seen.txt` or `Gameexe.ini` does not read, or a scene does not walk.
pub fn read_steam(steam: &Path) -> Result<(Steam, Vec<(String, String)>), TextError> {
    let read = |name: &str| {
        let path = steam.join(name);
        fs::read(&path).map_err(|source| TextError::Read { path, source })
    };
    let seen = Seen::new(read("Seen.txt")?)?;
    let names = reallive::names(&read("Gameexe.ini")?);
    Ok((Steam::new(&seen, names.clone())?, names))
}

/// Every Vita script by archive ID, with Steam's English written into the story scripts and
/// every save label.
///
/// `pro` measures which messages split into boxes. `translation` holds the lines Steam lacks and
/// the save labels' dates.
///
/// # Errors
///
/// Fails when an input does not read, a story message has no English or a save label is
/// unknown.
pub fn english(
    vita: &Path,
    steam: &Path,
    pro: &Pro,
    translation: &Translation,
) -> Result<(Vec<(u32, Script)>, Report), TextError> {
    let mut scripts = read_scripts(vita)?;
    let (steam, names) = read_steam(steam)?;
    let aligned = align_all(&scripts, &steam);
    let mut report = insert::insert(
        &mut scripts,
        &aligned,
        &Sources {
            steam: &steam,
            speakers: &Speakers::new(&names, translation.system.get(SPEAKER_JOINER)?),
            overrides: &overrides::overrides(translation)?,
            boxes: &Fit::new(pro),
        },
    )?;
    report.save_labels = labels::translate(&mut scripts, steam.titles(), &translation.dates)?;
    Ok((scripts, report))
}

/// Encodes `scripts` into the new contents of the `imgscr` archive, by archive ID.
///
/// # Errors
///
/// Fails when a script does not encode.
pub fn encode(scripts: &[(u32, Script)]) -> Result<BTreeMap<u32, Vec<u8>>, TextError> {
    let mut changed = BTreeMap::new();
    for (id, script) in scripts {
        let bytes = script
            .to_bytes()
            .map_err(|source| TextError::Encode { id: *id, source })?;
        changed.insert(*id, bytes);
    }
    Ok(changed)
}
