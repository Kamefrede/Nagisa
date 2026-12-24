//! Builds the patch's assets from the player's Vita game and Steam release.

pub mod archive;
pub mod dango;
pub mod eboot;
pub mod fonts;
pub mod names;
pub mod split;
pub mod strings;
pub mod text;
pub mod wrap;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use dango::DangoError;
use eboot::EbootError;
use fonts::FontError;
use names::ClashError;
use reallive::Seen;
use split::{Split, SplitError};
use strings::SPEAKER_JOINER;
use text::TextError;
use text::insert::Report;
use translation::Translation;
use wrap::choice::ChoiceError;
use wrap::plate::PlateError;

/// Steam's Dangopedia database, relative to the Steam folder.
pub const DANGOPEDIA: &str = "dat/dangopedia.dbs";

/// The longest name the name entry screen takes.
pub const NAME_MAX: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error(transparent)]
    Text(#[from] TextError),
    #[error(transparent)]
    Eboot(#[from] EbootError),
    #[error(transparent)]
    Font(#[from] FontError),
    #[error(transparent)]
    Dango(#[from] DangoError),
    #[error("couldn't read dangopedia.dbs: {0}")]
    Dangopedia(reallive::Error),
    #[error("name clashes: {0}")]
    Clashes(#[from] ClashError),
    #[error("couldn't split a long message into boxes: {0}")]
    Split(#[from] SplitError),
    #[error(transparent)]
    Choice(#[from] ChoiceError),
    #[error(transparent)]
    Plate(#[from] PlateError),
    #[error("couldn't read {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("couldn't write {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
}

/// What a build made, for the patcher and for review.
#[derive(Debug)]
pub struct Built {
    /// New archive contents by archive name, then by ID: the scripts in `imgscr` and the fonts
    /// in `imgsys`. The patcher adds its images and repacks each archive once.
    pub archives: BTreeMap<&'static str, BTreeMap<u32, Vec<u8>>>,
    pub text: Report,
    /// Story messages that show over several boxes.
    pub splits: Vec<Split>,
}

/// Builds the English text, fonts and game code, writing `eboot.bin` into `out`.
///
/// The inputs are the decrypted Vita game `vita`, the Steam CLANNAD folder `steam` and the
/// player's `NoNpDrm` license (`work.bin` or `.rif`). `translation` holds the text Steam lacks.
/// `out` is the rePatch folder's `PCSG00415`. The archive contents come back in
/// [`Built::archives`].
///
/// # Errors
///
/// Fails when an input does not read, the license does not decrypt the eboot, a story message
/// does not split into boxes that fit the message window, a choice does not fit the screen
/// (`wrap::choice`), a speaker plate keeps Japanese or does not fit its tab or the save preview (`wrap::plate`), or
/// an output does not write.
pub fn build(
    vita: &Path,
    steam: &Path,
    license: &Path,
    translation: &Translation,
    out: &Path,
) -> Result<Built, BuildError> {
    let read = |path: PathBuf| fs::read(&path).map_err(|source| BuildError::Read { path, source });
    let fonts = fonts::build(vita, fonts::SHADOW)?;
    let (mut scripts, text) = text::english(vita, steam, &fonts.merged, translation)?;
    let splits = split::split(&mut scripts, &fonts.merged)?;
    let longest = vec![wrap::widest_letter(&fonts.merged); NAME_MAX];
    let longest_names = wrap::widest_names(&longest, &fonts.merged);
    for choice in wrap::choice::choices(&scripts, &fonts.merged, longest_names) {
        choice.check()?;
    }
    let joiner = translation.system.get(SPEAKER_JOINER)?;
    for plate in wrap::plate::plates(&scripts, joiner) {
        plate.check(&fonts.merged, longest_names)?;
    }
    wrap::plate::check_labels(&scripts, &fonts.merged)?;
    let encoded = text::encode(&scripts)?;

    let seen = Seen::new(read(steam.join("Seen.txt"))?).map_err(ClashError::from)?;
    let clashes = names::clashes(&seen)?;
    let entries =
        reallive::dangopedia(&read(steam.join(DANGOPEDIA))?).map_err(BuildError::Dangopedia)?;
    let dangopedia = dango::data(&entries, &text.unlocks, &fonts.merged)?;
    let signed = eboot::patch(
        &read(vita.join("eboot.bin"))?,
        &read(license.to_owned())?,
        &clashes,
        &dangopedia,
        &translation.system,
    )?;
    let eboot_path = out.join("eboot.bin");
    fs::write(&eboot_path, signed).map_err(|source| BuildError::Write {
        path: eboot_path,
        source,
    })?;

    Ok(Built {
        archives: BTreeMap::from([(text::SCRIPTS, encoded), ("imgsys", fonts.files)]),
        text,
        splits,
    })
}
