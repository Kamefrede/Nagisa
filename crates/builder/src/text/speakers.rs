//! Speaker names: the Vita's Japanese name plates in the patch's language.
//!
//! Steam tags each line with the same Japanese speaker string the Vita uses and shows the
//! English name `Gameexe.ini`'s `#NAMAE` table gives it. The `speakers` section of
//! `translation.json` can give each English name another. The protagonist's names stay
//! placeholders (`＊Ａ`, `＊Ｂ`), and so do the names the scripts set at run time (`％Ａ`…), so
//! name entry keeps working.

use std::collections::HashMap;

use translation::{Place, Texts};

/// What the Vita writes between combined speakers.
const SEPARATORS: [char; 2] = ['・', '＆'];
/// What Steam's English writes between combined speakers.
const STEAM_JOINER: &str = " & ";
/// Placeholders the engine fills in at run time.
const PLACEHOLDERS: [char; 2] = ['＊', '％'];

#[derive(Debug)]
pub struct Speakers {
    names: HashMap<String, String>,
    own: Texts,
    joiner: String,
}

impl Speakers {
    /// The entries of the translation that `plate` shows ([`place`]).
    #[must_use]
    pub fn place(&self, plate: &str) -> Place {
        place(plate, &self.own, &self.joiner)
    }

    /// `names` holds `Gameexe.ini`'s (Japanese, English) pairs, from [`reallive::names`], and
    /// `own` the translation's names by those English ones.
    /// `joiner` goes between the speakers of a line several characters say together. The engine
    /// joins the speakers of a message's parts with it too, once the eboot patch replaces its
    /// Japanese separator ([`crate::strings::SPEAKER_JOINER`]).
    #[must_use]
    pub fn new(names: &[(String, String)], own: &Texts, joiner: &str) -> Self {
        Self {
            names: names.iter().cloned().collect(),
            own: own.clone(),
            joiner: joiner.to_owned(),
        }
    }

    /// The new plate for a Vita speaker, or `None` when the table has no name for it.
    ///
    /// A plate that holds a placeholder is translated part by part when the table's entry spells
    /// the protagonist's default name out: `＊Ｂ・美佐枝` reads "Tomoya & Misae" in Steam's
    /// table, which would break name entry.
    #[must_use]
    pub fn english(&self, speaker: &str) -> Option<String> {
        if speaker.is_empty() || is_placeholder(speaker) {
            return Some(speaker.to_owned());
        }
        let keeps_placeholders =
            |english: &&String| !has_placeholder(speaker) || has_placeholder(english);
        if let Some(english) = self.names.get(speaker).filter(keeps_placeholders) {
            return Some(self.translate(english));
        }
        let parts: Vec<&str> = speaker.split(SEPARATORS).collect();
        if parts.len() < 2 {
            return None;
        }
        let english: Option<Vec<String>> = parts.into_iter().map(|part| self.part(part)).collect();
        Some(english?.join(&self.joiner))
    }

    fn part(&self, part: &str) -> Option<String> {
        if is_placeholder(part) {
            return Some(part.to_owned());
        }
        self.names.get(part).map(|english| self.translate(english))
    }

    /// The translation's name for one of Steam's: for the whole of it, or else for each speaker
    /// it joins.
    fn translate(&self, english: &str) -> String {
        let own = |name| self.own.own(name).unwrap_or(name);
        if let Some(whole) = self.own.own(english) {
            return whole.to_owned();
        }
        let parts: Vec<&str> = english.split(STEAM_JOINER).map(own).collect();
        parts.join(&self.joiner)
    }
}

