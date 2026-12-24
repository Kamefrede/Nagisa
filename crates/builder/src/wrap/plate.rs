//! The build-time check that every speaker plate is translated and fits the plate's tab.
//!
//! A message several characters say at once has a speaker per part. The engine joins them into
//! one plate, with the eboot's separator between them, which the patch replaces with
//! [`SPEAKER_JOINER`](crate::strings::SPEAKER_JOINER)'s text. It joins them before the names are
//! expanded, into stack buffers of 40 bytes at `0x8102ce0c` and `0x8102d6b8`, so a plate holds at
//! most [`PLATE_BYTES_MAX`] bytes. The payload then expands the names and shrinks a plate wider
//! than [`PLATE_WIDTH`] with `\s`, in steps of [`PERCENT_STEP`] down to [`PERCENT_MIN`]
//! (`payload/wrap.c`).
//!
//! The save and load screens show the same speakers as a `【plate】` row above a slot's
//! preview, at [`PREVIEW_SIZE`] px from x = [`ROW_LEFT`]. The slot's route label ends at x =
//! [`LABEL_RIGHT`] on the same line. The payload shrinks a row wider than [`ROW_WIDTH`] down to
//! [`ROW_PERCENT_MIN`], and every label must leave that room.

use font::{Pro, charmap};
use psb::{Instruction, Script};

use super::{
    BOX_WIDTH, FONT_SIZE, Names, PERCENT, expand, is_lead_byte, placeholder_at, wrapped_lines,
};
use crate::charset::Charset;
use crate::text::align::TEST_SCRIPTS;
use crate::text::insert::extra_parts;
use crate::text::labels::SET_LABEL;

/// The widest a plate's text may be, in pixels: the 284 px tab less a margin on each side.
pub const PLATE_WIDTH: i32 = 270;
/// The smallest size the payload shrinks a plate to, as a percentage: 11 px text. The widest
/// plate, three speakers with a 16-letter name, fits at this size.
pub const PERCENT_MIN: i32 = 36;
const PERCENT_STEP: i32 = 2;
/// The longest joined plate the engine's 40-byte buffers hold, without the closing zero.
pub const PLATE_BYTES_MAX: usize = 39;

/// The save and load screens' text size and width for a slot's speaker row and preview
/// (`0x810b3100` to `0x810b3120`).
pub const PREVIEW_SIZE: i32 = 26;
const PREVIEW_WIDTH: i32 = 701;
/// Where the speaker row starts, and where the right-aligned route label ends.
pub const ROW_LEFT: i32 = 227;
pub const LABEL_RIGHT: i32 = 914;
/// The space kept between the speaker row and the label.
pub const LABEL_GAP: i32 = 16;
/// The widest the speaker row may be, `【` and `】` included: the widest save label is 213 px.
pub const ROW_WIDTH: i32 = 456;
/// The smallest size the payload shrinks the speaker row to, as a percentage. The widest row,
/// with two 16-letter names, needs 68 %.
pub const ROW_PERCENT_MIN: i32 = 50;

const ROW_OPEN: &[u8] = &[0x81, 0x79];
const ROW_CLOSE: &[u8] = &[0x81, 0x7a];

/// How the payload's `fit` shrinks a text: the default size and line width it is laid out at,
/// the width it must fit, and the smallest percentage it goes down to.
struct Fit {
    size: i32,
    line: i32,
    width: i32,
    percent_min: i32,
}

const PLATE_FIT: Fit = Fit {
    size: FONT_SIZE,
    line: BOX_WIDTH,
    width: PLATE_WIDTH,
    percent_min: PERCENT_MIN,
};

const ROW_FIT: Fit = Fit {
    size: PREVIEW_SIZE,
    line: PREVIEW_WIDTH,
    width: ROW_WIDTH,
    percent_min: ROW_PERCENT_MIN,
};

