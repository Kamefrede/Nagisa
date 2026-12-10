//! The cards' names in Steam's own English, read from the player's `Gameexe.ini` and `Seen.txt`.
//!
//! `#NAMAE` gives the English of each Japanese speaker tag, but not every family or given name is
//! a tag of its own. A missing part is the capitalised word Steam's script most often writes
//! next to the known part, mid-sentence: "Kotomi Ichinose" after "Kotomi".

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use reallive::{Item, Seen};

use crate::Error;

/// A card's name as the kanji show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kanji {
    pub family: &'static str,
    pub given: &'static str,
}

/// The English name for each of `cards`, given name first as Steam writes it.
///
/// # Errors
///
/// When `Gameexe.ini` or `Seen.txt` can't be read, a scene doesn't walk, or a name can't be found.
pub fn english(steam: &Path, cards: &[Kanji]) -> Result<Vec<String>, Error> {
    let read = |name: &str| {
        let path = steam.join(name);
        std::fs::read(&path).map_err(|source| Error::Io { path, source })
    };
    let table: HashMap<String, String> =
        reallive::names(&read("Gameexe.ini")?).into_iter().collect();
    let seen = Seen::new(read("Seen.txt")?)?;
    let mut lines = Vec::new();
    for number in seen.scene_numbers() {
        let Some(scene) = seen.scene(number)? else {
            continue;
        };
        for item in scene.items()? {
            if let Item::Line(line) = item {
                lines.push(line.plain_text());
            }
        }
    }
    cards
        .iter()
        .map(|card| {
            let family = table.get(card.family);
            let given = table.get(card.given);
            let missing = Error::Name {
                family: card.family,
                given: card.given,
            };
            let (given, family) = match (given, family) {
                (Some(given), Some(family)) => (given.clone(), family.clone()),
                (Some(given), None) => {
                    let family = neighbour(&lines, given, Side::After).ok_or(missing)?;
                    (given.clone(), family)
                }
                (None, Some(family)) => {
                    let given = neighbour(&lines, family, Side::Before).ok_or(missing)?;
                    (given, family.clone())
                }
                (None, None) => return Err(missing),
            };
            Ok(format!("{given} {family}"))
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Side {
    Before,
    After,
}

/// The capitalised word most often written right before or after `known` in `lines`. Only pairs
/// after a word ending in a lowercase letter or a comma count, so a sentence's first word doesn't
/// pass for a name. Ties go to the word that sorts first.
fn neighbour(lines: &[String], known: &str, side: Side) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for line in lines {
        let words: Vec<&str> = line.split(' ').collect();
        for index in 1..words.len().saturating_sub(1) {
            let (first, second) = (letters(words[index]), letters(words[index + 1]));
            let candidate = match side {
                Side::After if first == known => second,
                Side::Before if second == known => first,
                _ => continue,
            };
            if is_name(candidate) && mid_sentence(words[index - 1]) {
                *counts.entry(candidate).or_default() += 1;
            }
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
        .map(|(word, _)| word.to_owned())
}

/// The letters a word starts with: "Ichinose" of "Ichinose." or "Ichinose's".
fn letters(word: &str) -> &str {
    let end = word
        .find(|ch: char| !ch.is_ascii_alphabetic())
        .unwrap_or(word.len());
    &word[..end]
}

/// A capitalised word, such as "Ichinose".
fn is_name(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|first| first.is_ascii_uppercase())
        && word.len() > 1
        && chars.all(|ch| ch.is_ascii_lowercase())
}

/// Whether a pair after `word` sits mid-sentence: `word` ends in a lowercase letter or a comma.
fn mid_sentence(word: &str) -> bool {
    word.ends_with(|ch: char| ch.is_ascii_lowercase() || ch == ',')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|&line| line.to_owned()).collect()
    }

    #[test]
    fn finds_the_family_name_after_the_given_name() {
        let script = lines(&[
            "I am Kotomi Ichinose.",
            "She said, Kotomi Ichinose, again.",
            "Kotomi Mark that.",
        ]);
        assert_eq!(
            neighbour(&script, "Kotomi", Side::After).as_deref(),
            Some("Ichinose")
        );
    }

    #[test]
    fn skips_sentence_starts_before_the_family_name() {
        let script = lines(&[
            "As Sunohara said.",
            "As Sunohara said.",
            "Then I saw Youhei Sunohara there.",
        ]);
        assert_eq!(
            neighbour(&script, "Sunohara", Side::Before).as_deref(),
            Some("Youhei")
        );
    }
}
