//! The text pipeline: Steam's lines, or a translation of them, into the Vita scripts.
//!
//! [`insert_all`] reads the player's Vita scripts and Steam scenes, lines them up (`align`),
//! writes the new text into every story script (`insert`) and translates the save labels
//! (`labels`). Once the font for that text is built, [`Inserted::fit_reveals`] fits the partial
//! reveals to it (`reveal`). [`encode`] gives the new contents of `imgscr`.

pub mod align;
mod cues;
pub mod english;
#[cfg(test)]
mod golden;
pub mod insert;
pub mod labels;
pub mod overrides;
pub mod reveal;
pub mod seen;
pub mod speakers;
pub mod translated;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use font::Pro;
use psb::Script;
use reallive::Seen;
use translation::{Place, Problem, Translation};

use align::{Steam, TEST_SCRIPTS, align_all};
use english::Honorifics;
use insert::{InsertError, Report, Sources};
use labels::LabelError;
use overrides::OverrideError;
use seen::SeenText;
use speakers::Speakers;

use crate::charset::Charset;
use crate::split::Fit;
use crate::strings::{HONORIFICS, SPEAKER_JOINER};
use crate::wrap::FixedNames;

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
    #[error("script {script:#x}: {source}")]
    Reveal {
        script: u32,
        source: psb::StringError,
    },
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

/// Steam's scenes, with the text of `translation`'s own `Seen.txt` when it has one, and
/// `Gameexe.ini`'s speaker names. `steam` is the Steam CLANNAD folder.
///
/// A scene of the translated script that is damaged or has other lines than Steam's stays English
/// and is one of `problems`.
///
/// # Errors
///
/// Fails when a file does not read, or a scene of Steam's `Seen.txt` does not walk.
pub fn read_steam(
    steam: &Path,
    translation: &Translation,
    problems: &mut Vec<Problem>,
) -> Result<(Steam, Vec<(String, String)>), TextError> {
    let read = |path: PathBuf| fs::read(&path).map_err(|source| TextError::Read { path, source });
    let seen = Seen::new(read(steam.join("Seen.txt"))?)?;
    let names = reallive::names(&read(steam.join("Gameexe.ini"))?);
    let original = SeenText::new(&seen)?;
    let translated = match &translation.seen {
        Some(path) => match Seen::new(read(path.clone())?) {
            Ok(seen) => {
                let mut translated = read_translated(&seen, &original, problems);
                translated.replace_characters(&translation.characters);
                Some(translated)
            }
            Err(error) => {
                let what = format!("isn't a script of the Steam release: {error}.");
                problems.push(Problem::new(Place::seen("Seen.txt"), what));
                None
            }
        },
        None => None,
    };
    let mut steam = Steam::new(original, names.clone());
    if let Some(translated) = translated {
        problems.extend(steam.translate(translated));
    }
    Ok((steam, names))
}

/// Reads every scene of a translated script. Each damaged one is a problem, and its text comes
/// from `original`.
fn read_translated(seen: &Seen, original: &SeenText, problems: &mut Vec<Problem>) -> SeenText {
    let mut translated = SeenText::default();
    for number in seen.scene_numbers() {
        if let Err(error) = translated.read(seen, number) {
            let place = Place::seen(format!("scene {number}"));
            problems.push(Problem::new(place, format!("can't be read: {error}.")));
            translated.take_scene(original, number);
        }
    }
    translated
}

/// The Vita scripts with their new text.
#[derive(Debug)]
pub struct Inserted {
    /// Every script by archive ID.
    pub scripts: Vec<(u32, Script)>,
    pub report: Report,
    /// The script the text came from.
    pub steam: Steam,
    /// The scripts before the text went in.
    japanese: Vec<(u32, Script)>,
}

/// Reads every Vita script, writes the new text into the story scripts and translates every
/// save label. `charset` collects the characters the font must draw.
///
/// # Errors
///
/// Fails when an input does not read, a story message has no text or a save label is unknown.
pub fn insert_all(
    vita: &Path,
    steam: &Path,
    translation: &Translation,
    charset: &mut Charset,
) -> Result<Inserted, TextError> {
    let japanese = read_scripts(vita)?;
    let mut scripts = japanese.clone();
    let mut problems = Vec::new();
    let (steam, names) = read_steam(steam, translation, &mut problems)?;
    let seen_is_whole = problems.is_empty();
    let aligned = align_all(&scripts, &steam);
    let system = &translation.system;
    let [san, kun] = HONORIFICS;
    let sources = Sources {
        steam: &steam,
        speakers: &Speakers::new(&names, &translation.speakers, system.get(SPEAKER_JOINER)?),
        overrides: &overrides::overrides(translation)?,
        honorifics: Honorifics {
            san: system.get(san)?,
            kun: system.get(kun)?,
        },
    };
    let mut report = insert::insert(&mut scripts, &aligned, &sources, charset)?;
    problems.append(&mut report.problems);
    report.problems = problems;
    if !seen_is_whole {
        // Some of its lines are Steam's English, put in place of what couldn't be read.
        report.story.clear();
    }
    report.save_labels = labels::translate(&mut scripts, steam.titles(), translation, charset)?;
    Ok(Inserted {
        scripts,
        report,
        steam,
        japanese,
    })
}

impl Inserted {
    /// Fits every partial reveal to its new text. `pro` measures which messages split into
    /// boxes, which show their whole text, with the values `names` of `％Ａ` to `％Ｄ`.
    ///
    /// # Errors
    ///
    /// Fails when a text with its new pauses is too long for a string literal.
    pub fn fit_reveals(&mut self, pro: &Pro, names: &FixedNames) -> Result<(), TextError> {
        let boxes = Fit::new(pro, names);
        for ((id, script), (_, japanese)) in self.scripts.iter_mut().zip(&self.japanese) {
            if TEST_SCRIPTS.contains(id) {
                continue;
            }
            let fitted = reveal::fit(*id, script, japanese, |text| boxes.fits_every_name(text))
                .map_err(|source| TextError::Reveal {
                    script: *id,
                    source,
                })?;
            self.report.mapped_reveals += fitted.mapped;
            self.report.whole_reveals += fitted.whole;
        }
        Ok(())
    }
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