/// A message's speaker plate as the engine joins it, before the names are expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plate {
    /// The script's archive ID.
    pub script: u32,
    /// The message ID.
    pub message: u32,
    /// The plate's Shift-JIS bytes.
    pub text: Vec<u8>,
    /// How many speakers it joins.
    pub speakers: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlateError {
    #[error("message {message} of script {script:07x} keeps Japanese on its speaker plate")]
    Japanese { script: u32, message: u32 },
    #[error(
        "message {message} of script {script:07x} has a {bytes}-byte speaker plate, more than \
         the engine's {PLATE_BYTES_MAX}"
    )]
    TooLong {
        script: u32,
        message: u32,
        bytes: usize,
    },
    #[error(
        "message {message} of script {script:07x} has a speaker plate wider than {PLATE_WIDTH} \
         px even at {PERCENT_MIN} %"
    )]
    TooWide { script: u32, message: u32 },
    #[error(
        "message {message} of script {script:07x} has a save preview speaker row wider than \
         {ROW_WIDTH} px even at {ROW_PERCENT_MIN} %"
    )]
    RowTooWide { script: u32, message: u32 },
    #[error(
        "the save label {label:?} of script {script:07x} is {width} px wide, more than the {room} \
         px beside the speaker row. Shorten it under save_labels or dates in translation.json"
    )]
    LabelTooWide {
        script: u32,
        label: String,
        width: i32,
        room: i32,
    },
}

impl Plate {
    /// Whether the plate is translated, fits the engine's buffers and fits the tab with `names`.
    ///
    /// # Errors
    ///
    /// Fails when the plate holds a character the Latin font doesn't draw, other than the name
    /// placeholders, is longer than [`PLATE_BYTES_MAX`], or stays wider than [`PLATE_WIDTH`] at [`PERCENT_MIN`],
    /// or its save preview row stays wider than [`ROW_WIDTH`] at [`ROW_PERCENT_MIN`].
    pub fn check(&self, pro: &Pro, names: Names) -> Result<(), PlateError> {
        let (script, message) = (self.script, self.message);
        if has_japanese(&self.text) {
            return Err(PlateError::Japanese { script, message });
        }
        if self.text.len() > PLATE_BYTES_MAX {
            return Err(PlateError::TooLong {
                script,
                message,
                bytes: self.text.len(),
            });
        }
        if self.percent(pro, names).is_none() {
            return Err(PlateError::TooWide { script, message });
        }
        if self.row_percent(pro, names).is_none() {
            return Err(PlateError::RowTooWide { script, message });
        }
        Ok(())
    }

    /// The size the payload draws the plate at with `names`, as a percentage, or `None` when it
    /// stays too wide.
    #[must_use]
    pub fn percent(&self, pro: &Pro, names: Names) -> Option<i32> {
        fit(&expand(&self.text, names), pro, &PLATE_FIT)
    }

    /// The size the payload draws the save preview's `【plate】` row at with `names`, as a
    /// percentage, or `None` when it stays too wide.
    #[must_use]
    pub fn row_percent(&self, pro: &Pro, names: Names) -> Option<i32> {
        let row = [ROW_OPEN, &self.text, ROW_CLOSE].concat();
        fit(&expand(&row, names), pro, &ROW_FIT)
    }
}

/// Checks that every save label `scripts` set leaves the speaker row [`ROW_WIDTH`] px before
/// it. Returns the widest label's width. `charset` reads the label for the error.
///
/// # Errors
///
/// Fails on the first label wider than that.
pub fn check_labels(
    scripts: &[(u32, Script)],
    pro: &Pro,
    charset: &Charset,
) -> Result<i32, PlateError> {
    let room = LABEL_RIGHT - LABEL_GAP - ROW_LEFT - ROW_WIDTH;
    let mut widest = 0;
    for (id, script) in scripts {
        for pair in script.instructions.windows(2) {
            let [Instruction::Str(label), Instruction::Op(SET_LABEL)] = pair else {
                continue;
            };
            let width = widest_line(label.as_bytes(), pro, PREVIEW_SIZE, i32::MAX);
            if width > room {
                return Err(PlateError::LabelTooWide {
                    script: *id,
                    label: charset.decode(label.as_bytes()),
                    width,
                    room,
                });
            }
            widest = widest.max(width);
        }
    }
    Ok(widest)
}

