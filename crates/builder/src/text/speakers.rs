//! Speaker names: the Vita's Japanese name plates in English.
//!
//! Steam tags each line with the same Japanese speaker string the Vita uses and shows the
//! English name `Gameexe.ini`'s `#NAMAE` table gives it. The protagonist's names stay
//! placeholders (`＊Ａ`, `＊Ｂ`), and so do the names the scripts set at run time (`％Ａ`…), so
//! name entry keeps working.

use std::collections::HashMap;

/// What the Vita writes between combined speakers.
const SEPARATORS: [char; 2] = ['・', '＆'];
/// Placeholders the engine fills in at run time.
const PLACEHOLDERS: [char; 2] = ['＊', '％'];

#[derive(Debug)]
pub struct Speakers {
    names: HashMap<String, String>,
    joiner: String,
}

impl Speakers {
    /// `names` holds `Gameexe.ini`'s (Japanese, English) pairs, from [`reallive::names`].
    /// `joiner` goes between the speakers of a line several characters say together. The engine
    /// joins the speakers of a message's parts with it too, once the eboot patch replaces its
    /// Japanese separator ([`crate::strings::SPEAKER_JOINER`]).
    #[must_use]
    pub fn new(names: &[(String, String)], joiner: &str) -> Self {
        Self {
            names: names.iter().cloned().collect(),
            joiner: joiner.to_owned(),
        }
    }

    /// The English plate for a Vita speaker, or `None` when the table has no name for it.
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
            return Some(english.clone());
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
        self.names.get(part).cloned()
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
    use super::*;

    fn speakers() -> Speakers {
        let pairs = [
            ("渚", "Nagisa"),
            ("美佐枝", "Misae"),
            ("＊Ｂ・美佐枝", "Tomoya & Misae"),
            ("＊Ｂ・春原", "＊Ｂ & Sunohara"),
            ("春原", "Sunohara"),
        ];
        Speakers::new(
            &pairs.map(|(japanese, english)| (japanese.to_owned(), english.to_owned())),
            " & ",
        )
    }

    #[test]
    fn maps_names_and_keeps_placeholders() {
        let speakers = speakers();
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
        let speakers = speakers();
        assert_eq!(
            speakers.english("＊Ｂ・美佐枝").as_deref(),
            Some("＊Ｂ & Misae")
        );
        assert_eq!(
            speakers.english("渚＆春原").as_deref(),
            Some("Nagisa & Sunohara")
        );
    }
}
