//! The credits list in `credits.txt`, read into the entries of each roll and card.
//!
//! The list holds the people's names. A `{id}` in it stands for a text of the `credits` section of
//! `translation.json`.

use translation::Texts;

use crate::Error;

const LIST: &str = include_str!("credits.txt");
const ROMANIZED: &str = "[romanized]";
const LOGO: &str = "[logo]";

/// Every roll and card the list may name, by the Vita's asset names.
const ROLLS: [&str; 9] = [
    "sr_als_name",
    "sr_name1",
    "sr_name2",
    "sr_name3",
    "sr_als_1",
    "sr_als_2",
    "sr_als_3",
    "sr_als_4",
    "sr_als_5",
];

/// A piece of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text<'a> {
    pub text: &'a str,
    /// The ID in the `credits` section. `None` for what the list spells out itself.
    pub id: Option<&'static str>,
}

/// One line of a roll, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry<'a> {
    Heading(Text<'a>),
    /// A line of the two-column layout. Either side may be empty.
    Pair {
        role: Text<'a>,
        name: Name<'a>,
    },
    /// A line of three name columns.
    Row([&'static str; 3]),
    /// The space between two blocks.
    Gap,
    /// The end of the first sheet.
    Break,
}

/// The right-hand side of a [`Entry::Pair`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Name<'a> {
    Text(Text<'a>),
    /// A sub-role and a name, such as a song's lyricist.
    Split(Text<'a>, Text<'a>),
    Logo,
}

/// The entries of `roll`, in order.
///
/// # Errors
///
/// When a line of the list is malformed, names an unknown roll or a text `texts` lacks.
pub fn entries<'a>(roll: &str, texts: &'a Texts) -> Result<Vec<Entry<'a>>, Error> {
    if !ROLLS.contains(&roll) {
        return Err(Error::UnknownRoll(roll.to_owned()));
    }
    let mut entries = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for (index, raw) in LIST.lines().enumerate() {
        let line_number = index + 1;
        let bad = |reason: &'static str| Error::Credits {
            line: line_number,
            reason,
        };
        let line = raw.trim_end();
        if line.starts_with('#') {
            continue;
        }
        if let Some(rolls) = line.strip_prefix('@') {
            current = rolls.split_whitespace().collect();
            if current.is_empty() || current.iter().any(|name| !ROLLS.contains(name)) {
                return Err(bad("unknown roll"));
            }
            continue;
        }
        let line = line.strip_suffix(ROMANIZED).unwrap_or(line).trim_end();
        let entry = parse(line, texts)?.ok_or_else(|| bad("malformed entry"))?;
        if current.contains(&roll) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn parse<'a>(line: &'static str, texts: &'a Texts) -> Result<Option<Entry<'a>>, Error> {
    if line.is_empty() {
        return Ok(Some(Entry::Gap));
    }
    if line == "---" {
        return Ok(Some(Entry::Break));
    }
    if let Some(heading) = line.strip_prefix("= ") {
        return Ok(Some(Entry::Heading(resolve(heading, texts)?)));
    }
    if let Some(row) = line.strip_prefix("* ") {
        let columns: Vec<&'static str> = row.split(" | ").map(str::trim).collect();
        return Ok(<[&'static str; 3]>::try_from(columns).ok().map(Entry::Row));
    }
    let Some((role, name)) = line.split_once('|') else {
        return Ok(None);
    };
    let name = name.trim();
    let name = if name == LOGO {
        Name::Logo
    } else if let Some((sub, value)) = name.split_once(" > ") {
        Name::Split(resolve(sub, texts)?, resolve(value, texts)?)
    } else {
        Name::Text(resolve(name, texts)?)
    };
    Ok(Some(Entry::Pair {
        role: resolve(role, texts)?,
        name,
    }))
}

/// A column of the list: the text an `{id}` names, or the column itself.
fn resolve<'a>(column: &'static str, texts: &'a Texts) -> Result<Text<'a>, Error> {
    let column = column.trim();
    let id = text_id(column);
    let text = id.map_or(Ok(column), |id| texts.get(id))?;
    Ok(Text { text, id })
}

fn text_id(column: &'static str) -> Option<&'static str> {
    column.strip_prefix('{')?.strip_suffix('}')
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use translation::{Texts, Translation};

    use super::{Entry, LIST, Name, ROLLS, entries, text_id};

    fn texts() -> Texts {
        Translation::english()
            .expect("the shipped translation")
            .credits
    }

    #[test]
    fn the_translation_has_every_text_and_no_other() {
        let used: BTreeSet<&str> = LIST
            .lines()
            .filter(|line| !line.starts_with('#'))
            .flat_map(|line| line.split(['=', '|', '>', '[']))
            .filter_map(|column| text_id(column.trim()))
            .collect();
        assert_eq!(used, texts().ids().collect());
    }

    #[test]
    fn every_roll_reads_and_the_sheet_rolls_break_once() {
        let texts = texts();
        for roll in ROLLS {
            let entries = entries(roll, &texts).expect("the list parses");
            assert!(!entries.is_empty(), "{roll}");
            let breaks = entries.iter().filter(|e| **e == Entry::Break).count();
            let expected = usize::from(roll.starts_with("sr_name") || roll == "sr_als_name");
            assert_eq!(breaks, expected, "{roll}");
        }
    }

    #[test]
    fn the_route_rolls_share_everything_before_the_break() {
        let texts = texts();
        let prefix = |roll| {
            let entries = entries(roll, &texts).expect("the list parses");
            let end = entries
                .iter()
                .position(|e| *e == Entry::Break)
                .expect("a break");
            entries[..end].to_vec()
        };
        assert_eq!(prefix("sr_name1"), prefix("sr_name2"));
        assert_eq!(prefix("sr_name1"), prefix("sr_name3"));
    }

    #[test]
    fn each_sheet_roll_ends_with_the_logo_block() {
        let texts = texts();
        for roll in ["sr_als_name", "sr_name1", "sr_name2", "sr_name3"] {
            let entries = entries(roll, &texts).expect("the list parses");
            assert!(
                entries.iter().any(|e| matches!(
                    e,
                    Entry::Pair {
                        name: Name::Logo,
                        ..
                    }
                )),
                "{roll}"
            );
        }
    }
}
