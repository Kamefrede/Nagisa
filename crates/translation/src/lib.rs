//! The text of the patch that a translator can change: the contents of the `translation/` folder.
//!
//! `translation.json` holds the text Nagisa writes itself: the game's prompts, save dates, story
//! lines Steam lacks, and the words in redrawn images, manual pages and credits. It also has a
//! blank entry for each speaker name, save label, glossary entry, opening name card and name the
//! scripts swap, which are Steam's text unless the file fills them in. `Seen.txt`, when the folder
//! has one, is a translated copy of Steam's script.
//!
//! Every text has an ID, which the builder's tables name. [`Translation::parse`] lays a file over
//! the English this repo ships, and converts the file's readable tokens, such as `{break}`, into
//! the control codes of each text's consumer. `docs/translating.md` lists the tokens.
//!
//! What is wrong with a translation is a [`Problem`], so that all of it can be told at once.

mod fill;
mod json;
mod problem;
mod tokens;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use json::{Json, Object};

pub use fill::{FillError, Filled, StoryLine};
pub use problem::{File, Place, Problem, letters, listed, plain, quoted, shorten, too_wide};

const FILE: &str = "translation.json";

/// The English this repo ships. Its IDs are the only ones a translation may use.
const ENGLISH: &str = include_str!("../../../translation/translation.json");

