//! The Dangopedia data the payload's page shows (`payload/page.c`), built from the player's
//! `dangopedia.dbs`, a translated `Seen.txt` and the `glossary` section of `translation.json`.
//!
//! Each entry carries its title in lines that fit the entry panel, its list row, its body in
//! lines that fit the entry panel, and its read flags: the entry is unlocked once any of them is
//! set. The builder breaks the lines itself, at spaces, with the engine's own glyph widths. The
//! page draws each line as a text sprite of its own, so it can scroll the body by a line.
//!
//! The layout matches `struct dango_data` in `payload/dango.h`, little-endian: the entry count,
//! one record per entry ID, then the tables and Shift-JIS strings the records point at by
//! offset from the data's start.

use std::collections::{BTreeMap, BTreeSet};

use font::Pro;
use reallive::Entry;
use translation::{Place, Problem, Translation, shorten, too_wide};

use crate::charset::Charset;
use crate::text::align::Steam;

/// The term marks carry an entry ID in a byte (`payload/dango.c`).
const ENTRIES_MAX: usize = 256;
const RECORD_LEN: usize = 24;

/// The engine's default text size, which `\s<percent>` scales, and the size the `.pro`
/// metrics are in.
const FONT_SIZE: i32 = 32;
const PERCENT: i32 = 100;

/// Text sizes and widths of the page, as `payload/page.c` draws them.
pub const ROW_PERCENT: i32 = 56;
/// From the row's left edge to the list panel's right edge.
pub const ROW_WIDTH: i32 = 280;
pub const TITLE_PERCENT: i32 = 88;
pub const TITLE_LINES_MAX: usize = 2;
pub const BODY_PERCENT: i32 = 70;
/// The entry panel's text width, for the title and the body.
pub const TEXT_WIDTH: i32 = 460;

/// Ends a list row whose title doesn't fit, as Steam's list does.
const ELLIPSIS: &[u8] = b"...";
/// Between the row's number and its title.
const ROW_GAP: &[u8] = b"  ";

#[derive(Debug, thiserror::Error)]
pub enum DangoError {
    #[error("dangopedia.dbs has {0} entries, more than the {ENTRIES_MAX} the payload takes")]
    TooMany(usize),
    #[error("dangopedia.dbs has no entry {0}, so its IDs are not 0 to the entry count")]
    Gap(usize),
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error("the Dangopedia data is larger than 4 GiB")]
    TooLarge,
}

/// One entry's text in the game's codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoded {
    /// The number a term mark carries, from 0. The page shows it from 1.
    pub id: i32,
    pub term: Vec<u8>,
    pub text: Vec<u8>,
    /// Where the term and the text come from.
    pub places: [Place; 2],
}

/// Encodes Steam's `entries`, each with the term and text `translation` or else the translated
/// script of `steam` gives it, if any.
///
/// # Errors
///
/// Fails when `translation` has no place for an entry.
pub fn encode(
    entries: &[Entry],
    steam: &Steam,
    translation: &Translation,
    charset: &mut Charset,
) -> Result<Vec<Encoded>, DangoError> {
    entries
        .iter()
        .map(|entry| {
            let own = translation.glossary_entry(entry.id + 1)?;
            let (term, text) = steam.translated_entry(&entry.term).map_or(
                (entry.term.as_str(), entry.description.as_str()),
                |(term, text)| (term, text),
            );
            let mut encode = |id: &str, steams: &str| {
                let (text, place) = own.own(id).map_or_else(
                    || (steams, steam.place("glossary", &own.name(id))),
                    |text| (text, Place::json(own.name(id))),
                );
                (charset.encode(text, &place).as_bytes().to_vec(), place)
            };
            let ((term, term_place), (text, text_place)) =
                (encode("term", term), encode("text", text));
            Ok(Encoded {
                id: entry.id,
                term,
                text,
                places: [term_place, text_place],
            })
        })
        .collect()
}

/// One entry's strings, as the page shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    title: Vec<Vec<u8>>,
    row: Vec<u8>,
    body: Vec<Vec<u8>>,
}

