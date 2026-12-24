//! Save labels: the string a script pushes before opcode `01`, which the engine copies into the
//! save slot and the load screen shows beside the slot's time stamp.
//!
//! The scripts label a save with the day (`４月１４日（月）`), a heroine's route or a chapter.
//! Steam's scenes set the same labels with `title()`. Steam writes dates in several forms, so
//! dates are formatted here, as `April 14 (Mon.)`, from the `dates` section of
//! `translation.json`. Every other label takes the string of the Steam `title()` call that
//! [`TITLES`] names, from the player's `Seen.txt`.

use std::collections::BTreeMap;

use psb::{Instruction, Script, SjisString, StringError};
use reallive::Seen;
use translation::{Dates, Weekdays};

/// Sets the save label to the string pushed before it.
pub(crate) const SET_LABEL: u8 = 0x01;

const MONTH: char = '月';
const DAY: char = '日';

/// Every Vita label that is not a date, with the Steam scene and the index among that scene's
/// `title()` calls of the one that sets the same label.
pub(super) const TITLES: [(&str, u16, usize); 37] = [
    ("プロローグ", 6900, 0),
    ("エピローグ", 6803, 2),
    ("幻想世界", 444, 0),
    ("同棲編", 6800, 10),
    ("誕生編", 6801, 0),
    ("渚", 6514, 1),
    ("渚エピローグ", 6803, 1),
    ("渚・後日", 6800, 0),
    ("杏", 3514, 2),
    ("杏エピローグ", 3514, 5),
    ("椋", 3514, 4),
    ("智代", 2508, 1),
    ("智代エピローグ", 2514, 2),
    ("ことみ", 4510, 0),
    ("ことみエピローグ", 4800, 0),
    ("風子", 1516, 0),
    ("風子エピローグ", 1518, 0),
    ("有紀寧", 5430, 0),
    ("有紀寧エピローグ", 5430, 2),
    ("春原", 7400, 3),
    ("春原エピローグ", 7400, 4),
    ("春原兄妹", 7400, 1),
    ("芽衣", 7400, 0),
    ("芽衣エピローグ", 7400, 2),
    ("美佐枝", 7500, 0),
    ("美佐枝エピローグ", 7500, 1),
    ("勝平", 7600, 1),
    ("勝平エピローグ", 7600, 2),
    ("幸村", 7300, 0),
    ("早苗", 7000, 0),
    ("秋生", 7200, 0),
    ("秋生エピローグ", 7200, 1),
    ("芳野", 7100, 0),
    ("汐", 6802, 1),
    ("直幸", 6802, 2),
    ("公子", 6802, 6),
    ("公子・風子", 6802, 4),
];

/// Steam's `title()` strings by scene, in code order.
#[derive(Debug)]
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

    fn get(&self, scene: u16, index: usize) -> Option<&str> {
        self.scenes.get(&scene)?.get(index).map(String::as_str)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LabelError {
    #[error("script {script:#x}: no English for the save label {label:?}")]
    Unknown { script: u32, label: String },
    #[error("script {script:#x}: {source}")]
    Encode { script: u32, source: StringError },
}

/// Puts every save label of `scripts` into English. Returns how many it changed.
///
/// # Errors
///
/// Fails on a label that is neither a date nor in [`TITLES`], or whose Steam title is missing.
pub fn translate(
    scripts: &mut [(u32, Script)],
    titles: &Titles,
    dates: &Dates,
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
            let Instruction::Str(label) = &script.instructions[at] else {
                continue;
            };
            let japanese = label.decode();
            let english = english(&japanese, titles, dates).ok_or_else(|| LabelError::Unknown {
                script: *id,
                label: japanese.clone(),
            })?;
            if english == japanese {
                continue;
            }
            let encoded = SjisString::encode(&english).map_err(|source| LabelError::Encode {
                script: *id,
                source,
            })?;
            script.instructions[at] = Instruction::Str(encoded);
            changed += 1;
        }
    }
    Ok(changed)
}

