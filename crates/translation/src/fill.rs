//! Writing the story of a translated `Seen.txt` into the `lines` section of `translation.json`,
//! as a list for the translator to edit.
//!
//! The `generated` section keeps a hash of each line as it was written. A line that still matches
//! its hash follows `Seen.txt`. Any other is the translator's, and is never changed.
//!
//! Everything else in the file is copied as it stands, letter by letter.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use crate::problem::readable;
use crate::{ENGLISH, FILE, LineId, Translation, line_id, line_name, tokens};

const LINES: &str = "lines";
const GENERATED: &str = "generated";

/// A message or option of the story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryLine {
    pub id: LineId,
    /// The text that `Seen.txt` gives it, with the game's control codes. `None` when it comes from
    /// somewhere else.
    pub text: Option<String>,
}

/// What [`Translation::fill`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Filled {
    /// The lines that were added, or changed with `Seen.txt`.
    pub written: usize,
    /// The lines of `Seen.txt` that the file can't hold: blank ones, and those with a character
    /// that means something else there.
    pub left_out: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum FillError {
    #[error("Couldn't read {}: {source}.", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("Couldn't write {}: {source}. Close any program that has it open.", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("translation.json isn't as expected: {0}.")]
    Json(#[from] serde_json::Error),
}

/// An entry's name, and its value as the file writes it.
type Entry<'a> = (String, Cow<'a, str>);

/// The entries of an object in the order of the file.
struct Entries<'a>(Vec<Entry<'a>>);

impl<'de> Deserialize<'de> for Entries<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(EntriesVisitor)
    }
}

struct EntriesVisitor;

impl<'de> Visitor<'de> for EntriesVisitor {
    type Value = Entries<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("entries in braces")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Entries<'de>, A::Error> {
        let mut entries = Vec::new();
        while let Some((id, value)) = map.next_entry::<String, &RawValue>()? {
            entries.push((id, Cow::Borrowed(value.get())));
        }
        Ok(Entries(entries))
    }
}

/// Whose text an entry of `lines` holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    Translators,
    /// As it was written from `Seen.txt`.
    Generated,
    /// Nobody's yet.
    Blank,
}

/// The sections that [`Translation::fill`] writes.
#[derive(Default, PartialEq)]
struct Sections<'a> {
    lines: Vec<Entry<'a>>,
    generated: Vec<Entry<'a>>,
}

impl Translation {
    /// Writes the lines that `Seen.txt` gives the `story` into the `lines` section of the
    /// `translation.json` next to it, in the order of `story`. The translator's own lines keep
    /// their text, and those that name nothing in the story go last.
    ///
    /// The file is read again, since the translator may have saved it after [`Self::load`]. It is
    /// replaced in one step, and only when a line of it changes. Does nothing without a `Seen.txt`
    /// or a `story`.
    ///
    /// # Errors
    ///
    /// Fails when the file can't be read or replaced, which leaves it as it was.
    pub fn fill(&self, story: &[StoryLine]) -> Result<Filled, FillError> {
        let Some(seen) = self.seen.as_ref().filter(|_| !story.is_empty()) else {
            return Ok(Filled::default());
        };
        let path = seen.with_file_name(FILE);
        let json = match crate::read(&path) {
            Ok(json) => json,
            Err(source) => return Err(FillError::Read { path, source }),
        };
        let json = json.as_deref().unwrap_or(ENGLISH);
        let (filled, changed) = fill(json, story, self.glossary.len())?;
        if let Some(changed) = changed {
            replace(&path, &changed).map_err(|source| FillError::Write { path, source })?;
        }
        Ok(filled)
    }
}

/// The hash of a line: the first 6 bytes of the SHA-256 of its text in UTF-8, in hexadecimal.
pub fn hash(line: &str) -> String {
    let digest = <[u8; 32]>::from(Sha256::digest(line));
    digest[..6]
        .iter()
        .fold(String::new(), |hash, byte| hash + &format!("{byte:02x}"))
}

/// `json` with `story` in it, or `None` when nothing changes.
fn fill(
    json: &str,
    story: &[StoryLine],
    glossary_entries: usize,
) -> Result<(Filled, Option<String>), serde_json::Error> {
    let Entries(file) = serde_json::from_str(json)?;
    let named = |name: &str| -> Vec<&str> {
        let sections = file.iter().filter(|(id, _)| id == name);
        sections.map(|(_, section)| section.as_ref()).collect()
    };
    let (lines, generated) = (named(LINES), named(GENERATED));
    if lines.len() > 1 || generated.len() > 1 {
        // The translator has to say which one holds. Reading the file reports it.
        return Ok((Filled::default(), None));
    }
    let old = Sections {
        lines: entries(lines.first().copied())?,
        generated: entries(generated.first().copied())?,
    };
    let (new, filled) = merge(&old, story, glossary_entries)?;
    if new == old {
        return Ok((filled, None));
    }
    let newline = if json.contains("\r\n") { "\r\n" } else { "\n" };
    Ok((filled, Some(write(&file, &new, newline)?)))
}