/// Everything about `entries` that doesn't fit the page, measured with the metrics `pro`: a title of
/// more than [`TITLE_LINES_MAX`] lines, or a word wider than the entry panel.
#[must_use]
pub fn check(entries: &[Encoded], pro: &Pro, charset: &Charset) -> Vec<Problem> {
    let mut problems = Vec::new();
    for entry in entries {
        let [term_place, text_place] = &entry.places;
        for (text, place, percent) in [
            (&entry.term, term_place, TITLE_PERCENT),
            (&entry.text, text_place, BODY_PERCENT),
        ] {
            for word in text.split(|&byte| byte == b' ') {
                let width = width(word, pro, percent);
                if width > TEXT_WIDTH {
                    let word = charset.decode(word);
                    let (width, room) = (width.unsigned_abs(), TEXT_WIDTH.unsigned_abs());
                    let what = too_wide(&word, width as usize, room as usize);
                    let what = format!("in one word {what}");
                    problems.push(Problem::of_text(place.clone(), &word, &what));
                }
            }
        }
        let title = lines(&entry.term, pro, TITLE_PERCENT).len();
        if title > TITLE_LINES_MAX {
            let term = charset.decode(&entry.term);
            let shorten = shorten(term.chars().count(), title, TITLE_LINES_MAX);
            let what =
                format!("takes {title} lines. The space is {TITLE_LINES_MAX} lines. {shorten}");
            problems.push(Problem::of_text(term_place.clone(), &term, &what));
        }
    }
    problems
}

/// Builds the Dangopedia data from `entries`, the read flags that unlock each entry by ID, and
/// the metrics the engine measures text with.
///
/// # Errors
///
/// Fails when the entry IDs are not 0 to the entry count.
pub fn data(
    entries: &[Encoded],
    unlocks: &BTreeMap<i32, BTreeSet<u32>>,
    pro: &Pro,
) -> Result<Vec<u8>, DangoError> {
    if entries.len() > ENTRIES_MAX {
        return Err(DangoError::TooMany(entries.len()));
    }
    let by_id: BTreeMap<i32, &Encoded> = entries.iter().map(|entry| (entry.id, entry)).collect();
    let mut records = Vec::with_capacity(entries.len() * RECORD_LEN);
    let mut tail = Tail {
        start: 4 + entries.len() * RECORD_LEN,
        bytes: Vec::new(),
    };
    for id in 0..entries.len() {
        let entry = i32::try_from(id)
            .ok()
            .and_then(|id| by_id.get(&id))
            .ok_or(DangoError::Gap(id))?;
        let shown = shown(entry, pro);
        let flags = unlocks.get(&entry.id).cloned().unwrap_or_default();

        let title = tail.strings(&shown.title)?;
        let row = tail.string(&shown.row)?;
        let body = tail.strings(&shown.body)?;
        tail.align();
        let flags_at = tail.at()?;
        for flag in &flags {
            tail.bytes.extend_from_slice(&flag.to_le_bytes());
        }

        for offset in [title, row, body, flags_at] {
            records.extend_from_slice(&offset.to_le_bytes());
        }
        for count in [shown.title.len(), shown.body.len(), flags.len()] {
            let count = u16::try_from(count).map_err(|_| DangoError::TooLarge)?;
            records.extend_from_slice(&count.to_le_bytes());
        }
        records.extend_from_slice(&[0, 0]);
    }
    let count = u32::try_from(entries.len()).map_err(|_| DangoError::TooLarge)?;
    let mut data = count.to_le_bytes().to_vec();
    data.extend_from_slice(&records);
    data.extend_from_slice(&tail.bytes);
    Ok(data)
}

/// The tables and strings after the records, addressed from the data's start.
struct Tail {
    start: usize,
    bytes: Vec<u8>,
}

impl Tail {
    fn at(&self) -> Result<u32, DangoError> {
        u32::try_from(self.start + self.bytes.len()).map_err(|_| DangoError::TooLarge)
    }

    fn align(&mut self) {
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
    }

    /// Appends a NUL-terminated string and returns its offset.
    fn string(&mut self, text: &[u8]) -> Result<u32, DangoError> {
        let at = self.at()?;
        self.bytes.extend_from_slice(text);
        self.bytes.push(0);
        Ok(at)
    }

