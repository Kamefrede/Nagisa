//! Save labels: the string a script pushes before opcode `01`, which the engine copies into the
//! save slot and the load screen shows beside the slot's time stamp.
//!
//! The scripts label a save with the day (`４月１４日（月）`), a heroine's route or a chapter.
//! Steam's scenes set the same labels with `title()`. Steam writes dates in several forms, so
//! dates are formatted here, as `April 14 (Mon.)`, from the `dates` section of
//! `translation.json`. Every other label takes its text in the `save_labels` section, or, when
//! that is blank, the string of the Steam `title()` call that [`TITLES`] names, from `Seen.txt`.

use std::collections::BTreeMap;

use psb::{Instruction, Script};
use reallive::Seen;
use translation::{Dates, Translation};

use crate::charset::{Charset, CharsetError};

/// Sets the save label to the string pushed before it.
pub(crate) const SET_LABEL: u8 = 0x01;

const MONTH: char = '月';
const DAY: char = '日';
const MONTHS: usize = 12;

/// Every Vita label that is not a date, with its ID in `save_labels`, the Steam scene and the index among that scene's
/// `title()` calls of the one that sets the same label.
pub(super) const TITLES: [(&str, &str, u16, usize); 37] = [
    ("prologue", "プロローグ", 6900, 0),
    ("epilogue", "エピローグ", 6803, 2),
    ("illusionary_world", "幻想世界", 444, 0),
    ("cohabitation", "同棲編", 6800, 10),
    ("birth", "誕生編", 6801, 0),
    ("nagisa", "渚", 6514, 1),
    ("nagisa_epilogue", "渚エピローグ", 6803, 1),
    ("nagisa_later", "渚・後日", 6800, 0),
    ("kyou", "杏", 3514, 2),
    ("kyou_epilogue", "杏エピローグ", 3514, 5),
    ("ryou", "椋", 3514, 4),
    ("tomoyo", "智代", 2508, 1),
    ("tomoyo_epilogue", "智代エピローグ", 2514, 2),
    ("kotomi", "ことみ", 4510, 0),
    ("kotomi_epilogue", "ことみエピローグ", 4800, 0),
    ("fuko", "風子", 1516, 0),
    ("fuko_epilogue", "風子エピローグ", 1518, 0),
    ("yukine", "有紀寧", 5430, 0),
    ("yukine_epilogue", "有紀寧エピローグ", 5430, 2),
    ("sunohara", "春原", 7400, 3),
    ("sunohara_epilogue", "春原エピローグ", 7400, 4),
    ("sunohara_siblings", "春原兄妹", 7400, 1),
    ("mei", "芽衣", 7400, 0),
    ("mei_epilogue", "芽衣エピローグ", 7400, 2),
    ("misae", "美佐枝", 7500, 0),
    ("misae_epilogue", "美佐枝エピローグ", 7500, 1),
    ("kappei", "勝平", 7600, 1),
    ("kappei_epilogue", "勝平エピローグ", 7600, 2),
    ("koumura", "幸村", 7300, 0),
    ("sanae", "早苗", 7000, 0),
    ("akio", "秋生", 7200, 0),
    ("akio_epilogue", "秋生エピローグ", 7200, 1),
    ("yoshino", "芳野", 7100, 0),
    ("ushio", "汐", 6802, 1),
    ("naoyuki", "直幸", 6802, 2),
    ("kouko", "公子", 6802, 6),
    ("kouko_and_fuko", "公子・風子", 6802, 4),
];

/// Steam's `title()` strings by scene, in code order.
#[derive(Debug, Default)]
pub struct Titles {
    scenes: BTreeMap<u16, Vec<String>>,
}

impl Titles {
    /// Reads the `title()` calls of every scene of `Seen.txt`.
    ///
    /// # Errors
    ///
    /// Fails when a scene does not decompress or walk.
    pub fn new(seen: &Seen) -> Result<Self, reallive::Error> {
        let mut scenes = BTreeMap::new();
        for number in seen.scene_numbers() {
            let Some(scene) = seen.scene(number)? else {
                continue;
            };
            scenes.insert(number, scene.titles()?);
        }
        Ok(Self { scenes })
    }

    /// How many `title()` calls a scene has.
    #[must_use]
    pub fn count(&self, scene: u16) -> usize {
        self.scenes.get(&scene).map_or(0, Vec::len)
    }

