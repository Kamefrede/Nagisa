//! The text of the patch that a translator can change: the contents of the `translation/` folder.
//!
//! `translation.json` holds the text Nagisa writes itself: the game's prompts, save dates, story
//! lines Steam lacks, and the words in redrawn images, manual pages and credits. It also has a
//! blank entry for each speaker name, save label, glossary entry, opening name card and name the
//! scripts swap, which are Steam's text unless the file fills them in. `Seen.txt`, when the folder has one, is a
//! translated copy of Steam's script.
//!
//! Every text has an ID, which the builder's tables name. [`Translation::parse`] lays a file over
//! the English this repo ships, and converts the file's readable tokens, such as `{break}`, into
//! the control codes of each text's consumer. `docs/technical.md#the-translation-folder` lists the
//! tokens.

mod tokens;

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

/// The English this repo ships. Its IDs are the only ones a translation may use.
const ENGLISH: &str = include_str!("../../../translation/translation.json");

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("couldn't read {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("translation.json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("translation.json has no {0}")]
    Missing(String),
    #[error("translation.json: {0} is no text of this patch. Check its spelling")]
    Unknown(String),
    #[error("translation.json: {entry} has the unknown token {token}")]
    UnknownToken { entry: String, token: String },
    #[error(
        "translation.json: {0} has a backslash or control character. Write a line break as \
         {{break}}, and see docs/technical.md for the other tokens"
    )]
    RawCode(String),
    #[error("translation.json: {0} must be one character, and so must what it stands for")]
    Character(String),
    #[error("translation.json: {0} isn't named <script ID in hex>:<message ID>")]
    LineId(String),
    #[error("translation.json: {0} and {1} name the same line")]
    SameLine(String, String),
}

/// A story line: its script archive ID and message ID.
pub type LineId = (u32, u32);

/// The text of a translation, with every token converted.
#[derive(Debug, Clone)]
pub struct Translation {
    pub language: String,
    /// The translated copy of Steam's `Seen.txt`.
    pub seen: Option<PathBuf>,
    /// What the characters of the translated `Seen.txt` stand for, where it stores a letter as
    /// another character. No other text uses it.
    pub characters: BTreeMap<char, char>,
    /// The game's own prompts and labels. The glossary notice and the names the scripts swap are
    /// blank when they are Steam's.
    pub system: Texts,
    pub dates: Dates,
    /// Save labels that are no date. Blank ones are Steam's.
    pub save_labels: Texts,
    /// Speaker names by Steam's English. Blank ones are Steam's.
    pub speakers: Texts,
    /// Story lines, those of the English file and any the translation adds.
    pub lines: BTreeMap<LineId, String>,
    /// The names on the opening's cards. Blank ones are Steam's.
    pub opening_cards: Texts,
    pub credits: Texts,
    /// The entries that the file leaves out or blank, so they stay in English. None when the file
    /// is the one this repo ships.
    pub untranslated: Vec<String>,
    glossary: BTreeMap<String, Texts>,
    images: BTreeMap<String, Texts>,
    manual: BTreeMap<String, Texts>,
}

/// One group of texts by ID.
#[derive(Debug, Clone)]
pub struct Texts {
    /// The group's place in the file, such as `images.config_text`.
    group: String,
    texts: BTreeMap<String, String>,
}

/// How save labels and save slots write dates.
#[derive(Debug, Clone)]
pub struct Dates {
    /// From January to December.
    pub months: Vec<String>,
    /// `monday` to `sunday`.
    pub weekdays: Texts,
    /// From January to December, for the save slots' time stamps.
    pub short_months: Vec<String>,
    /// A save slot's date, with the bytes 1, 2 and 3 for the month, day and year.
    pub save_slot: String,
    label: String,
}