/// Every speaker plate of `scripts`, joined with the encoded `joiner` as the engine joins a
/// message's parts.
/// Narration, which has no plate, and the developer test scripts are skipped.
#[must_use]
pub fn plates(scripts: &[(u32, Script)], joiner: &[u8]) -> Vec<Plate> {
    let mut found = Vec::new();
    for (id, script) in scripts {
        if TEST_SCRIPTS.contains(id) {
            continue;
        }
        for at in 0..script.instructions.len() {
            let Some(message) = script.message_at(at) else {
                continue;
            };
            let parts = std::iter::once(at + 2).chain(
                extra_parts(script, at)
                    .into_iter()
                    .map(|(index, _)| index + 1),
            );
            let speakers: Vec<&[u8]> = parts
                .filter_map(|index| match &script.instructions[index] {
                    Instruction::Str(speaker) => Some(speaker.as_bytes()),
                    _ => None,
                })
                .collect();
            let Some(plate) = join(&speakers, joiner) else {
                continue;
            };
            found.push(Plate {
                script: *id,
                message: message.id,
                text: plate,
                speakers: speakers
                    .iter()
                    .filter(|speaker| !speaker.is_empty())
                    .count(),
            });
        }
    }
    found
}

/// The engine's join: the first part's speaker, then each later part's non-empty speaker after
/// `joiner`. `None` when no part has a speaker.
fn join(speakers: &[&[u8]], joiner: &[u8]) -> Option<Vec<u8>> {
    let (first, rest) = speakers.split_first()?;
    let mut plate = first.to_vec();
    for speaker in rest.iter().filter(|speaker| !speaker.is_empty()) {
        plate.extend_from_slice(joiner);
        plate.extend_from_slice(speaker);
    }
    (!plate.is_empty()).then_some(plate)
}

fn has_japanese(text: &[u8]) -> bool {
    let mut i = 0;
    while i < text.len() {
        if placeholder_at(text, i).is_some() {
            i += 4;
            continue;
        }
        // Single bytes are ASCII or the letters that took the half-width katakana's codes.
        if is_lead_byte(text[i]) {
            let code = u16::from_be_bytes([text[i], text.get(i + 1).copied().unwrap_or(0)]);
            if !charmap::is_fixed(code) {
                return true;
            }
            i += 1;
        }
        i += 1;
    }
    false
}

/// The payload's `fit`: the size a text is drawn at, as a percentage, with names expanded.
/// `None` when it stays too wide, or ends up on more than one line.
fn fit(text: &[u8], pro: &Pro, fit: &Fit) -> Option<i32> {
    let fits = |text: &[u8]| {
        let lines = wrapped_lines(text, pro, fit.size, |_| fit.line);
        let widest = lines.iter().map(|line| line.width).max().unwrap_or(0);
        (widest, lines.len() == 1 && widest <= fit.width)
    };
    let (width, fits_whole) = fits(text);
    if fits_whole {
        return Some(PERCENT);
    }
    let mut percent = (fit.width * PERCENT / width).max(fit.percent_min);
    while percent >= fit.percent_min {
        let mut scaled = format!("\\s{percent}").into_bytes();
        scaled.extend_from_slice(text);
        let (width, fits_scaled) = fits(&scaled);
        if fits_scaled {
            return Some(percent);
        }
        if width <= fit.width {
            return None;
        }
        percent -= PERCENT_STEP;
    }
    None
}

