//! The check that a translated `Seen.txt` still has the structure of Steam's.
//!
//! Messages are matched to Steam's own English, and a translated line is then taken from the
//! same place in the translated script. So that place must hold the same line.

use std::collections::BTreeMap;

use reallive::Item;
use translation::{Place, Problem, quoted};

use super::seen::SeenText;

/// The first difference in each scene of `translated` that differs from that of `original`: other
/// lines, choices, voices or option counts, or another number of titles, names or glossary
/// entries.
#[must_use]
pub fn check(original: &SeenText, translated: &SeenText) -> BTreeMap<u16, Problem> {
    let problem = |scene: u16, what: String| {
        let place = Place::seen(format!("scene {scene}"));
        (scene, Problem::new(place, what))
    };
    let differing = original.scenes.iter().filter_map(|(&scene, items)| {
        let Some(other) = translated.scenes.get(&scene) else {
            let what = "is missing. Translate a copy of Steam's Seen.txt, and keep every scene.";
            return Some(problem(scene, what.to_owned()));
        };
        let counts = counts(original, scene)
            .into_iter()
            .zip(counts(translated, scene));
        let what = difference(items, other).or_else(|| {
            let ((what, count), (_, other)) = counts
                .into_iter()
                .find(|((_, count), (_, other))| count != other)?;
            Some(format!("sets {other} {what}, but Steam's sets {count}"))
        })?;
        Some(problem(
            scene,
            format!("{what}. Change only the text of a scene."),
        ))
    });
    let added = translated
        .scenes
        .keys()
        .filter(|scene| !original.scenes.contains_key(scene))
        .map(|&scene| problem(scene, "isn't in Steam's Seen.txt. Remove it.".to_owned()));
    differing.chain(added).collect()
}

/// How many of each kind of text a scene has outside its lines.
fn counts(text: &SeenText, scene: u16) -> [(&'static str, usize); 3] {
    let names = text.local_names.get(&scene).map_or(0, Vec::len);
    let definitions = text.definitions.get(&scene).map_or(0, Vec::len);
    [
        ("titles", text.titles.get(&scene).map_or(0, Vec::len)),
        ("character names", names),
        ("glossary entries", definitions),
    ]
}

/// The first difference between a scene's items and their translation.
fn difference(original: &[Item], translated: &[Item]) -> Option<String> {
    let voice =
        |koe: Option<u32>| koe.map_or_else(|| "no voice".to_owned(), |koe| format!("voice {koe}"));
    let mut pairs = original.iter().zip(translated).enumerate();
    let item = pairs.find_map(|(at, pair)| match pair {
        (Item::Line(line), Item::Line(other)) => (line.koe != other.koe).then(|| {
            format!(
                "has {} at line {at}, {}, but Steam's has {}",
                voice(other.koe),
                quoted(&other.plain_text()),
                voice(line.koe)
            )
        }),
        (Item::Choice(choice), Item::Choice(other)) => {
            let (count, other_count) = (choice.options.len(), other.options.len());
            (count != other_count).then(|| {
                format!(
                    "has {other_count} options at line {at}, {}, but Steam's has {count}",
                    quoted(&other.options.join(" / "))
                )
            })
        }
        (Item::Line(_), Item::Choice(other)) => Some(format!(
            "has a choice at line {at}, {}, but Steam's has text",
            quoted(&other.options.join(" / "))
        )),
        (Item::Choice(_), Item::Line(other)) => Some(format!(
            "has text at line {at}, {}, but Steam's has a choice",
            quoted(&other.plain_text())
        )),
    });
    item.or_else(|| {
        (original.len() != translated.len()).then(|| {
            format!(
                "has {} lines, but Steam's has {}",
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
                .values()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(check(&translated, &["Chica"]), [""; 0]);
        assert_eq!(
            check(&translated, &[]),
            [
                "scene 7: sets 0 character names, but Steam's sets 1. Change only the text of a \
              scene."
            ]
        );

        let edit = |items: Option<&mut Vec<Item>>, at: usize, item| {
            items.expect("a scene")[at] = item;
        };
        edit(translated.get_mut(&1), 0, line(Some(6), "Sí"));
        edit(translated.get_mut(&2), 2, choice(&["Sí"]));
        edit(translated.get_mut(&3), 2, line(None, "Sí"));
        translated.get_mut(&4).expect("a scene").pop();
        translated.remove(&5);
        translated.insert(9, Vec::new());
        assert_eq!(
            check(&translated, &["Chica"]),
            [
                "scene 1: has voice 6 at line 0, \"Sí\", but Steam's has voice 5. Change only the \
                 text of a scene.",
                "scene 2: has 1 options at line 2, \"Sí\", but Steam's has 2. Change only the text \
                 of a scene.",
                "scene 3: has text at line 2, \"Sí\", but Steam's has a choice. Change only the \
                 text of a scene.",
                "scene 4: has 2 lines, but Steam's has 3. Change only the text of a scene.",
                "scene 5: is missing. Translate a copy of Steam's Seen.txt, and keep every scene.",
                "scene 9: isn't in Steam's Seen.txt. Remove it.",
            ]
        );
    }
}