#[derive(PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    language: String,
    #[serde(default)]
    characters: Entries<String>,
    #[serde(default)]
    system: Entries<String>,
    #[serde(default)]
    dates: DatesFile,
    #[serde(default)]
    save_labels: Entries<String>,
    #[serde(default)]
    speakers: Entries<String>,
    #[serde(default)]
    lines: Entries<String>,
    #[serde(default)]
    glossary: Entries<Entries<String>>,
    #[serde(default)]
    opening_cards: Entries<String>,
    #[serde(default)]
    images: Entries<Entries<String>>,
    #[serde(default)]
    manual: Entries<Entries<String>>,
    #[serde(default)]
    credits: Entries<String>,
}

#[derive(Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DatesFile {
    months: [String; 12],
    weekdays: Entries<String>,
    label: String,
    short_months: [String; 12],
    save_slot: String,
}

/// A JSON object whose keys must differ. `serde_json` keeps the last of two equal keys, which
/// would silently drop a text.
#[derive(PartialEq)]
struct Entries<T>(BTreeMap<String, T>);

impl<T> Default for Entries<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Entries<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(EntriesVisitor(PhantomData))
    }
}

struct EntriesVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for EntriesVisitor<T> {
    type Value = Entries<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut entries = BTreeMap::new();
        while let Some(id) = map.next_key::<String>()? {
            if entries.contains_key(&id) {
                return Err(A::Error::custom(format_args!("`{id}` appears twice")));
            }
            entries.insert(id, map.next_value()?);
        }
        Ok(Entries(entries))
    }
}

/// Turns a token's name into the code it stands for, or `None` when it is no token.
type Token = fn(&str) -> Option<String>;

impl Translation {
    /// The English this repo ships.
    ///
    /// # Errors
    ///
    /// Fails as [`Self::parse`] does.
    pub fn english() -> Result<Self, Error> {
        Self::parse(ENGLISH)
    }

    /// Reads the folder a translator fills. Without a `translation.json` in it, or without the
    /// folder, every text is the English this repo ships.
    ///
    /// # Errors
    ///
    /// Fails when `translation.json` can't be read, and as [`Self::parse`] does.
    pub fn load(folder: &Path) -> Result<Self, Error> {
        let path = folder.join("translation.json");
        let mut translation = match fs::read_to_string(&path) {
            Ok(json) => Self::parse(&json)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::english()?,
            Err(source) => return Err(Error::Read { path, source }),
        };
        let seen = folder.join("Seen.txt");
        if seen.is_file() {
            translation.seen = Some(seen);
            let from_seen = translation.system.steams();
            translation.untranslated.retain(|entry| {
                !entry.starts_with("save_labels.")
                    && !entry.starts_with("glossary.")
                    && !from_seen.contains(entry)
            });
        }
        Ok(translation)
    }

    /// Reads the text of a `translation.json`. Entries that are blank or missing keep the English.
    ///
    /// # Errors
    ///
    /// Fails when the JSON does not parse, repeats an ID, or has an ID or token this crate doesn't
    /// know, and when a text has a raw control code.
    pub fn parse(json: &str) -> Result<Self, Error> {
        let english: File = serde_json::from_str(ENGLISH)?;
        let file: File = serde_json::from_str(json)?;
        let shipped = file == english;
        let mut merge = Merge {
            untranslated: Vec::new(),
        };
        let none = tokens::none;
        let image = |token: &str| Some(tokens::image(token));
        Ok(Self {
            language: file.language,
            seen: None,
            characters: characters(file.characters)?,
            system: merge.texts("system", english.system, file.system, tokens::system)?,
            dates: merge.dates(english.dates, file.dates)?,
            save_labels: merge.texts("save_labels", english.save_labels, file.save_labels, none)?,
            speakers: merge.texts("speakers", english.speakers, file.speakers, none)?,
            lines: merge.lines(english.lines, file.lines)?,
            glossary: merge.groups("glossary", english.glossary, file.glossary, none)?,
            opening_cards: merge.texts(
                "opening_cards",
                english.opening_cards,
                file.opening_cards,
                none,
            )?,
            images: merge.groups("images", english.images, file.images, image)?,
            manual: merge.groups("manual", english.manual, file.manual, image)?,
            credits: merge.texts("credits", english.credits, file.credits, none)?,
            untranslated: if shipped {
                Vec::new()
            } else {
                merge.untranslated
            },
        })
    }