/// The widest line of `text` laid out at `size` and `line` px wide.
pub(crate) fn widest_line(text: &[u8], pro: &Pro, size: i32, line: i32) -> i32 {
    wrapped_lines(text, pro, size, |_| line)
        .iter()
        .map(|line| line.width)
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use font::{Metrics, Pro};
    use psb::{ENTRY_POINTS, Instruction, Script, SjisString};

    use super::{PLATE_BYTES_MAX, PlateError, plates};
    use crate::charset::Charset;
    use crate::wrap::Names;

    const SLOTS: u32 = 8064;

    /// A font whose every ASCII glyph is 16 px.
    fn pro() -> Pro {
        let mut bytes = SLOTS.to_le_bytes().to_vec();
        bytes.resize(16 + SLOTS as usize * 3, 0);
        let mut pro = Pro::parse(&bytes).expect("parses");
        for code in 0x20..0x7F {
            let metrics = Metrics {
                left: 0,
                top: 0,
                advance: 16,
            };
            pro.set(code, metrics).expect("has a slot");
        }
        pro
    }

    const NAMES: Names = Names {
        surname: b"WWWWWWWWWWWWWWWW",
        given: b"WWWWWWWWWWWWWWWW",
        fixed: [b"X"; 4],
    };

    fn string(text: &str) -> Instruction {
        Instruction::Str(SjisString::encode(text).expect("encodes"))
    }

    /// A message whose parts have these speakers: `F1 'text' 'speaker' #id #1 10`, then
    /// `'text' 'speaker' #id #n 10` per extra part.
    fn message(speakers: &[&str]) -> Script {
        let mut instructions = vec![Instruction::Message(7)];
        for (part, speaker) in (1..).zip(speakers) {
            instructions.extend([
                string("text"),
                string(speaker),
                Instruction::Int(7 + part),
                Instruction::Int(part),
                Instruction::Op(0x10),
            ]);
        }
        Script {
            hash: 0,
            read_flag_base: 0,
            message_count: 8,
            entry_points: [None; ENTRY_POINTS],
            timestamp: [0; 8],
            instructions,
        }
    }

    fn plate_of(speakers: &[&str]) -> super::Plate {
        let found = plates(&[(1, message(speakers))], b" & ");
        assert_eq!(found.len(), 1);
        found.into_iter().next().expect("one plate")
    }

    #[test]
    fn joins_every_speaker_of_a_message_as_the_engine_does() {
        let plate = plate_of(&["Abc", "", "＊Ｂ", "De"]);
        assert_eq!(
            plate.text,
            SjisString::encode("Abc & ＊Ｂ & De")
                .expect("encodes")
                .as_bytes()
        );
        assert_eq!(plate.speakers, 3);
        assert_eq!(plate.check(&pro(), NAMES), Ok(()));
        assert_eq!(plates(&[(1, message(&["", ""]))], b" & "), []);
    }

    #[test]
    fn a_japanese_character_fails() {
        let plate = plate_of(&["Abc", "渚"]);
        assert_eq!(
            plate.check(&pro(), NAMES),
            Err(PlateError::Japanese {
                script: 1,
                message: 7
            })
        );
        // A lone half-width katakana code draws a letter such as é.
        assert_eq!(plate_of(&["Jos･ O’Neil"]).check(&pro(), NAMES), Ok(()));
        let dot = plate_of(&["Abc・De"]);
        assert!(matches!(
            dot.check(&pro(), NAMES),
            Err(PlateError::Japanese { .. })
        ));
    }

    #[test]
    fn a_plate_longer_than_the_engine_buffers_fails() {
        let fits = plate_of(&["A", &"A".repeat(35)]);
        assert_eq!(fits.text.len(), PLATE_BYTES_MAX);
        assert_eq!(fits.check(&pro(), NAMES), Ok(()));
        assert!(matches!(
            plate_of(&["A", &"A".repeat(36)]).check(&pro(), NAMES),
            Err(PlateError::TooLong { bytes: 40, .. })
        ));
    }

    #[test]
    fn long_names_shrink_down_to_the_smallest_size() {
        // Two 16-letter names and the separator: 35 glyphs of 16 px, 560 px. At 48 % the size is
        // 15 px and a glyph 7 px, 245 px in all.
        let pair = plate_of(&["＊Ａ", "＊Ｂ"]);
        assert_eq!(pair.percent(&pro(), NAMES), Some(48));
        // 54 glyphs wrap at 848 px, so the shrink starts at 45 % from the widest line, 37 glyphs,
        // and steps down by 2. At 37 % the size is 11 px and a glyph 5 px: 54 glyphs take 270
        // px. 55 glyphs do not fit even at 36 %, which is 11 px too.
        let widest = plate_of(&["＊Ａ", "＊Ｂ", &"A".repeat(16)]);
        assert_eq!(widest.percent(&pro(), NAMES), Some(37));
        let wider = plate_of(&["＊Ａ", "＊Ｂ", &"A".repeat(17)]);
        assert_eq!(wider.percent(&pro(), NAMES), None);
        assert!(matches!(
            wider.check(&pro(), NAMES),
            Err(PlateError::TooWide { .. })
        ));
    }

    #[test]
    fn the_save_preview_row_shrinks_to_clear_the_label() {
        // At the preview's 26 px a glyph is 13 px. Two 16-letter names and the separator, 35
        // glyphs, take 455 px of the row's 456.
        assert_eq!(
            plate_of(&["＊Ａ", "＊Ｂ"]).row_percent(&pro(), NAMES),
            Some(100)
        );
        // 40 glyphs, 520 px, fit at 87 %: 22 px, so 11 px a glyph and 440 px.
        let wider = plate_of(&["＊Ａ", "＊Ｂ", "Ab"]);
        assert_eq!(wider.row_percent(&pro(), NAMES), Some(87));
        // At 50 % a glyph is 6 px, so 77 glyphs stay wider than 456 px.
        let widest = plate_of(&["＊Ａ", "＊Ｂ", &"A".repeat(39)]);
        assert_eq!(widest.row_percent(&pro(), NAMES), None);
    }

    #[test]
    fn a_save_label_must_leave_the_row_its_room() {
        // The label may take 914 - 16 - 227 - 456 = 215 px: 16 glyphs of 13 px, not 17.
        let label = |text: &str| {
            let mut script = message(&["A"]);
            script
                .instructions
                .extend([string(text), Instruction::Op(0x01)]);
            vec![(1, script)]
        };
        let check_labels =
            |scripts: &[(u32, Script)]| super::check_labels(scripts, &pro(), &Charset::default());
        assert_eq!(check_labels(&label(&"A".repeat(16))), Ok(208));
        assert_eq!(
            check_labels(&label(&"A".repeat(17))),
            Err(PlateError::LabelTooWide {
                script: 1,
                label: "A".repeat(17),
                width: 221,
                room: 215,
            })
        );
    }
}