    fn get(&self, scene: u16, index: usize) -> Option<&str> {
        self.scenes.get(&scene)?.get(index).map(String::as_str)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LabelError {
    #[error("script {script:#x}: no English for the save label {label:?}")]
    Unknown { script: u32, label: String },
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error(transparent)]
    Charset(#[from] CharsetError),
}

/// A save label's new text and where it comes from, for error messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub text: String,
    pub place: String,
}

/// Translates every save label of `scripts`. Returns how many it changed.
///
/// # Errors
///
/// Fails on a label that is neither a date nor in [`TITLES`], whose Steam title is missing, or
/// that does not encode.
pub fn translate(
    scripts: &mut [(u32, Script)],
    titles: &Titles,
    translation: &Translation,
    charset: &mut Charset,
) -> Result<usize, LabelError> {
    let mut changed = 0;
    for (id, script) in scripts {
        let labels: Vec<usize> = script
            .instructions
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| matches!(pair, [Instruction::Str(_), Instruction::Op(SET_LABEL)]))
            .map(|(at, _)| at)
            .collect();
        for at in labels {
            let Instruction::Str(original) = &script.instructions[at] else {
                continue;
            };
            let japanese = original.decode();
            if japanese.trim().is_empty() {
                continue;
            }
            let label =
                label(&japanese, titles, translation)?.ok_or_else(|| LabelError::Unknown {
                    script: *id,
                    label: japanese.clone(),
                })?;
            script.instructions[at] = Instruction::Str(charset.encode(&label.text, &label.place)?);
            changed += 1;
        }
    }
    Ok(changed)
}

/// The new text for one Japanese save label, or `None` when the label is unknown.
///
/// # Errors
///
/// Fails when `translation` lacks a weekday.
pub fn label(
    japanese: &str,
    titles: &Titles,
    translation: &Translation,
) -> Result<Option<Label>, translation::Error> {
    if let Some(date) = date(japanese) {
        return Ok(Some(Label {
            text: date.write(&translation.dates)?,
            place: "the dates section of translation.json".to_owned(),
        }));
    }
    let Some(&(id, _, scene, index)) = TITLES.iter().find(|(_, label, ..)| *label == japanese)
    else {
        return Ok(None);
    };
    let labels = &translation.save_labels;
    if let Some(own) = labels.own(id) {
        return Ok(Some(Label {
            text: own.to_owned(),
            place: labels.name(id),
        }));
    }
    Ok(titles.get(scene, index).map(|title| Label {
        text: title.to_owned(),
        place: format!("title {index} of Seen.txt scene {scene}"),
    }))
}

/// A date a save label names.
struct Date {
    /// From 0 for January.
    month: usize,
    /// The day, and the weekday's ID. A label may name a month alone.
    day: Option<(usize, &'static str)>,
}

impl Date {
    fn write(&self, dates: &Dates) -> Result<String, translation::Error> {
        let month = &dates.months[self.month];
        let Some((day, weekday)) = self.day else {
            return Ok(month.clone());
        };
        Ok(dates.label(month, day, dates.weekdays.get(weekday)?))
    }
}

/// Reads `４月１４日（月）`, or a month alone, `５月`.
fn date(label: &str) -> Option<Date> {
    let (month, rest) = number(label)?;
    let rest = rest.strip_prefix(MONTH)?;
    let month = month.checked_sub(1).filter(|&month| month < MONTHS)?;
    if rest.is_empty() {
        return Some(Date { month, day: None });
    }
    let (day, rest) = number(rest)?;
    let weekday = rest
        .strip_prefix(DAY)?
        .strip_prefix('（')?
        .strip_suffix('）')?;
    let mut chars = weekday.chars();
    let (Some(weekday), None) = (chars.next(), chars.next()) else {
        return None;
    };
    Some(Date {
        month,
        day: Some((day, weekday_id(weekday)?)),
    })
}

const fn weekday_id(kanji: char) -> Option<&'static str> {
    Some(match kanji {
        '月' => "monday",
        '火' => "tuesday",
        '水' => "wednesday",
        '木' => "thursday",
        '金' => "friday",
        '土' => "saturday",
        '日' => "sunday",
        _ => return None,
    })
}