    /// The texts of the image called `id`.
    ///
    /// # Errors
    ///
    /// Fails when the file has no such image.
    pub fn image(&self, id: &str) -> Result<&Texts, Error> {
        self.images
            .get(id)
            .ok_or_else(|| Error::Missing(format!("images.{id}")))
    }

    /// The texts of a manual page.
    ///
    /// # Errors
    ///
    /// Fails when the file has no such page.
    pub fn manual_page(&self, page: u16) -> Result<&Texts, Error> {
        let id = format!("page_{page:03}");
        self.manual
            .get(&id)
            .ok_or_else(|| Error::Missing(format!("manual.{id}")))
    }

    /// The `term` and `text` of a glossary entry, by the number the Dangopedia page shows. Blank
    /// ones are Steam's.
    ///
    /// # Errors
    ///
    /// Fails when the file has no such entry.
    pub fn glossary_entry(&self, number: i32) -> Result<&Texts, Error> {
        self.glossary
            .get(&number.to_string())
            .ok_or_else(|| Error::Missing(format!("glossary.{number}")))
    }

    /// The names of every image and manual text, such as `images.config_text.font`.
    pub fn drawn_texts(&self) -> impl Iterator<Item = String> {
        self.images
            .values()
            .chain(self.manual.values())
            .flat_map(|texts| texts.ids().map(|id| texts.name(id)))
    }
}

impl Texts {
    /// The text called `id`.
    ///
    /// # Errors
    ///
    /// Fails when the group has no such text.
    pub fn get(&self, id: &str) -> Result<&str, Error> {
        self.texts
            .get(id)
            .map(String::as_str)
            .ok_or_else(|| Error::Missing(self.name(id)))
    }

    /// The text called `id` of a group that is Steam's text, or `None` when it stays Steam's.
    #[must_use]
    pub fn own(&self, id: &str) -> Option<&str> {
        self.texts
            .get(id)
            .map(String::as_str)
            .filter(|text| !text.is_empty())
    }

    /// The names of the texts that are blank, so they stay Steam's.
    fn steams(&self) -> Vec<String> {
        self.ids()
            .filter(|id| self.own(id).is_none())
            .map(|id| self.name(id))
            .collect()
    }

    /// Where the text called `id` sits in the file, for error messages.
    #[must_use]
    pub fn name(&self, id: &str) -> String {
        format!("{}.{id}", self.group)
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }
}

impl Dates {
    /// A save label's date.
    #[must_use]
    pub fn label(&self, month: &str, day: usize, weekday: &str) -> String {
        let day = day.to_string();
        [("month", month), ("day", &day), ("weekday", weekday)]
            .into_iter()
            .fold(self.label.clone(), |label, (token, value)| {
                label.replace(&format!("{{{token}}}"), value)
            })
    }
}

/// Lays a translator's texts over the English ones, and converts them.
struct Merge {
    /// The entries that stay in English.
    untranslated: Vec<String>,
}

impl Merge {
    fn text(
        &mut self,
        entry: String,
        english: String,
        given: Option<String>,
        token: Token,
    ) -> Result<String, Error> {
        let text = if let Some(given) = given.filter(|text| !text.trim().is_empty()) {
            given
        } else {
            self.untranslated.push(entry.clone());
            english
        };
        if text.contains(|ch: char| ch == '\\' || ch.is_control()) {
            return Err(Error::RawCode(entry));
        }
        tokens::convert(&text, token).map_err(|token| Error::UnknownToken {
            entry,
            token: token.to_owned(),
        })
    }

