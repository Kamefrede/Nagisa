//! Builds the patch's assets from the player's Vita game and Steam release.

pub mod archive;
pub mod charset;
pub mod dango;
pub mod eboot;
pub mod fonts;
pub mod names;
pub mod payload;
pub mod split;
pub mod strings;
pub mod text;
pub mod wrap;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use charset::Charset;
use dango::DangoError;
use eboot::EbootError;
use font::Pro;
use fonts::{FontError, Fonts};
use names::ClashError;
use payload::{PayloadError, PayloadTexts};
use psb::SjisString;
use reallive::Seen;
use split::{Split, SplitError};
use strings::SPEAKER_JOINER;
use text::insert::{Report, line_entry};
use text::{Inserted, TextError, speakers};
use translation::{Place, Problem, StoryLine, Translation, too_wide};
use wrap::plate::{LABEL_WIDTH, Plate, label_width};
use wrap::{Misfit, Names};

/// Steam's Dangopedia database, relative to the Steam folder.
pub const DANGOPEDIA: &str = "dat/dangopedia.dbs";

/// The longest name the name entry screen takes.
pub const NAME_MAX: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// What the translator has to fix, all of it.
    #[error("the translation has {} problems", .0.len())]
    Problems(Vec<Problem>),
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error(transparent)]
    Text(#[from] TextError),
    #[error(transparent)]
    Eboot(#[from] EbootError),
    #[error(transparent)]
    Payload(#[from] PayloadError),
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

/// Every text the game shows, in the codes of the font drawn for it.
#[derive(Debug)]
pub struct Written {
    text: Inserted,
    /// The bytes of each of [`strings::SYSTEM_STRINGS`].
    strings: Vec<Vec<u8>>,
    dangopedia: Vec<dango::Encoded>,
    payload: PayloadTexts,
    /// What the engine joins the speakers of a message with.
    joiner: Vec<u8>,
    charset: Charset,
    fonts: Fonts,
    /// What is wrong so far. The texts must still be measured in the font.
    problems: Vec<Problem>,
}

/// Encodes every text, then draws the font that shows them.
///
/// The inputs are the decrypted Vita game `vita` and the Steam CLANNAD folder `steam`.
/// `translation` holds the text that isn't Steam's.
///
/// # Errors
///
/// Fails when an input does not read. What is wrong with the translation is told by
/// [`Written::build`].
pub fn write_text(
    vita: &Path,
    steam: &Path,
    translation: &Translation,
) -> Result<Written, BuildError> {
    let mut charset = Charset::default();
    let mut text = text::insert_all(vita, steam, translation, &mut charset)?;
    let mut problems = std::mem::take(&mut text.report.problems);
    let strings = strings::encode(&translation.system, &mut charset, &mut problems)?;
    let entries =
        reallive::dangopedia(&read(steam.join(DANGOPEDIA))?).map_err(BuildError::Dangopedia)?;
    let dangopedia = dango::encode(&entries, &text.steam, translation, &mut charset)?;
    let payload = PayloadTexts::encode(translation, &text.steam, &mut charset, &mut problems)?;
    let joiner = translation.system.get(SPEAKER_JOINER)?;
    let joiner_place = Place::json(translation.system.name(SPEAKER_JOINER));
    let joiner = charset.encode(joiner, &joiner_place).as_bytes().to_vec();
    let mut fonts = fonts::build(vita, fonts::SHADOW, &charset)?;
    problems.append(&mut charset.problems);
    problems.append(&mut fonts.problems);
    text.fit_reveals(&fonts.merged, &payload.names)?;
    Ok(Written {
        text,
        strings,
        dangopedia,
        payload,
        joiner,
        charset,
        fonts,
        problems,
    })
}

fn read(path: PathBuf) -> Result<Vec<u8>, BuildError> {
    fs::read(&path).map_err(|source| BuildError::Read { path, source })
}

impl Written {
    /// Every message and option of the story, with the text a translated `Seen.txt` gives it. Empty
    /// when that file is damaged or has other lines than Steam's.
    #[must_use]
    pub fn story(&self) -> &[StoryLine] {
        &self.text.report.story
    }

    /// Builds the text, fonts and game code, writing `eboot.bin` into `out`.
    ///
    /// `vita`, `steam` and `translation` are those of [`write_text`], and `license` is the player's
    /// `NoNpDrm` license (`work.bin` or `.rif`). `out` is the rePatch folder's `PCSG00415`. The archive contents come back in
    /// [`Built::archives`].
    ///
    /// # Errors
    ///
    /// Fails when an input does not read, the license does not decrypt the eboot or an output does not
    /// write. Fails with every problem of the translation at once: characters the font can't draw, and
    /// texts that don't fit the message window (`split`), the choices (`wrap::choice`), the speaker
    /// plate or the save screen (`wrap::plate`), the Dangopedia page (`dango`) or the game's own
    /// buffers (`strings` and `payload`).
    pub fn build(
        self,
        vita: &Path,
        steam: &Path,
        license: &Path,
        translation: &Translation,
        out: &Path,
    ) -> Result<Built, BuildError> {
        let Self {
            text:
                Inserted {
                    mut scripts,
                    report,
                    ..
                },
            strings,
            dangopedia,
            payload,
            joiner,
            charset,
            fonts,
            mut problems,
        } = self;
        problems.extend(payload.check(&fonts.merged, &charset));
        problems.extend(dango::check(&dangopedia, &fonts.merged, &charset));
        let (splits, mut misfits) = split::split(&mut scripts, &fonts.merged, &payload.names)?;
        let longest = vec![wrap::widest_letter(&fonts.merged); NAME_MAX];
        let longest_names = wrap::widest_names(&longest, &payload.names, &fonts.merged);
        for choice in wrap::choice::choices(&scripts, &fonts.merged, longest_names) {
            misfits.extend(choice.check());
        }
        for Misfit { at, text, what } in misfits {
            let place = report.places.get(&at).cloned();
            let place = place.unwrap_or_else(|| Place::json(line_entry(at)));
            problems.push(Problem::of_text(place, &charset.decode(&text), &what));
        }
        let plates = wrap::plate::plates(&scripts, &joiner);
        problems.extend(misfit_plates(
            &plates,
            longest_names,
            &fonts.merged,
            |plate| {
                let text = charset.decode(plate);
                let place = speakers::place(&text, &translation.speakers, &charset.decode(&joiner));
                (text, place)
            },
        ));
        problems.extend(wide_labels(&report, &fonts.merged, &charset));
        if !problems.is_empty() {
            return Err(BuildError::Problems(problems));
        }
        let encoded = text::encode(&scripts)?;

        let seen = Seen::new(read(steam.join("Seen.txt"))?).map_err(ClashError::from)?;
        let clashes = names::clashes(&seen)?;
        let dangopedia = dango::data(&dangopedia, &report.unlocks, &fonts.merged)?;
        let signed = eboot::patch(
            &read(vita.join("eboot.bin"))?,
            &read(license.to_owned())?,
            &clashes,
            &dangopedia,
            &payload.data()?,
            &strings,
        )?;
        let eboot_path = out.join("eboot.bin");
        fs::write(&eboot_path, signed).map_err(|source| BuildError::Write {
            path: eboot_path,
            source,
        })?;

        Ok(Built {
            archives: BTreeMap::from([(text::SCRIPTS, encoded), ("imgsys", fonts.files)]),
            text: report,
            splits,
        })
    }
}

/// The speaker plates that can't be shown with `names`: the longest one of each place, since a
/// speaker's name shows alone and joined with others. `read` gives a plate's text and place.
fn misfit_plates(
    plates: &[Plate],
    names: Names,
    pro: &Pro,
    read: impl Fn(&[u8]) -> (String, Place),
) -> Vec<Problem> {
    let texts: BTreeMap<&[u8], &Plate> = plates
        .iter()
        .map(|plate| (plate.text.as_slice(), plate))
        .collect();
    let mut longest: BTreeMap<String, (usize, Problem)> = BTreeMap::new();
    for (text, plate) in texts {
        let Some(what) = plate.check(pro, names) else {
            continue;
        };
        let (shown, place) = read(text);
        let entry = place.entry.clone();
        if longest.get(&entry).is_none_or(|(len, _)| *len < text.len()) {
            longest.insert(entry, (text.len(), Problem::of_text(place, &shown, &what)));
        }
    }
    longest.into_values().map(|(_, problem)| problem).collect()
}

/// The save labels that leave the save screen's speaker row no room: the widest one of each place,
/// since a month's name appears in many dates.
fn wide_labels(report: &Report, pro: &Pro, charset: &Charset) -> Vec<Problem> {
    let mut widest: BTreeMap<&str, (i32, &SjisString, &Place)> = BTreeMap::new();
    for (label, place) in &report.save_labels {
        let width = label_width(label.as_bytes(), pro);
        let seen = widest.entry(&place.entry).or_insert((width, label, place));
        if width > seen.0 {
            *seen = (width, label, place);
        }
    }
    widest
        .into_values()
        .filter(|&(width, ..)| width > LABEL_WIDTH)
        .map(|(width, label, place)| {
            let label = charset.decode(label.as_bytes());
            let (width, room) = (width.unsigned_abs(), LABEL_WIDTH.unsigned_abs());
            let what = too_wide(&label, width as usize, room as usize);
            Problem::of_text(place.clone(), &label, &what)
        })
        .collect()
}