/// The entries of `own` that name the speakers of `plate`, joined with `joiner`. The joiner itself
/// when they are all Steam's.
#[must_use]
pub fn place(plate: &str, own: &Texts, joiner: &str) -> Place {
    let names: Vec<&str> = plate.split(joiner).chain([plate]).collect();
    let entries: Vec<String> = own
        .ids()
        .filter(|&id| own.own(id).is_some_and(|name| names.contains(&name)))
        .map(|id| own.name(id))
        .collect();
    if entries.is_empty() {
        Place::json("system.speaker_joiner")
    } else {
        Place::json(entries.join(", "))
    }
}

fn has_placeholder(text: &str) -> bool {
    text.contains(PLACEHOLDERS)
}

/// `＊Ａ`, `＊Ｂ`, `％Ａ`…: a placeholder mark and one full-width capital letter, possibly
/// several in a row.
fn is_placeholder(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    !chars.is_empty()
        && chars.len().is_multiple_of(2)
        && chars
            .chunks(2)
            .all(|pair| PLACEHOLDERS.contains(&pair[0]) && ('Ａ'..='Ｚ').contains(&pair[1]))
}

#[cfg(test)]
mod tests {
    use translation::Translation;

    use super::*;

    fn speakers(own: &str, joiner: &str) -> Speakers {
        let translation = format!(r#"{{"language": "Test", "speakers": {{{own}}}}}"#);
        let pairs = [
            ("渚", "Nagisa"),
            ("美佐枝", "Misae"),
            ("＊Ｂ・美佐枝", "Tomoya & Misae"),
            ("＊Ｂ・春原", "＊Ｂ & Sunohara"),
            ("春原", "Sunohara"),
            ("合唱部員２、３", "Chorus Club's Member 2 & 3"),
        ];
        Speakers::new(
            &pairs.map(|(japanese, english)| (japanese.to_owned(), english.to_owned())),
            &Translation::parse(&translation).expect("parses").speakers,
            joiner,
        )
    }

    #[test]
    fn maps_names_and_keeps_placeholders() {
        let speakers = speakers("", " & ");
        assert_eq!(speakers.english("渚").as_deref(), Some("Nagisa"));
        assert_eq!(speakers.english("＊Ｂ").as_deref(), Some("＊Ｂ"));
        assert_eq!(speakers.english("％Ａ").as_deref(), Some("％Ａ"));
        assert_eq!(speakers.english("").as_deref(), Some(""));
        assert_eq!(
            speakers.english("＊Ｂ・春原").as_deref(),
            Some("＊Ｂ & Sunohara")
        );
        assert_eq!(speakers.english("謎"), None);
    }

    #[test]
    fn never_spells_out_the_protagonist() {
        let speakers = speakers("", " & ");
        assert_eq!(
            speakers.english("＊Ｂ・美佐枝").as_deref(),
            Some("＊Ｂ & Misae")
        );
        assert_eq!(
            speakers.english("渚＆春原").as_deref(),
            Some("Nagisa & Sunohara")
        );
    }

    #[test]
    fn a_translation_renames_whole_plates_and_each_joined_speaker() {
        let speakers = speakers(
            r#""Sunohara": "Rubio", "Misae": "Doña Misae", "Chorus Club's Member 2 & 3": "Coro""#,
            " y ",
        );
        let plate = |japanese| speakers.english(japanese).expect("a known speaker");
        assert_eq!(plate("春原"), "Rubio");
        assert_eq!(plate("渚"), "Nagisa");
        assert_eq!(plate("渚＆春原"), "Nagisa y Rubio");
        assert_eq!(plate("＊Ｂ・春原"), "＊Ｂ y Rubio");
        assert_eq!(plate("＊Ｂ・美佐枝"), "＊Ｂ y Doña Misae");
        assert_eq!(plate("合唱部員２、３"), "Coro");
        let entries = |shown| super::place(shown, &speakers.own, &speakers.joiner).entry;
        assert_eq!(
            entries("Doña Misae y Rubio"),
            "speakers.Misae, speakers.Sunohara"
        );
        assert_eq!(entries("Nagisa y ＊Ｂ"), "system.speaker_joiner");
    }
}