/// Joins every plate of the real English scripts and checks it with the English font's
/// `merged.pro` and two 16-letter names of the widest letter. Needs `CLANNADVITA_VITA_DIR` and
/// `CLANNADVITA_STEAM_DIR`, otherwise it skips.
#[cfg(test)]
mod golden {
    use std::env;
    use std::path::PathBuf;

    use translation::Translation;

    use super::plates;
    use crate::wrap::{widest_letter, widest_names};
    use crate::{NAME_MAX, write_text};

    #[test]
    fn every_plate_is_english_and_fits_its_tab() {
        let (Some(vita), Some(steam)) = (
            env::var_os("CLANNADVITA_VITA_DIR").map(PathBuf::from),
            env::var_os("CLANNADVITA_STEAM_DIR").map(PathBuf::from),
        ) else {
            eprintln!("skipped: set CLANNADVITA_VITA_DIR and CLANNADVITA_STEAM_DIR");
            return;
        };
        let translation = Translation::english().expect("the shipped translation");
        let written = write_text(&vita, &steam, &translation).expect("English text");
        let (scripts, metrics) = (written.text.scripts, written.fonts.merged);
        let longest = vec![widest_letter(&metrics); NAME_MAX];
        let names = widest_names(&longest, &written.payload.names, &metrics);
        let found = plates(&scripts, &written.joiner);
        let joined: Vec<_> = found.iter().filter(|plate| plate.speakers > 1).collect();
        let widest_label = super::check_labels(&scripts, &metrics, &written.charset)
            .expect("labels leave the row");
        let smallest_row = found
            .iter()
            .filter_map(|plate| plate.row_percent(&metrics, names))
            .min();
        eprintln!(
            "widest save label {widest_label} px; smallest speaker row size {smallest_row:?}"
        );
        let smallest = joined
            .iter()
            .filter_map(|plate| {
                plate
                    .percent(&metrics, names)
                    .map(|percent| (percent, plate))
            })
            .min_by_key(|(percent, _)| *percent);
        eprintln!(
            "{} plates, {} join several speakers ({} with 3 or more), longest {} bytes; smallest \
             joined plate size with 16-letter names: {:?}",
            found.len(),
            joined.len(),
            joined.iter().filter(|plate| plate.speakers > 2).count(),
            found
                .iter()
                .map(|plate| plate.text.len())
                .max()
                .unwrap_or(0),
            smallest.map(|(percent, plate)| (
                percent,
                format!("{:07x}", plate.script),
                plate.message
            )),
        );
        for plate in &found {
            assert_eq!(plate.check(&metrics, names), Ok(()));
        }
    }
}
