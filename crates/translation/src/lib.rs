//! The text Nagisa writes itself, from `translation/translation.json`: the game's prompts, save
//! dates, story lines Steam lacks, and the words in redrawn images, manual pages and credits.
//!
//! Every text has an ID, which the builder's tables name. [`Translation::parse`] converts the
//! file's readable tokens, such as `{break}`, into the control codes of each text's consumer.
//! `docs/technical.md#the-translation-file` lists the tokens.

mod tokens;

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

/// The English this repo ships.
const ENGLISH: &str = include_str!("../../../translation/translation.json");

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("translation.json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("translation.json has no {0}")]
    Missing(String),
    #[error("translation.json: {entry} has the unknown token {token}")]
    UnknownToken { entry: String, token: String },
    #[error("translation.json: {0} isn't named <script ID in hex>:<message ID>")]
    LineId(String),
    #[error("translation.json: {0} names the same message as another line")]
    DuplicateLine(String),
    #[error("translation.json: {0} is empty")]
    EmptyLine(String),
}

/// The contents of a `translation.json`, with every token converted.
#[derive(Debug, Clone)]
pub struct Translation {
    pub language: String,
    /// The game's own prompts and labels.
    pub system: Texts,
    pub dates: Dates,
    /// Story lines by script archive ID and message ID.
    pub lines: BTreeMap<(u32, u32), String>,
    pub credits: Texts,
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

/// How save labels write dates.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dates {
    pub months: [String; 12],
    pub weekdays: Weekdays,
    label: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weekdays {
    pub monday: String,
    pub tuesday: String,
    pub wednesday: String,
    pub thursday: String,
    pub friday: String,
    pub saturday: String,
    pub sunday: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    language: String,
    system: Entries<String>,
    dates: Dates,
    lines: Entries<String>,
    images: Entries<Entries<String>>,
    manual: Entries<Entries<String>>,
    credits: Entries<String>,
}

/// A JSON object whose keys must differ. `serde_json` keeps the last of two equal keys, which
/// would silently drop a text.
struct Entries<T>(BTreeMap<String, T>);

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

impl Translation {
    /// The English this repo ships.
    ///
    /// # Errors
    ///
    /// Fails as [`Self::parse`] does.
    pub fn english() -> Result<Self, Error> {
        Self::parse(ENGLISH)
    }