/// A file that can't be used at all. What is wrong with single entries is a [`Problem`].
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Couldn't read {}: {source}.", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error(
        "translation.json isn't valid JSON: {0}. Check the quotation marks, commas and braces \
         there and just before."
    )]
    Json(#[from] serde_json::Error),
    #[error("translation.json has no {0}")]
    Missing(String),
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
    /// Story lines, those of the English file and any the translation adds. With a translated
    /// `Seen.txt`, the lines that [`Self::fill`] wrote and nobody has edited since aren't among
    /// them, since they follow that file.
    pub lines: BTreeMap<LineId, String>,
    /// The names on the opening's cards. Blank ones are Steam's.
    pub opening_cards: Texts,
    pub credits: Texts,
    /// The entries that the file leaves out or blank, so they stay in English. None when the file
    /// is the one this repo ships.
    pub untranslated: Vec<String>,
    /// Everything wrong with the file. An entry with a problem reads as English, so the rest of
    /// the translation can still be checked. The patch can't be built until there are none.
    pub problems: Vec<Problem>,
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
        let path = folder.join(FILE);
        let json = read(&path).map_err(|source| Error::Read { path, source })?;
        let seen = Some(folder.join("Seen.txt")).filter(|seen| seen.is_file());
        let mut translation = Self::with_seen(json.as_deref().unwrap_or(ENGLISH), seen)?;
        if translation.seen.is_some() {
            let from_seen = translation.system.steams();
            translation.untranslated.retain(|entry| {
                !entry.starts_with("save_labels.")
                    && !entry.starts_with("glossary.")
                    && !from_seen.contains(entry)
            });
        }
        Ok(translation)
    }

    /// Reads the text of a `translation.json`. Entries that are blank or missing keep the English,
    /// and so do those with a problem, which [`Self::problems`] lists.
    ///
    /// # Errors
    ///
    /// Fails when the text is no JSON.
    pub fn parse(json: &str) -> Result<Self, Error> {
        Self::with_seen(json, None)
    }

    fn with_seen(json: &str, seen: Option<PathBuf>) -> Result<Self, Error> {
        let english: Json = serde_json::from_str(ENGLISH)?;
        let mut file: Json = serde_json::from_str(json)?;
        let mut merge = Merge {
            glossary_entries: entry_count(&english, "glossary"),
            ..Merge::default()
        };
        merge.take_generated(&mut file, seen.is_some());
        let shipped = file == english;
        let mut english = merge.object("", Some(english));
        let mut file = merge.object("", Some(file));
        let mut both = |name: &str| (english.remove(name), file.remove(name));
        let none = tokens::none;
        let image = |token: &str| Some(tokens::image(token));
        let translation = Self {
            language: merge.language(both("language").1),
            seen,
            characters: merge.characters(both("characters").1),
            system: merge.texts("system", both("system"), tokens::system),
            dates: merge.dates(both("dates")),
            save_labels: merge.texts("save_labels", both("save_labels"), none),
            speakers: merge.texts("speakers", both("speakers"), none),
            lines: merge.lines(both("lines")),
            glossary: merge.groups("glossary", both("glossary"), none),
            opening_cards: merge.texts("opening_cards", both("opening_cards"), none),
            images: merge.groups("images", both("images"), image),
            manual: merge.groups("manual", both("manual"), image),
            credits: merge.texts("credits", both("credits"), none),
            untranslated: Vec::new(),
            problems: Vec::new(),
        };
        merge.unknown("", file);
        Ok(Self {
            untranslated: if shipped {
                Vec::new()
            } else {
                merge.untranslated
            },
            problems: merge.problems,
            ..translation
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
        within(&self.group, id)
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

/// The value of an entry in the English file, and in the translator's.
type Both = (Option<Json>, Option<Json>);

/// Lays a translator's texts over the English ones, and converts them.
#[derive(Default)]
struct Merge {
    glossary_entries: usize,
    /// The entries that stay in English.
    untranslated: Vec<String>,
    problems: Vec<Problem>,
}

impl Merge {
    fn problem(&mut self, entry: &str, message: impl Into<String>) {
        self.problems
            .push(Problem::new(Place::json(entry), message));
    }

    /// The entries of the object called `name`, where an empty name is the whole file.
    fn object(&mut self, name: &str, json: Option<Json>) -> BTreeMap<String, Json> {
        match json {
            None => BTreeMap::new(),
            Some(Json::Object(Object { entries, repeated })) => {
                for id in repeated {
                    self.problem(&within(name, &id), "appears twice. Keep one of them.");
                }
                entries
            }
            Some(_) => {
                let name = if name.is_empty() { "the file" } else { name };
                self.problem(
                    name,
                    r#"must be entries in braces, such as {"id": "text"}."#,
                );
                BTreeMap::new()
            }
        }
    }

    /// Takes the `generated` section out of `file`. When there is a `Seen.txt` for them to
    /// `follow`, the lines that are as [`Translation::fill`] wrote them go too.
    fn take_generated(&mut self, file: &mut Json, follow: bool) {
        let Json::Object(Object { entries, .. }) = file else {
            return;
        };
        let hashes = self.object("generated", entries.remove("generated"));
        let (true, Some(Json::Object(lines))) = (follow, entries.get_mut("lines")) else {
            return;
        };
        lines
            .entries
            .retain(|id, line| match (line, hashes.get(id)) {
                (Json::Text(line), Some(Json::Text(hash))) => fill::hash(line) != *hash,
                _ => true,
            });
    }

    /// The text of an entry, or `None` when it is missing or blank.
    fn given(&mut self, entry: &str, json: Option<Json>) -> Option<String> {
        let Json::Text(text) = json? else {
            self.problem(entry, "must be a text between quotation marks.");
            return None;
        };
        Some(text).filter(|text| !text.trim().is_empty())
    }

    fn converted(&mut self, entry: &str, text: &str, token: Token) -> Option<String> {
        let quoted = problem::quoted_as_written(text);
        if text.contains(tokens::is_forbidden) {
            let what = "has a backslash or a control character. Write a line break as {break}. \
                        The translators' guide lists the other tokens.";
            self.problem(entry, format!("{quoted} {what}"));
            return None;
        }
        let unknown = match tokens::convert(text, token) {
            Ok(converted) => {
                let Some(what) = tokens::wrong_term(text, self.glossary_entries) else {
                    return Some(converted);
                };
                self.problem(entry, format!("{quoted} {what}"));
                return None;
            }
            Err(unknown) => unknown,
        };
        for token in unknown {
            let what = if token.ends_with('}') {
                format!("has {token}, which is no token this entry takes.")
            } else {
                "has a { without a } after it.".to_owned()
            };
            self.problem(entry, format!("{quoted} {what}"));
        }
        None
    }

    fn text(&mut self, entry: &str, (english, given): Both, token: Token) -> String {
        let english = self.given(entry, english);
        let given = self
            .given(entry, given)
            .and_then(|text| self.converted(entry, &text, token));
        given.unwrap_or_else(|| {
            self.untranslated.push(entry.to_owned());
            english
                .and_then(|text| self.converted(entry, &text, token))
                .unwrap_or_default()
        })
    }

    fn texts(&mut self, group: &str, (english, given): Both, token: Token) -> Texts {
        let english = self.object(group, english);
        let mut given = self.object(group, given);
        let mut texts = BTreeMap::new();
        for (id, english) in english {
            let both = (Some(english), given.remove(&id));
            let text = self.text(&within(group, &id), both, token);
            texts.insert(id, text);
        }
        self.unknown(group, given);
        Texts {
            group: group.to_owned(),
            texts,
        }
    }

    fn groups(
        &mut self,
        section: &str,
        (english, given): Both,
        token: Token,
    ) -> BTreeMap<String, Texts> {
        let english = self.object(section, english);
        let mut given = self.object(section, given);
        let mut groups = BTreeMap::new();
        for (id, english) in english {
            let both = (Some(english), given.remove(&id));
            let texts = self.texts(&within(section, &id), both, token);
            groups.insert(id, texts);
        }
        self.unknown(section, given);
        groups
    }

    /// Reports the entries that are left of the object called `name`: no text goes by their IDs.
    fn unknown(&mut self, name: &str, left: BTreeMap<String, Json>) {
        for id in left.into_keys() {
            let entry = within(name, &id);
            self.problem(&entry, "is no entry of this patch. Check its spelling.");
        }
    }

    fn language(&mut self, given: Option<Json>) -> String {
        let language = self.given("language", given);
        if language.is_none() && self.problems.iter().all(|it| it.place.entry != "language") {
            let what = r#"is missing. Name the translation's language, such as "Español"."#;
            self.problem("language", what);
        }
        language.unwrap_or_default()
    }

    fn dates(&mut self, (english, given): Both) -> Dates {
        let mut english = self.object("dates", english);
        let mut given = self.object("dates", given);
        let mut both = |id: &str| (english.remove(id), given.remove(id));
        let dates = Dates {
            months: self.months("dates.months", both("months")),
            weekdays: self.texts("dates.weekdays", both("weekdays"), tokens::none),
            label: self.text("dates.label", both("label"), tokens::date),
            short_months: self.months("dates.short_months", both("short_months")),
            save_slot: self.text("dates.save_slot", both("save_slot"), tokens::save_slot),
        };
        self.unknown("dates", given);
        dates
    }

    fn months(&mut self, group: &str, (english, given): Both) -> Vec<String> {
        const MONTHS: usize = 12;
        let mut list = |json: Option<Json>| match json {
            None => Vec::new(),
            Some(Json::List(months)) if months.len() == MONTHS => months,
            Some(_) => {
                let what = "must be a list of 12 texts, from January to December.";
                self.problem(group, what);
                Vec::new()
            }
        };
        let (english, mut given) = (list(english), list(given).into_iter());
        (1..)
            .zip(english)
            .map(|(number, english)| {
                let both = (Some(english), given.next());
                self.text(&within(group, &number.to_string()), both, tokens::none)
            })
            .collect()
    }

    /// Unlike the other sections, `lines` may name texts the English file doesn't have. The
    /// builder checks that each names a message.
    fn lines(&mut self, (english, given): Both) -> BTreeMap<LineId, String> {
        let english = self.by_message(english);
        let mut given = self.by_message(given);
        let mut lines = BTreeMap::new();
        for (message, (entry, english)) in english {
            let given = given.remove(&message).map(|(_, text)| text);
            let text = self.text(&entry, (Some(english), given), tokens::story);
            lines.insert(message, text);
        }
        for (message, (entry, text)) in given {
            let text = self
                .given(&entry, Some(text))
                .and_then(|text| self.converted(&entry, &text, tokens::story));
            lines.extend(text.map(|text| (message, text)));
        }
        lines
    }

    /// The entry's name and the text of each story line.
    fn by_message(&mut self, lines: Option<Json>) -> BTreeMap<LineId, (String, Json)> {
        let mut by_message = BTreeMap::new();
        for (id, text) in self.object("lines", lines) {
            let entry = within("lines", &id);
            let Some(message) = line_id(&id) else {
                let what = "isn't named <script ID>:<message ID>, such as 05a743b:496.";
                self.problem(&entry, what);
                continue;
            };
            if let Some((other, _)) = by_message.insert(message, (entry.clone(), text)) {
                let what = format!("names the same line as {other}. Keep one of them.");
                self.problem(&entry, what);
            }
        }
        by_message
    }

    fn characters(&mut self, given: Option<Json>) -> BTreeMap<char, char> {
        let single = |text: &str| {
            let mut chars = text.chars();
            chars.next().filter(|_| chars.next().is_none())
        };
        let mut characters = BTreeMap::new();
        for (stored, shown) in self.object("characters", given) {
            let shown = match &shown {
                Json::Text(shown) => single(shown),
                _ => None,
            };
            if let Some((stored, shown)) = single(&stored).zip(shown) {
                characters.insert(stored, shown);
            } else {
                let what = "must be one character, and so must what it stands for.";
                self.problem(&within("characters", &stored), what);
            }
        }
        characters
    }
}

/// How many entries the object called `section` has.
fn entry_count(file: &Json, section: &str) -> usize {
    let Json::Object(file) = file else {
        return 0;
    };
    match file.entries.get(section) {
        Some(Json::Object(section)) => section.entries.len(),
        _ => 0,
    }
}

/// The text of the `translation.json` at `path`, or `None` when there is none.
fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        // Windows' Notepad may start a file with a byte order mark.
        Ok(json) => Ok(Some(json.trim_start_matches('\u{feff}').to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The line that an entry of `lines` names.
/// The line that an entry of `lines` names.
#[must_use]
pub fn line_id(id: &str) -> Option<LineId> {
    let (script, message) = id.split_once(':')?;
    Some((u32::from_str_radix(script, 16).ok()?, message.parse().ok()?))
}

/// The entry of `lines` that names a line.
#[must_use]
pub fn line_name((script, message): LineId) -> String {
    format!("{script:07x}:{message}")
}

/// The name of the entry `id` of `group`, where an empty name is the whole file.
fn within(group: &str, id: &str) -> String {
    if group.is_empty() {
        id.to_owned()
    } else {
        format!("{group}.{id}")
    }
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
        assert_eq!(english.problems, []);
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
    fn every_problem_is_listed_and_its_entry_reads_as_english() {
        let translation = Translation::parse(
            r#"{
                "characters": {"｢": "ee", "｣": "í"},
                "system": {
                    "stop": "Alto{click}, {huge}",
                    "yes": "Sí{break",
                    "no": 1,
                    "ok": "Vale\\n",
                    "close": "Cerrar",
                    "stopp": "x"
                },
                "speakers": {"Nagisa": "x", "Nagisa": "y", "Nagissa": "x"},
                "glossary": {"96": {"term": "x"}, "1": {"title": "x"}},
                "images": {"config": {}, "config_text": "x"},
                "dates": {"months": ["enero"], "weekdays": {"mon": "x"}},
                "lines": {
                    "b11baa2:30": "{shout}x",
                    "b11baa2": "x",
                    "0b11baa2:31": "x",
                    "b11baa2:31": "y"
                },
                "sistem": {}
            }"#,
        )
        .unwrap();
        let mut problems: Vec<String> = translation
            .problems
            .iter()
            .map(ToString::to_string)
            .collect();
        problems.sort();
        assert_eq!(
            problems,
            [
                "characters.｢: must be one character, and so must what it stands for.",
                "dates.months: must be a list of 12 texts, from January to December.",
                "dates.weekdays.mon: is no entry of this patch. Check its spelling.",
                "glossary.1.title: is no entry of this patch. Check its spelling.",
                "glossary.96: is no entry of this patch. Check its spelling.",
                "images.config: is no entry of this patch. Check its spelling.",
                r#"images.config_text: must be entries in braces, such as {"id": "text"}."#,
                r#"language: is missing. Name the translation's language, such as "Español"."#,
                "lines.b11baa2: isn't named <script ID>:<message ID>, such as 05a743b:496.",
                r#"lines.b11baa2:30: "{shout}x" has {shout}, which is no token this entry takes."#,
                "lines.b11baa2:31: names the same line as lines.0b11baa2:31. Keep one of them.",
                "sistem: is no entry of this patch. Check its spelling.",
                "speakers.Nagisa: appears twice. Keep one of them.",
                "speakers.Nagissa: is no entry of this patch. Check its spelling.",
                "system.no: must be a text between quotation marks.",
                r#"system.ok: "Vale\n" has a backslash or a control character. Write a line break as {break}. The translators' guide lists the other tokens."#,
                r#"system.stop: "Alto{click}, {huge}" has {click}, which is no token this entry takes."#,
                r#"system.stop: "Alto{click}, {huge}" has {huge}, which is no token this entry takes."#,
                "system.stopp: is no entry of this patch. Check its spelling.",
                r#"system.yes: "Sí{break" has a { without a } after it."#,
            ]
        );
        assert!(
            translation
                .problems
                .iter()
                .all(|problem| problem.place.file == File::Json)
        );
        let system = |id| translation.system.get(id).unwrap();
        assert_eq!(system("close"), "Cerrar");
        assert_eq!(system("stop"), "Stop");
        assert_eq!(translation.dates.months[0], "January");
        assert_eq!(translation.characters, BTreeMap::from([('｣', 'í')]));
    }

    #[test]
    fn a_syntax_error_names_its_line_and_column() {
        let error = Translation::parse("{\n  \"language\": \"Test\"\n  \"system\": {}\n}");
        assert_eq!(
            error.unwrap_err().to_string(),
            "translation.json isn't valid JSON: expected `,` or `}` at line 3 column 3. Check \
             the quotation marks, commas and braces there and just before."
        );
    }

    #[test]
    fn the_examples_of_the_translators_guide_are_right() {
        let guide = include_str!("../../../docs/translating.md");
        let examples: Vec<&str> = guide
            .split("```json\n")
            .skip(1)
            .filter_map(|rest| Some(rest.split_once("```")?.0))
            .collect();
        assert_eq!(examples.len(), 12);
        for example in examples {
            let mut problems = Translation::parse(&format!("{{{example}}}"))
                .expect(example)
                .problems;
            problems.retain(|problem| problem.place.entry != "language");
            assert_eq!(problems, [], "{example}");
        }
    }
}