    fn texts(
        &mut self,
        group: &str,
        english: Entries<String>,
        mut given: Entries<String>,
        token: Token,
    ) -> Result<Texts, Error> {
        let mut texts = Texts {
            group: group.to_owned(),
            texts: BTreeMap::new(),
        };
        for (id, english) in english.0 {
            let text = self.text(texts.name(&id), english, given.0.remove(&id), token)?;
            texts.texts.insert(id, text);
        }
        given
            .0
            .into_keys()
            .next()
            .map_or(Ok(()), |id| Err(Error::Unknown(texts.name(&id))))?;
        Ok(texts)
    }

    fn groups(
        &mut self,
        section: &str,
        english: Entries<Entries<String>>,
        mut given: Entries<Entries<String>>,
        token: Token,
    ) -> Result<BTreeMap<String, Texts>, Error> {
        let mut groups = BTreeMap::new();
        for (id, english) in english.0 {
            let given = given.0.remove(&id).unwrap_or_default();
            let texts = self.texts(&format!("{section}.{id}"), english, given, token)?;
            groups.insert(id, texts);
        }
        given.0.into_keys().next().map_or(Ok(groups), |id| {
            Err(Error::Unknown(format!("{section}.{id}")))
        })
    }

    fn dates(&mut self, english: DatesFile, given: DatesFile) -> Result<Dates, Error> {
        let months = self.months("dates.months", english.months, given.months)?;
        let weekdays = self.texts(
            "dates.weekdays",
            english.weekdays,
            given.weekdays,
            tokens::none,
        )?;
        let label = self.text(
            "dates.label".to_owned(),
            english.label,
            Some(given.label),
            tokens::date,
        )?;
        let short_months = self.months(
            "dates.short_months",
            english.short_months,
            given.short_months,
        )?;
        let save_slot = self.text(
            "dates.save_slot".to_owned(),
            english.save_slot,
            Some(given.save_slot),
            tokens::save_slot,
        )?;
        Ok(Dates {
            months,
            weekdays,
            short_months,
            save_slot,
            label,
        })
    }

    fn months(
        &mut self,
        group: &str,
        english: [String; 12],
        given: [String; 12],
    ) -> Result<Vec<String>, Error> {
        (1..)
            .zip(english.into_iter().zip(given))
            .map(|(number, (english, given))| {
                let entry = format!("{group}.{number}");
                self.text(entry, english, Some(given), tokens::none)
            })
            .collect()
    }

    /// Unlike the other sections, `lines` may name texts the English file doesn't have. The
    /// builder checks that each names a message.
    fn lines(
        &mut self,
        english: Entries<String>,
        given: Entries<String>,
    ) -> Result<BTreeMap<LineId, String>, Error> {
        let mut given = by_message(given)?;
        let mut lines = BTreeMap::new();
        for (message, (entry, english)) in by_message(english)? {
            let given = given.remove(&message).map(|(_, text)| text);
            lines.insert(message, self.text(entry, english, given, tokens::story)?);
        }
        for (message, (entry, text)) in given {
            if !text.trim().is_empty() {
                let text = self.text(entry, String::new(), Some(text), tokens::story)?;
                lines.insert(message, text);
            }
        }
        Ok(lines)
    }
}

fn characters(entries: Entries<String>) -> Result<BTreeMap<char, char>, Error> {
    let single = |text: &str| {
        let mut chars = text.chars();
        chars.next().filter(|_| chars.next().is_none())
    };
    entries
        .0
        .into_iter()
        .map(|(stored, shown)| {
            single(&stored)
                .zip(single(&shown))
                .ok_or_else(|| Error::Character(format!("characters.{stored}")))
        })
        .collect()
}

