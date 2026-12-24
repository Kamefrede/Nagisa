//! The check that a translated `Seen.txt` still has the structure of Steam's.
//!
//! Messages are matched to Steam's own English, and a translated line is then taken from the
//! same place in the translated script. So that place must hold the same line.

use std::fmt::Write as _;

use reallive::Item;

use super::seen::SeenText;

/// How many differing scenes the error describes.
const DESCRIBED_MAX: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "translation/Seen.txt doesn't have the structure of Steam's Seen.txt. Translate a copy of \
     that file, and change only its text.{0}"
)]
pub struct StructureError(String);

/// Checks that `translated` has the scenes of `original`, each with the same lines, choices,
/// voices, option counts, titles, names and glossary entries.
///
/// # Errors
///
/// Fails with the first difference in each of the first scenes that differ.
pub fn check(original: &SeenText, translated: &SeenText) -> Result<(), StructureError> {
    let missing = original.scenes.iter().filter_map(|(&scene, items)| {
        let Some(other) = translated.scenes.get(&scene) else {
            return Some((scene, "is missing".to_owned()));
        };
        let counts = counts(original, scene)
            .into_iter()
            .zip(counts(translated, scene));
        let what = difference(items, other).or_else(|| {
            let ((what, count), (_, other)) = counts
                .into_iter()
                .find(|((_, count), (_, other))| count != other)?;
            Some(format!("sets {other} {what} instead of {count}"))
        })?;
        Some((scene, what))
    });
    let added = translated
        .scenes
        .keys()
        .filter(|scene| !original.scenes.contains_key(scene))
        .map(|&scene| (scene, "isn't in Steam's file".to_owned()));
    let differing: Vec<(u16, String)> = missing.chain(added).collect();
    if differing.is_empty() {
        return Ok(());
    }
    let mut message = String::new();
    for (scene, what) in differing.iter().take(DESCRIBED_MAX) {
        let _ = write!(message, "\n  Scene {scene} {what}.");
    }
    if differing.len() > DESCRIBED_MAX {
        let _ = write!(
            message,
            "\n  {} more scenes differ.",
            differing.len() - DESCRIBED_MAX
        );
    }
    Err(StructureError(message))
}

/// How many of each kind of text a scene has outside its lines.
fn counts(text: &SeenText, scene: u16) -> [(&'static str, usize); 3] {
    let names = text.local_names.get(&scene).map_or(0, Vec::len);
    let definitions = text.definitions.get(&scene).map_or(0, Vec::len);
    [
        ("titles", text.titles.count(scene)),
        ("character names", names),
        ("glossary entries", definitions),
    ]
}

/// The first difference between a scene's items and their translation.
fn difference(original: &[Item], translated: &[Item]) -> Option<String> {
    let mut pairs = original.iter().zip(translated).enumerate();
    let item = pairs.find_map(|(at, pair)| match pair {
        (Item::Line(line), Item::Line(other)) => (line.koe != other.koe).then(|| {
            let voice = |koe: Option<u32>| {
                koe.map_or_else(|| "no voice".to_owned(), |koe| format!("voice {koe}"))
            };
            format!(
                "has {} at line {at} instead of {}",
                voice(other.koe),
                voice(line.koe)
            )
        }),
        (Item::Choice(choice), Item::Choice(other)) => {
            let (count, other) = (choice.options.len(), other.options.len());
            (count != other).then(|| format!("has {other} options at line {at} instead of {count}"))
        }
        (Item::Line(_), Item::Choice(_)) => {
            Some(format!("has a choice at line {at} instead of text"))
        }
        (Item::Choice(_), Item::Line(_)) => {
            Some(format!("has text at line {at} instead of a choice"))
        }
    });
    item.or_else(|| {
        (original.len() != translated.len()).then(|| {
            format!(
                "has {} lines instead of {}",
                translated.len(),
                original.len()
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use reallive::{Choice, Line, Segment};

    use super::*;

    fn line(koe: Option<u32>, text: &str) -> Item {
        Item::Line(Line {
            koe,
            speaker: None,
            segments: vec![Segment::Text(text.to_owned())],
        })
    }

    fn choice(options: &[&str]) -> Item {
        Item::Choice(Choice {
            options: options.iter().map(|&option| option.to_owned()).collect(),
        })
    }

    #[test]
    fn a_script_with_other_lines_names_the_scenes_that_differ() {
        let scene =
            |yes: &str, no: &str| vec![line(Some(5), yes), line(None, no), choice(&[yes, no])];
        let original: BTreeMap<u16, Vec<Item>> =
            (1..=7).map(|number| (number, scene("Yes", "No"))).collect();
        let mut translated: BTreeMap<u16, Vec<Item>> =
            (1..=7).map(|number| (number, scene("Sí", "No"))).collect();
        let script = |scenes: &BTreeMap<u16, Vec<Item>>, names: &[&str]| SeenText {
            scenes: scenes.clone(),
            local_names: BTreeMap::from([(7, names.iter().map(ToString::to_string).collect())]),
            ..SeenText::default()
        };
        let check = |translated: &BTreeMap<u16, Vec<Item>>, names: &[&str]| {
            check(&script(&original, &["Girl"]), &script(translated, names))
                .map_err(|error| error.to_string())
        };
        assert_eq!(check(&translated, &["Chica"]), Ok(()));
        assert!(
            check(&translated, &[])
                .expect_err("differs")
                .ends_with("\n  Scene 7 sets 0 character names instead of 1.")
        );

        let edit = |items: Option<&mut Vec<Item>>, at: usize, item| {
            items.expect("a scene")[at] = item;
        };
        edit(translated.get_mut(&1), 0, line(Some(6), "Sí"));
        edit(translated.get_mut(&2), 2, choice(&["Sí"]));
        edit(translated.get_mut(&3), 2, line(None, "Sí"));
        translated.get_mut(&4).expect("a scene").pop();
        translated.remove(&5);
        translated.remove(&6);
        translated.insert(9, Vec::new());
        let message = check(&translated, &["Chica"]).expect_err("differs");
        let details: Vec<&str> = message.lines().skip(1).collect();
        assert_eq!(
            details,
            [
                "  Scene 1 has voice 6 at line 0 instead of voice 5.",
                "  Scene 2 has 1 options at line 2 instead of 2.",
                "  Scene 3 has text at line 2 instead of a choice.",
                "  Scene 4 has 2 lines instead of 3.",
                "  Scene 5 is missing.",
                "  2 more scenes differ.",
            ]
        );
    }
}