fn entries(section: Option<&str>) -> Result<Vec<Entry<'_>>, serde_json::Error> {
    section.map_or_else(
        || Ok(Vec::new()),
        |section| serde_json::from_str(section).map(|Entries(entries)| entries),
    )
}

/// The sections `old` with `story` in them.
fn merge<'a>(
    old: &Sections<'a>,
    story: &[StoryLine],
    glossary_entries: usize,
) -> Result<(Sections<'a>, Filled), serde_json::Error> {
    let hashes: BTreeMap<&str, &Cow<'a, str>> = old
        .generated
        .iter()
        .map(|(id, hash)| (id.as_str(), hash))
        .collect();
    let whose: Vec<Whose> = old
        .lines
        .iter()
        .map(|(id, line)| {
            let hash = hashes.get(id.as_str()).map(AsRef::as_ref);
            whose(line, hash)
        })
        .collect();
    let mut left: BTreeMap<LineId, Vec<usize>> = BTreeMap::new();
    let mut nameless = Vec::new();
    for (at, (id, _)) in old.lines.iter().enumerate() {
        match line_id(id) {
            Some(id) => left.entry(id).or_default().push(at),
            None => nameless.push(at),
        }
    }

    let mut new = Sections::default();
    let mut filled = Filled::default();
    let keep = |new: &mut Sections<'a>, entries: &[usize]| {
        for &at in entries {
            if whose[at] == Whose::Generated {
                // Seen.txt no longer has it.
                continue;
            }
            let line = old.lines[at].clone();
            if whose[at] == Whose::Translators
                && let Some(&hash) = hashes.get(line.0.as_str())
            {
                // An edit that is undone follows Seen.txt again.
                new.generated.push((line.0.clone(), hash.clone()));
            }
            new.lines.push(line);
        }
    };
    for StoryLine { id, text } in story {
        let entries = left.remove(id).unwrap_or_default();
        let is_own = entries.iter().any(|&at| whose[at] == Whose::Translators);
        let Some(text) = text.as_deref().filter(|_| !is_own) else {
            keep(&mut new, &entries);
            continue;
        };
        let Some(line) = line(text, glossary_entries) else {
            filled.left_out += 1;
            keep(&mut new, &entries);
            continue;
        };
        let hash = serde_json::to_string(&hash(&line))?;
        let name = line_name(*id);
        let unchanged = entries.iter().find(|&&at| {
            let last = hashes.get(old.lines[at].0.as_str());
            whose[at] == Whose::Generated && last.is_some_and(|last| **last == hash)
        });
        let line = if let Some(&at) = unchanged {
            old.lines[at].1.clone()
        } else {
            filled.written += 1;
            Cow::Owned(serde_json::to_string(&line)?)
        };
        new.lines.push((name.clone(), line));
        new.generated.push((name, Cow::Owned(hash)));
    }
    let mut last: Vec<usize> = left.into_values().flatten().chain(nameless).collect();
    last.sort_unstable();
    keep(&mut new, &last);
    Ok((new, filled))
}

/// Whose the `line` is, given its hash. Both are as the file writes them.
fn whose(line: &str, hashed: Option<&str>) -> Whose {
    let Ok(line) = serde_json::from_str::<String>(line) else {
        return Whose::Translators;
    };
    if line.trim().is_empty() {
        return Whose::Blank;
    }
    let hashed = hashed.and_then(|hash| serde_json::from_str::<String>(hash).ok());
    if hashed.is_some_and(|hashed| hashed == hash(&line)) {
        Whose::Generated
    } else {
        Whose::Translators
    }
}

/// The game's `text` as an entry of `lines`, or `None` when such an entry can't give the same text
/// back.
fn line(text: &str, glossary_entries: usize) -> Option<String> {
    let line = readable(text);
    let reads_back = tokens::convert(&line, tokens::story).is_ok_and(|read| read == text);
    let is_right = !line.trim().is_empty()
        && !line.contains(tokens::is_forbidden)
        && tokens::wrong_term(&line, glossary_entries).is_none();
    (reads_back && is_right).then_some(line)
}