    /// Reads the text of a `translation.json`.
    ///
    /// # Errors
    ///
    /// Fails when the JSON does not parse, has a field or token this crate doesn't know, or
    /// repeats an ID.
    pub fn parse(json: &str) -> Result<Self, Error> {
        let file: File = serde_json::from_str(json)?;
        convert("dates.label", &file.dates.label, tokens::date)?;
        Ok(Self {
            language: file.language,
            system: Texts::convert("system".to_owned(), file.system, tokens::system)?,
            dates: file.dates,
            lines: lines(file.lines)?,
            credits: Texts::convert("credits".to_owned(), file.credits, tokens::credits)?,
            images: groups("images", file.images)?,
            manual: groups("manual", file.manual)?,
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

    /// The names of every image and manual text, such as `images.config_text.font`.
    pub fn drawn_texts(&self) -> impl Iterator<Item = String> {
        self.images
            .values()
            .chain(self.manual.values())
            .flat_map(|texts| texts.ids().map(|id| texts.name(id)))
    }
}

impl Texts {
    fn convert(
        group: String,
        entries: Entries<String>,
        token: fn(&str) -> Option<String>,
    ) -> Result<Self, Error> {
        let mut texts = BTreeMap::new();
        for (id, text) in entries.0 {
            let text = convert(&format!("{group}.{id}"), &text, token)?;
            texts.insert(id, text);
        }
        Ok(Self { group, texts })
    }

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

fn convert(entry: &str, text: &str, token: fn(&str) -> Option<String>) -> Result<String, Error> {
    tokens::convert(text, token).map_err(|token| Error::UnknownToken {
        entry: entry.to_owned(),
        token: token.to_owned(),
    })
}

fn groups(
    section: &str,
    groups: Entries<Entries<String>>,
) -> Result<BTreeMap<String, Texts>, Error> {
    let mut converted = BTreeMap::new();
    for (id, entries) in groups.0 {
        let texts = Texts::convert(format!("{section}.{id}"), entries, |token| {
            Some(tokens::image(token))
        })?;
        converted.insert(id, texts);
    }
    Ok(converted)
}

fn lines(entries: Entries<String>) -> Result<BTreeMap<(u32, u32), String>, Error> {
    let mut lines = BTreeMap::new();
    for (id, text) in entries.0 {
        let entry = format!("lines.{id}");
        let Some(message) = message(&id) else {
            return Err(Error::LineId(entry));
        };
        if text.is_empty() {
            return Err(Error::EmptyLine(entry));
        }
        let text = convert(&entry, &text, tokens::story)?;
        if lines.insert(message, text).is_some() {
            return Err(Error::DuplicateLine(entry));
        }
    }
    Ok(lines)
}

fn message(id: &str) -> Option<(u32, u32)> {
    let (script, message) = id.split_once(':')?;
    Some((u32::from_str_radix(script, 16).ok()?, message.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with one text per section, `lines` and `system` as given.
    fn parse(lines: &str, system: &str) -> Result<Translation, Error> {
        Translation::parse(&format!(
            r#"{{
                "language": "Test",
                "system": {{{system}}},
                "dates": {{
                    "months": ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"],
                    "weekdays": {{
                        "monday": "Mo", "tuesday": "Tu", "wednesday": "We", "thursday": "Th",
                        "friday": "Fr", "saturday": "Sa", "sunday": "Su"
                    }},
                    "label": "{{weekday}} {{day}}/{{month}}"
                }},
                "lines": {{{lines}}},
                "images": {{"sign": {{"open": "{{big}}Open{{}}{{break}}{{@L}}"}}}},
                "manual": {{"page_007": {{"title": "Seven"}}}},
                "credits": {{"cast": "CAST"}}
            }}"#
        ))
    }

    #[test]
    fn the_shipped_file_parses() {
        let english = Translation::english().unwrap();
        assert_eq!(english.language, "English");
        assert_eq!(english.dates.label("April", 14, "Mon."), "April 14 (Mon.)");
        assert_eq!(english.lines[&(0x0658_EF23, 58)], r"\s156*WHACK*!!");
    }

    #[test]
    fn each_section_converts_its_tokens() {
        let translation = parse(
            r#""f543ae7:12": "{center}Hi, {given_name}.{click}{break}{surname}?""#,
            r#""stop": "{center}Stop{break}now""#,
        )
        .unwrap();
        assert_eq!(
            translation.lines[&(0x0F54_3AE7, 12)],
            r"\cHi, ＊Ｂ.\f\N＊Ａ?"
        );
        assert_eq!(translation.system.get("stop").unwrap(), r"\cStop\nnow");
        let sign = translation.image("sign").unwrap();
        assert_eq!(sign.get("open").unwrap(), r"{big}Open{}\n{@L}");
        let page = translation.manual_page(7).unwrap();
        assert_eq!(page.get("title").unwrap(), "Seven");
        assert_eq!(translation.dates.label("4", 14, "Mo"), "Mo 14/4");
    }

    #[test]
    fn errors_name_the_entry() {
        let message = |lines, system| parse(lines, system).unwrap_err().to_string();
        assert_eq!(
            message("", r#""stop": "Stop{click}""#),
            "translation.json: system.stop has the unknown token {click}"
        );
        assert_eq!(
            message(r#""a:1": "x""#, r#""stop": "Stop{break""#),
            "translation.json: system.stop has the unknown token {break"
        );
        assert_eq!(
            message(r#""a:1": "{huge}x""#, ""),
            "translation.json: lines.a:1 has the unknown token {huge}"
        );
        assert_eq!(
            message(r#""a-1": "x""#, ""),
            "translation.json: lines.a-1 isn't named <script ID in hex>:<message ID>"
        );
        assert_eq!(
            message(r#""a:1": """#, ""),
            "translation.json: lines.a:1 is empty"
        );
        assert_eq!(
            message(r#""a:1": "x", "0a:1": "y""#, ""),
            "translation.json: lines.a:1 names the same message as another line"
        );
        assert!(message("", r#""stop": "x", "stop": "y""#).contains("`stop` appears twice"));

        let translation = parse("", "").unwrap();
        let missing = [
            translation.system.get("go").map(drop),
            translation.image("door").map(drop),
            translation.manual_page(8).map(drop),
            translation.image("sign").unwrap().get("shut").map(drop),
        ];
        assert_eq!(
            missing.map(|result| result.unwrap_err().to_string()),
            [
                "translation.json has no system.go",
                "translation.json has no images.door",
                "translation.json has no manual.page_008",
                "translation.json has no images.sign.shut",
            ]
        );
    }
}