/// The English for one save label, or `None` when it is unknown.
#[must_use]
pub fn english(label: &str, titles: &Titles, dates: &Dates) -> Option<String> {
    if label.trim().is_empty() {
        return Some(label.to_owned());
    }
    if let Some(date) = date(label, dates) {
        return Some(date);
    }
    let (_, scene, index) = TITLES.iter().find(|(japanese, ..)| *japanese == label)?;
    titles.get(*scene, *index).map(str::to_owned)
}

/// `４月１４日（月）` as `April 14 (Mon.)`, and a month alone, `５月`, as `May`.
fn date(label: &str, dates: &Dates) -> Option<String> {
    let (month, rest) = number(label)?;
    let rest = rest.strip_prefix(MONTH)?;
    let month_name = dates.months.get(month.checked_sub(1)?)?;
    if rest.is_empty() {
        return Some(month_name.clone());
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
    let weekday = weekday_name(weekday, &dates.weekdays)?;
    Some(dates.label(month_name, day, weekday))
}

fn weekday_name(kanji: char, weekdays: &Weekdays) -> Option<&str> {
    Some(match kanji {
        '月' => &weekdays.monday,
        '火' => &weekdays.tuesday,
        '水' => &weekdays.wednesday,
        '木' => &weekdays.thursday,
        '金' => &weekdays.friday,
        '土' => &weekdays.saturday,
        '日' => &weekdays.sunday,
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
    use translation::Translation;

    use super::*;

    fn dates() -> Dates {
        Translation::english()
            .expect("the shipped translation")
            .dates
    }

    /// Puts a made-up title at each scene and index [`TITLES`] names.
    fn titles() -> Titles {
        let mut scenes: BTreeMap<u16, Vec<String>> = BTreeMap::new();
        for (_, scene, index) in TITLES {
            let calls = scenes.entry(scene).or_default();
            if calls.len() <= index {
                calls.resize(index + 1, String::new());
            }
            calls[index] = format!("Title {scene}/{index}");
        }
        Titles { scenes }
    }

    #[test]
    fn dates_are_written_in_one_english_form() {
        let titles = titles();
        assert_eq!(
            english("４月１４日（月）", &titles, &dates()).as_deref(),
            Some("April 14 (Mon.)")
        );
        assert_eq!(
            english("５月２日（金）", &titles, &dates()).as_deref(),
            Some("May 2 (Fri.)")
        );
        assert_eq!(english("５月", &titles, &dates()).as_deref(), Some("May"));
        assert_eq!(english("１３月１日（月）", &titles, &dates()), None);
        assert_eq!(english("４月１日（月", &titles, &dates()), None);
    }

    #[test]
    fn other_labels_take_steams_title() {
        let titles = titles();
        for (japanese, scene, index) in TITLES {
            let expected = format!("Title {scene}/{index}");
            assert_eq!(english(japanese, &titles, &dates()), Some(expected));
        }
        assert_eq!(english(" ", &titles, &dates()).as_deref(), Some(" "));
        assert_eq!(english("謎", &titles, &dates()), None);
    }

    #[test]
    fn a_missing_title_leaves_the_label_unknown() {
        let (japanese, scene, _) = TITLES[0];
        let mut titles = titles();
        titles.scenes.remove(&scene);
        assert_eq!(english(japanese, &titles, &dates()), None);
    }

    #[test]
    fn translate_rewrites_only_strings_before_the_label_opcode() {
        let push = |text: &str| Instruction::Str(SjisString::encode(text).expect("encodes"));
        let (japanese, scene, index) = TITLES[0];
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
                ],
            },
        )];
        assert_eq!(
            translate(&mut scripts, &titles(), &dates()).expect("translates"),
            1
        );
        assert_eq!(
            scripts[0].1.instructions[0],
            push(&format!("Title {scene}/{index}"))
        );
        assert_eq!(scripts[0].1.instructions[2], push(japanese));

        scripts[0].1.instructions[0] = push("謎");
        assert!(matches!(
            translate(&mut scripts, &titles(), &dates()),
            Err(LabelError::Unknown { script: 0x123, .. })
        ));
    }
}