    /// Appends a table of string offsets, then the strings, and returns the table's offset.
    fn strings(&mut self, texts: &[Vec<u8>]) -> Result<u32, DangoError> {
        self.align();
        let table = self.at()?;
        let mut next = self.start + self.bytes.len() + texts.len() * 4;
        for text in texts {
            let offset = u32::try_from(next).map_err(|_| DangoError::TooLarge)?;
            self.bytes.extend_from_slice(&offset.to_le_bytes());
            next += text.len() + 1;
        }
        for text in texts {
            self.string(text)?;
        }
        Ok(table)
    }
}

fn shown(entry: &Encoded, pro: &Pro) -> Shown {
    Shown {
        title: lines(&entry.term, pro, TITLE_PERCENT),
        row: row(entry.id + 1, &entry.term, pro),
        body: lines(&entry.text, pro, BODY_PERCENT),
    }
}

const fn is_lead_byte(byte: u8) -> bool {
    matches!(byte, 0x81..=0x9F | 0xE0..=0xFF)
}

/// The byte length of each glyph of Shift-JIS `text`.
fn glyphs(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let len = if is_lead_byte(*rest.first()?) { 2 } else { 1 };
        let (glyph, after) = rest.split_at(len.min(rest.len()));
        rest = after;
        Some(glyph)
    })
}

/// How wide the engine draws `text` at `percent` of the default size: each glyph is
/// `(left + advance) × size / 32` pixels, as in `wrap.rs`.
fn width(text: &[u8], pro: &Pro, percent: i32) -> i32 {
    let size = FONT_SIZE * percent / PERCENT;
    glyphs(text)
        .map(|glyph| {
            let code = match *glyph {
                [lead, trail] => u16::from_be_bytes([lead, trail]),
                [byte] => u16::from(byte),
                _ => 0,
            };
            pro.get(code).map_or(0, |metrics| {
                (i32::from(metrics.advance) + i32::from(metrics.left)) * size / FONT_SIZE
            })
        })
        .sum()
}

/// Breaks `text` at spaces into lines no wider than [`TEXT_WIDTH`] at `percent`. A word alone may
/// be wider, which [`check`] reports.
fn lines(text: &[u8], pro: &Pro, percent: i32) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut line: Vec<u8> = Vec::new();
    for word in text
        .split(|&byte| byte == b' ')
        .filter(|word| !word.is_empty())
    {
        let longer = if line.is_empty() {
            word.to_vec()
        } else {
            [line.as_slice(), b" ", word].concat()
        };
        if !line.is_empty() && width(&longer, pro, percent) > TEXT_WIDTH {
            lines.push(std::mem::replace(&mut line, word.to_vec()));
        } else {
            line = longer;
        }
    }
    lines.push(line);
    lines
}