/// The text of `file` with the sections `new`. `lines` keeps its place, and `generated` goes last.
fn write(
    file: &[Entry<'_>],
    new: &Sections<'_>,
    newline: &str,
) -> Result<String, serde_json::Error> {
    let lines = Cow::Owned(object(&new.lines, 2, newline)?);
    let mut sections: Vec<Entry<'_>> = file
        .iter()
        .filter(|(id, _)| id != GENERATED)
        .cloned()
        .collect();
    if let Some((_, section)) = sections.iter_mut().find(|(id, _)| id == LINES) {
        *section = lines;
    } else {
        sections.push((LINES.to_owned(), lines));
    }
    let generated = object(&new.generated, 2, newline)?;
    sections.push((GENERATED.to_owned(), Cow::Owned(generated)));
    Ok(object(&sections, 1, newline)? + newline)
}

/// `entries` in braces, each on a line of its own, `depth` levels deep.
fn object(entries: &[Entry<'_>], depth: usize, newline: &str) -> Result<String, serde_json::Error> {
    const INDENT: &str = "  ";
    let mut object = String::from("{");
    for (index, (id, value)) in entries.iter().enumerate() {
        if index > 0 {
            object.push(',');
        }
        object.push_str(newline);
        object.push_str(&INDENT.repeat(depth));
        object.push_str(&serde_json::to_string(id)?);
        object.push_str(": ");
        object.push_str(value);
    }
    object.push_str(newline);
    object.push_str(&INDENT.repeat(depth - 1));
    object.push('}');
    Ok(object)
}

/// Puts `json` in place of the file at `path` in one step, so that no failure leaves half of it.
fn replace(path: &Path, json: &str) -> io::Result<()> {
    // A rename would also replace a file that is write-protected.
    let permissions = match OpenOptions::new().write(true).open(path) {
        Ok(file) => Some(file.metadata()?.permissions()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    // The check of the folder's files ignores names that start like this, in case one stays behind.
    let new = path.with_file_name(format!("._{FILE}"));
    let replaced = write_whole(&new, json, permissions).and_then(|()| fs::rename(&new, path));
    if replaced.is_err() {
        let _ = fs::remove_file(&new);
    }
    replaced
}

fn write_whole(path: &Path, text: &str, permissions: Option<Permissions>) -> io::Result<()> {
    let mut file = File::create(path)?;
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(lines: &[(u32, Option<&str>)]) -> Vec<StoryLine> {
        lines
            .iter()
            .map(|&(message, text)| StoryLine {
                id: (0xA, message),
                text: text.map(str::to_owned),
            })
            .collect()
    }

    #[test]
    fn a_line_that_would_not_read_back_the_same_is_left_out() {
        let numbered = |name: &str, number: u32| format!("{{{name}:{number}}}");
        let (small, normal) = (numbered("size", 80), numbered("size", 0));
        let sized = format!("{small}{{given_name}}!{normal} {{click}}{{break}}％Ａ");
        let term = format!("Some {}tea{{/term}}.", numbered("term", 12));
        for (text, written) in [
            (r"\s80＊Ｂ!\s0 \f\N％Ａ", Some(sized.as_str())),
            (r"Some \D11;tea\D;.", Some(term.as_str())),
            (r"Some \D95;tea\D;.", None),
            (r"Some \D11;tea.", None),
            ("{surname}", None),
            ("a } b", Some("a } b")),
            (r"a\b", None),
            ("a\tb", None),
            (" ", None),
        ] {
            assert_eq!(line(text, 95).as_deref(), written, "{text}");
        }
    }

    #[test]
    fn the_rest_of_the_file_stays_as_it_is_written() {
        let json = "{\r\n\t\"mine\": [1.50,\r\n null], \"lines\": {\"x\": 2, \"a:3\": \"\\u00e9\", \
                    \"a:9\": \"nine\", \"a:1\": \"\"},\r\n \"system\": {\"yes\":\"Sí\", \
                    \"yes\":\"Si\"}}";
        let lines = story(&[(1, Some("“Uno”")), (2, None), (3, Some("three"))]);
        let (filled, changed) = fill(json, &lines, 95).unwrap();
        assert_eq!(filled.written, 1);
        let changed = changed.unwrap();
        let expected = [
            "{",
            "  \"mine\": [1.50,",
            " null],",
            "  \"lines\": {",
            "    \"000000a:1\": \"“Uno”\",",
            "    \"a:3\": \"\\u00e9\",",
            "    \"x\": 2,",
            "    \"a:9\": \"nine\"",
            "  },",
            "  \"system\": {\"yes\":\"Sí\", \"yes\":\"Si\"},",
            "  \"generated\": {",
            &format!("    \"000000a:1\": \"{}\"", hash("“Uno”")),
            "  }",
            "}",
            "",
        ];
        assert_eq!(changed, expected.join("\r\n"));
        let again = fill(&changed, &lines, 95).unwrap();
        assert_eq!(again, (Filled::default(), None));
    }

    #[test]
    fn a_file_with_two_lines_sections_is_left_alone() {
        let json = r#"{"lines": {"a:1": "x"}, "lines": {}}"#;
        let filled = fill(json, &story(&[(2, Some("two"))]), 95).unwrap();
        assert_eq!(filled, (Filled::default(), None));
    }
}