/// The full-width number at the start of `text`, and the rest.
fn number(text: &str) -> Option<(usize, &str)> {
    let digits: Vec<usize> = text
        .chars()
        .map_while(|c| {
            ('０'..='９')
                .contains(&c)
                .then(|| c as usize - '０' as usize)
        })
        .collect();
    if digits.is_empty() {
        return None;
    }
    let value = digits.iter().fold(0, |value, digit| value * 10 + digit);
    let rest = &text[digits.len() * '０'.len_utf8()..];
    Some((value, rest))
}

#[cfg(test)]
mod tests {
    use psb::SjisString;
    use translation::Translation;

    use super::*;

    /// Puts a made-up title at each scene and index [`TITLES`] names.
    fn titles() -> Titles {
        let mut scenes: BTreeMap<u16, Vec<String>> = BTreeMap::new();
        for (_, _, scene, index) in TITLES {
            let calls = scenes.entry(scene).or_default();
            if calls.len() <= index {
                calls.resize(index + 1, String::new());
            }
            calls[index] = format!("Title {scene}/{index}");
        }
        Titles { scenes }
    }

    fn text(japanese: &str, titles: &Titles, translation: &Translation) -> Option<String> {
        label(japanese, titles, translation)
            .expect("the translation has every weekday")
            .map(|label| label.text)
    }

    #[test]
    fn dates_are_written_in_one_form() {
        let translation = Translation::english().expect("the shipped translation");
        let english = |japanese| text(japanese, &titles(), &translation);
        assert_eq!(
            english("４月１４日（月）").as_deref(),
            Some("April 14 (Mon.)")
        );
        assert_eq!(english("５月２日（金）").as_deref(), Some("May 2 (Fri.)"));
        assert_eq!(english("５月").as_deref(), Some("May"));
        assert_eq!(english("１３月１日（月）"), None);
        assert_eq!(english("４月１日（月"), None);
    }

    #[test]
    fn other_labels_take_steams_title_unless_the_translation_has_one() {
        let titles = titles();
        let shipped = Translation::english().expect("the shipped translation");
        let ids: std::collections::BTreeSet<&str> = TITLES.iter().map(|title| title.0).collect();
        assert_eq!(ids, shipped.save_labels.ids().collect());
        for (_, japanese, scene, index) in TITLES {
            let expected = format!("Title {scene}/{index}");
            assert_eq!(text(japanese, &titles, &shipped), Some(expected));
        }
        assert_eq!(text("謎", &titles, &shipped), None);

        let own = r#"{"language": "Test", "save_labels": {"prologue": "Prólogo"}}"#;
        let own = Translation::parse(own).expect("parses");
        let (_, prologue, ..) = TITLES[0];
        assert_eq!(text(prologue, &titles, &own).as_deref(), Some("Prólogo"));
    }

    #[test]
    fn a_missing_title_leaves_the_label_unknown() {
        let (_, japanese, scene, _) = TITLES[0];
        let mut titles = titles();
        titles.scenes.remove(&scene);
        let shipped = Translation::english().expect("the shipped translation");
        assert_eq!(text(japanese, &titles, &shipped), None);
    }

    #[test]
    fn translate_rewrites_only_strings_before_the_label_opcode() {
        let push = |text: &str| Instruction::Str(SjisString::encode(text).expect("encodes"));
        let shipped = Translation::english().expect("the shipped translation");
        let mut charset = Charset::default();
        let mut translate =
            |scripts: &mut [(u32, Script)]| translate(scripts, &titles(), &shipped, &mut charset);
        let (_, japanese, scene, index) = TITLES[0];
        let mut scripts = vec![(
            0x123,
            Script {
                hash: 0,
                read_flag_base: 0,
                message_count: 0,
                entry_points: [None; psb::ENTRY_POINTS],
                timestamp: [0; 8],
                instructions: vec![
                    push(japanese),
                    Instruction::Op(SET_LABEL),
                    push(japanese),
                    Instruction::Op(0x10),
                    push(" "),
                    Instruction::Op(SET_LABEL),
                ],
            },
        )];
        assert_eq!(translate(&mut scripts).expect("translates"), 1);
        assert_eq!(
            scripts[0].1.instructions[0],
            push(&format!("Title {scene}/{index}"))
        );
        assert_eq!(scripts[0].1.instructions[2], push(japanese));
        assert_eq!(scripts[0].1.instructions[4], push(" "));

        scripts[0].1.instructions[0] = push("謎");
        assert!(matches!(
            translate(&mut scripts),
            Err(LabelError::Unknown { script: 0x123, .. })
        ));
    }
}