/// The list row: the entry's number, then its title, cut short with `...` to fit [`ROW_WIDTH`].
fn row(number: i32, title: &[u8], pro: &Pro) -> Vec<u8> {
    let number = number.to_string().into_bytes();
    let full = [number.as_slice(), ROW_GAP, title].concat();
    if width(&full, pro, ROW_PERCENT) <= ROW_WIDTH {
        return full;
    }
    let mut kept = [number.as_slice(), ROW_GAP].concat();
    for glyph in glyphs(title) {
        let longer = [kept.as_slice(), glyph].concat();
        if width(&[longer.as_slice(), ELLIPSIS].concat(), pro, ROW_PERCENT) > ROW_WIDTH {
            break;
        }
        kept = longer;
    }
    while kept.last() == Some(&b' ') {
        kept.pop();
    }
    [kept.as_slice(), ELLIPSIS].concat()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use font::{Metrics, Pro};
    use reallive::Entry;
    use translation::{Place, Translation};

    use super::{
        BODY_PERCENT, DangoError, Encoded, RECORD_LEN, ROW_PERCENT, ROW_WIDTH, TEXT_WIDTH,
        TITLE_PERCENT, check, data, encode, width,
    };
    use crate::charset::Charset;
    use crate::text::align::Steam;
    use crate::text::seen::SeenText;

    const SLOTS: u32 = 8064;

    /// A font whose every ASCII glyph is 16 px at the default size.
    fn pro() -> Pro {
        let mut bytes = SLOTS.to_le_bytes().to_vec();
        bytes.resize(16 + SLOTS as usize * 3, 0);
        let mut pro = Pro::parse(&bytes).expect("parses");
        for code in 0x20..0x7F {
            let metrics = Metrics {
                left: 0,
                top: 0,
                advance: 16,
            };
            pro.set(code, metrics).expect("has a slot");
        }
        pro
    }

    fn entry(id: i32, term: &str, text: &str) -> Encoded {
        Encoded {
            id,
            term: term.as_bytes().to_vec(),
            text: text.as_bytes().to_vec(),
            places: ["term", "text"].map(|part| Place::json(format!("glossary.{}.{part}", id + 1))),
        }
    }

    fn u32_at(data: &[u8], at: usize) -> usize {
        u32::from_le_bytes(data[at..at + 4].try_into().expect("4 bytes")) as usize
    }

    fn u16_at(data: &[u8], at: usize) -> usize {
        usize::from(u16::from_le_bytes(
            data[at..at + 2].try_into().expect("2 bytes"),
        ))
    }

    fn string_at(data: &[u8], at: usize) -> Vec<u8> {
        let end = data[at..].iter().position(|&byte| byte == 0).expect("NUL");
        data[at..at + end].to_vec()
    }

    fn strings_at(data: &[u8], table: usize, count: usize) -> Vec<Vec<u8>> {
        assert_eq!(table % 4, 0, "the table is aligned");
        (0..count)
            .map(|index| string_at(data, u32_at(data, table + index * 4)))
            .collect()
    }

    /// What the payload reads for an entry: its title lines, row, body lines and read flags.
    struct Read {
        title: Vec<Vec<u8>>,
        row: Vec<u8>,
        body: Vec<Vec<u8>>,
        flags: Vec<usize>,
    }

    fn read(data: &[u8], id: usize) -> Read {
        let record = 4 + id * RECORD_LEN;
        let flags = u32_at(data, record + 12);
        assert_eq!(flags % 4, 0, "the flags are aligned");
        Read {
            title: strings_at(data, u32_at(data, record), u16_at(data, record + 16)),
            row: string_at(data, u32_at(data, record + 4)),
            body: strings_at(data, u32_at(data, record + 8), u16_at(data, record + 18)),
            flags: (0..u16_at(data, record + 20))
                .map(|flag| u32_at(data, flags + flag * 4))
                .collect(),
        }
    }

    fn words(lines: &[Vec<u8>]) -> Vec<Vec<u8>> {
        lines
            .iter()
            .flat_map(|line| line.split(|&byte| byte == b' '))
            .map(<[u8]>::to_vec)
            .collect()
    }

    #[test]
    fn entries_read_back_in_lines_that_fit_the_page() {
        let long = vec!["word"; 300].join(" ");
        let long_title = ["Title"; 9].join(" ");
        let entries = [entry(1, "Second", "Short."), entry(0, &long_title, &long)];
        let unlocks = BTreeMap::from([(1, BTreeSet::from([7, 300_000]))]);
        let pro = pro();
        let data = data(&entries, &unlocks, &pro).expect("builds");
        assert_eq!(u32_at(&data, 0), 2);

        let first = read(&data, 0);
        assert_eq!(first.title.len(), 2, "the long title takes two lines");
        assert_eq!(words(&first.title), words(&[long_title.into_bytes()]));
        assert!(first.body.len() > 20);
        assert_eq!(
            words(&first.body).len(),
            300,
            "every word on exactly one line"
        );
        for line in &first.title {
            assert!(width(line, &pro, TITLE_PERCENT) <= TEXT_WIDTH);
        }
        for line in &first.body {
            assert!(width(line, &pro, BODY_PERCENT) <= TEXT_WIDTH);
            assert!(!line.starts_with(b" ") && !line.ends_with(b" "));
        }
        assert!(first.row.starts_with(b"1  Title"));
        assert!(
            first.row.ends_with(b"..."),
            "the cut row ends in an ellipsis"
        );
        assert!(width(&first.row, &pro, ROW_PERCENT) <= ROW_WIDTH);
        assert_eq!(first.flags, [0_usize; 0]);

        let second = read(&data, 1);
        assert_eq!(second.title, [b"Second".to_vec()]);
        assert_eq!(second.row, b"2  Second");
        assert_eq!(second.body, [b"Short.".to_vec()]);
        assert_eq!(second.flags, [7, 300_000]);
    }

    /// Steam's own script defines a term `dangopedia.dbs` lacks, so an entry's place in it isn't
    /// its ID.
    #[test]
    fn an_entry_takes_its_text_from_the_file_then_the_translated_script_then_steam() {
        let translation = Translation::parse(
            r#"{"language": "Test", "glossary": {
                "1": {"term": "Uno"},
                "2": {"text": "El segundo."}
            }}"#,
        )
        .expect("parses");
        let steam = |id, term: &str, description: &str| Entry {
            id,
            term: term.to_owned(),
            description: description.to_owned(),
            scene: 0,
            number: 0,
        };
        let entries = [
            steam(0, "One", "The first."),
            steam(1, "Two", "The second."),
            steam(2, "Three", "The third."),
        ];
        let script = |definitions: &[[&str; 2]]| {
            let definitions = definitions
                .iter()
                .map(|&[term, text]| (term.to_owned(), text.to_owned()));
            SeenText {
                scenes: BTreeMap::from([(9820, Vec::new())]),
                definitions: BTreeMap::from([(9820, definitions.collect())]),
                ..SeenText::default()
            }
        };
        let mut steam = Steam::new(
            script(&[
                ["One", "First."],
                ["Extra", "No entry."],
                ["Two", "Second."],
                ["Three", "Third."],
            ]),
            Vec::new(),
        );
        let encode = |steam: &Steam| {
            let mut encoded = encode(&entries, steam, &translation, &mut Charset::default())
                .expect("the file has every entry");
            for entry in &mut encoded {
                entry.places = self::entry(entry.id, "", "").places;
            }
            encoded
        };
        assert_eq!(
            encode(&steam),
            [
                entry(0, "Uno", "The first."),
                entry(1, "Two", "El segundo."),
                entry(2, "Three", "The third."),
            ]
        );
        let differing = steam.translate(script(&[
            ["One", "First."],
            ["Extra", "No entry."],
            ["Two", "Second."],
            ["Three", "Third."],
        ]));
        assert_eq!(differing, []);
        assert_eq!(
            encode(&steam)[2],
            entry(2, "Three", "The third."),
            "a script that isn't translated yet doesn't replace the database"
        );
        let differing = steam.translate(script(&[
            ["One", "Es el primero."],
            ["Sobra", "Ninguna."],
            ["Dos", "Es el segundo."],
            ["Tres", "Es el tercero."],
        ]));
        assert_eq!(differing, []);
        assert_eq!(
            encode(&steam),
            [
                entry(0, "Uno", "Es el primero."),
                entry(1, "Dos", "El segundo."),
                entry(2, "Tres", "Es el tercero."),
            ]
        );
    }

    #[test]
    fn ids_must_run_from_zero() {
        let entries = [entry(0, "A", "a"), entry(2, "C", "c")];
        assert!(matches!(
            data(&entries, &BTreeMap::new(), &pro()),
            Err(DangoError::Gap(1))
        ));
    }

    #[test]
    fn a_text_that_does_not_fit_the_page_is_named_with_its_excess() {
        let entries = [
            entry(0, &["Title"; 40].join(" "), "a"),
            entry(1, "A", &format!("a {} a", "W".repeat(60))),
        ];
        let problems: Vec<String> = check(&entries, &pro(), &Charset::default())
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            problems,
            [
                "glossary.1.term: \"Title Title Title Title Title Title Title Title Title \
                 Title…\" takes 8 lines. The space is 2 lines. Shorten it by about 180 letters.",
                &format!(
                    "glossary.2.text: \"{}\" in one word is 660 px wide. The space is 460 px. \
                     Shorten it by about 19 letters.",
                    "W".repeat(60)
                ),
            ]
        );
    }
}