/// The entry's name and the text of each story line.
fn by_message(lines: Entries<String>) -> Result<BTreeMap<LineId, (String, String)>, Error> {
    let message = |id: &str| -> Option<LineId> {
        let (script, message) = id.split_once(':')?;
        Some((u32::from_str_radix(script, 16).ok()?, message.parse().ok()?))
    };
    let mut by_message = BTreeMap::new();
    for (id, text) in lines.0 {
        let entry = format!("lines.{id}");
        let Some(message) = message(&id) else {
            return Err(Error::LineId(entry));
        };
        if let Some((other, _)) = by_message.insert(message, (entry.clone(), text)) {
            return Err(Error::SameLine(other, entry));
        }
    }
    Ok(by_message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_parses() {
        let english = Translation::english().unwrap();
        assert_eq!(english.language, "English");
        assert_eq!(english.dates.label("April", 14, "Mon."), "April 14 (Mon.)");
        assert_eq!(english.lines[&(0x0658_EF23, 58)], r"\s156*WHACK*!!");
        assert_eq!(english.untranslated, [""; 0]);
    }

    /// The repo holds none of Steam's text, so these sections ship blank.
    #[test]
    fn the_shipped_file_leaves_steams_text_blank() {
        let english = Translation::english().unwrap();
        let steam = [
            &english.save_labels,
            &english.speakers,
            &english.opening_cards,
        ];
        for texts in steam.into_iter().chain(english.glossary.values()) {
            for id in texts.ids() {
                assert_eq!(texts.own(id), None, "{}", texts.name(id));
            }
        }
        assert_eq!(english.system.own("glossary_notice"), None);
        assert_eq!(english.system.own("name_girl"), None);
    }

    #[test]
    fn only_a_file_that_differs_from_the_shipped_one_has_untranslated_entries() {
        assert_eq!(
            Translation::parse(ENGLISH).unwrap().untranslated,
            [""; 0],
            "its blank entries are Steam's text, which is English already"
        );
        let edited = ENGLISH.replace(r#""yes": "Yes""#, r#""yes": "Yeah""#);
        let untranslated = Translation::parse(&edited).unwrap().untranslated;
        assert!(untranslated.contains(&"glossary.1.term".to_owned()));
        assert!(!untranslated.contains(&"system.no".to_owned()));
    }

    #[test]
    fn a_translation_replaces_what_it_fills_in_and_keeps_the_rest_english() {
        let translation = Translation::parse(
            r#"{
                "language": "Español",
                "characters": {"｢": "é"},
                "system": {"yes": "Sí", "no": "", "save_prompt": "{center}¿Guardar?{break}Sí"},
                "dates": {
                    "months": ["enero", "", "", "", "", "", "", "", "", "", "", ""],
                    "weekdays": {"monday": "lun."},
                    "label": "{day} de {month} ({weekday})",
                    "short_months": ["ene", "", "", "", "", "", "", "", "", "", "", ""],
                    "save_slot": "{day} {month} {year}"
                },
                "lines": {
                    "D692F0D:78": "{center}¡Hola, {given_name}!{click}{break}{surname}",
                    "a9a275b:1": "Una línea cualquiera.",
                    "a9a275b:2": ""
                },
                "speakers": {"Nagisa": "La pequeña Nagisa"},
                "glossary": {"7": {"term": "Guiso", "text": " "}},
                "images": {"violin_note": {"message": "{note-mark}♪{break}{@L}{}"}}
            }"#,
        )
        .unwrap();
        assert_eq!(translation.language, "Español");
        assert_eq!(translation.characters[&'｢'], 'é');
        let system = |id| translation.system.get(id).unwrap();
        assert_eq!(system("yes"), "Sí");
        assert_eq!(system("no"), "No");
        assert_eq!(system("save_prompt"), r"\c¿Guardar?\nSí");
        let dates = &translation.dates;
        assert_eq!(dates.months[..2], ["enero", "February"]);
        assert_eq!(dates.weekdays.get("monday").unwrap(), "lun.");
        assert_eq!(dates.label("enero", 3, "lun."), "3 de enero (lun.)");
        assert_eq!(
            translation.lines[&(0x0D69_2F0D, 78)],
            r"\c¡Hola, ＊Ｂ!\f\N＊Ａ"
        );
        assert_eq!(
            translation.lines[&(0x0A9A_275B, 1)],
            "Una línea cualquiera."
        );
        assert!(!translation.lines.contains_key(&(0x0A9A_275B, 2)));
        assert_eq!(dates.short_months[..2], ["ene", "Feb"]);
        assert_eq!(dates.save_slot, "\u{2} \u{1} \u{3}");
        assert_eq!(
            translation.speakers.own("Nagisa"),
            Some("La pequeña Nagisa")
        );
        assert_eq!(translation.speakers.own("Fuko"), None);
        let entry = translation.glossary_entry(7).unwrap();
        assert_eq!(
            (entry.own("term"), entry.own("text")),
            (Some("Guiso"), None)
        );
        let note = translation.image("violin_note").unwrap();
        assert_eq!(note.get("message").unwrap(), r"{note-mark}♪\n{@L}{}");
        assert_eq!(note.get("dedication").unwrap(), "From all of us, to Kotomi");

        let untranslated = |entry: &str| translation.untranslated.iter().any(|id| id == entry);
        for entry in [
            "system.no",
            "dates.months.2",
            "speakers.Fuko",
            "glossary.7.text",
            "save_labels.prologue",
            "images.violin_note.dedication",
            "manual.page_001.title",
        ] {
            assert!(untranslated(entry), "{entry}");
        }
        for entry in ["system.yes", "dates.months.1", "glossary.7.term"] {
            assert!(!untranslated(entry), "{entry}");
        }
    }

    #[test]
    fn errors_name_the_entry() {
        let message = |sections: &str| {
            Translation::parse(&format!(r#"{{"language": "Test", {sections}}}"#))
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            message(r#""system": {"stop": "Stop{click}"}"#),
            "translation.json: system.stop has the unknown token {click}"
        );
        assert_eq!(
            message(r#""system": {"stop": "Stop{break"}"#),
            "translation.json: system.stop has the unknown token {break"
        );
        assert_eq!(
            message(r#""lines": {"b11baa2:30": "{huge}x"}"#),
            "translation.json: lines.b11baa2:30 has the unknown token {huge}"
        );
        for (sections, entry) in [
            (r#""system": {"stopp": "x"}"#, "system.stopp"),
            (r#""speakers": {"Nagissa": "x"}"#, "speakers.Nagissa"),
            (r#""glossary": {"96": {"term": "x"}}"#, "glossary.96"),
            (r#""glossary": {"1": {"title": "x"}}"#, "glossary.1.title"),
            (r#""images": {"config": {}}"#, "images.config"),
            (
                r#""dates": {"weekdays": {"mon": "x"}}"#,
                "dates.weekdays.mon",
            ),
        ] {
            assert_eq!(
                message(sections),
                format!("translation.json: {entry} is no text of this patch. Check its spelling")
            );
        }
        assert_eq!(
            message(r#""lines": {"b11baa2": "x"}"#),
            "translation.json: lines.b11baa2 isn't named <script ID in hex>:<message ID>"
        );
        assert_eq!(
            message(r#""lines": {"0b11baa2:31": "x", "b11baa2:31": "y"}"#),
            "translation.json: lines.0b11baa2:31 and lines.b11baa2:31 name the same line"
        );
        for sections in [
            r#""system": {"stop": "Stop\\nnow"}"#,
            r#""system": {"stop": "Stop\nnow"}"#,
        ] {
            assert!(
                message(sections).starts_with(
                    "translation.json: system.stop has a backslash or control character. Write a \
                     line break as {break}"
                ),
                "{sections}"
            );
        }
        assert_eq!(
            message(r#""characters": {"｢": "ee"}"#),
            "translation.json: characters.｢ must be one character, and so must what it stands for"
        );
        assert!(
            message(r#""system": {"stop": "x", "stop": "y"}"#).contains("`stop` appears twice")
        );
        assert!(message(r#""sistem": {}"#).contains("unknown field `sistem`"));
    }
}
