//! What is wrong with a translation, in the terms of the person who writes it.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};

/// The most characters of a text that a message quotes.
const QUOTED_MAX: usize = 60;

/// A part of the `translation` folder, in the order problems are reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum File {
    /// The folder itself, such as a file that doesn't belong in it.
    Folder,
    /// `translation.json`.
    Json,
    /// The translated `Seen.txt`.
    Seen,
    /// The `overrides` folder.
    Overrides,
}

impl fmt::Display for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Folder => "translation folder",
            Self::Json => "translation.json",
            Self::Seen => "Seen.txt",
            Self::Overrides => "overrides",
        })
    }
}

/// Where a text or file of the translation sits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub file: File,
    /// The entry as the translator knows it, such as `system.save_prompt`.
    pub entry: String,
}

impl Place {
    /// An entry of `translation.json`.
    #[must_use]
    pub fn json(entry: impl Into<String>) -> Self {
        Self {
            file: File::Json,
            entry: entry.into(),
        }
    }

    /// A place in the translated `Seen.txt`.
    #[must_use]
    pub fn seen(entry: impl Into<String>) -> Self {
        Self {
            file: File::Seen,
            entry: entry.into(),
        }
    }
}

/// Something the translator has to fix before the patch can be built.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Problem {
    pub place: Place,
    /// Sentences that say what is wrong and how to fix it. They follow the entry's name.
    pub message: String,
}

impl Problem {
    pub fn new(place: Place, message: impl Into<String>) -> Self {
        Self {
            place,
            message: message.into(),
        }
    }

    /// A problem of `text`, which the message quotes before `what`.
    #[must_use]
    pub fn of_text(place: Place, text: &str, what: &str) -> Self {
        Self::new(place, format!("{} {what}", quoted(text)))
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place.entry, self.message)
    }
}

/// Each of `letters` once, listed for a message, or `None` when there are none.
pub fn listed(letters: impl Iterator<Item = char>) -> Option<String> {
    let letters: BTreeSet<char> = letters.collect();
    let listed: Vec<String> = letters.iter().map(|ch| format!("'{ch}'")).collect();
    (!listed.is_empty()).then(|| listed.join(", "))
}

/// Says by about how many of its `letters` to shorten a text that takes `takes` of something that
/// has only `room`.
#[must_use]
pub fn shorten(letters: usize, takes: usize, room: usize) -> String {
    let excess = (letters * takes.saturating_sub(room))
        .div_ceil(takes.max(1))
        .max(1);
    let plural = if excess == 1 { "" } else { "s" };
    format!("Shorten it by about {excess} letter{plural}.")
}

/// Says that `text` is `width` pixels wide where only `room` fit.
#[must_use]
pub fn too_wide(text: &str, width: usize, room: usize) -> String {
    format!(
        "is {width} px wide. The space is {room} px. {}",
        shorten(letters(text), width, room)
    )
}

/// How many letters of `text` show, without its control codes.
#[must_use]
pub fn letters(text: &str) -> usize {
    let mut hidden = false;
    readable(text)
        .chars()
        .filter(|&ch| {
            let starts = ch == '{';
            let shows = !hidden && !starts;
            hidden = (hidden || starts) && ch != '}';
            shows
        })
        .count()
}

/// A story line as an image shows it: on one row, without its control codes. The player's name
/// stays a token, since no image can show it.
#[must_use]
pub fn plain(text: &str) -> String {
    let readable = readable(text);
    let mut plain = String::with_capacity(readable.len());
    let mut rest = readable.as_str();
    while let Some((before, token, after)) = rest.split_once('{').and_then(|(before, rest)| {
        let (token, after) = rest.split_once('}')?;
        Some((before, token, after))
    }) {
        plain.push_str(before);
        match token {
            "break" | "click" => plain.push(' '),
            "surname" | "given_name" => {
                let _ = write!(plain, "{{{token}}}");
            }
            _ => {}
        }
        rest = after;
    }
    plain.push_str(rest);
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` between quotation marks, with its control codes as the tokens of `translation.json`.
/// A long text is cut short.
#[must_use]
pub fn quoted(text: &str) -> String {
    quoted_as_written(&readable(text))
}

/// As [`quoted`], for a text of `translation.json` that isn't converted yet.
pub fn quoted_as_written(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    if text.chars().count() <= QUOTED_MAX {
        return format!("\"{text}\"");
    }
    let start: String = text.chars().take(QUOTED_MAX).collect();
    format!("\"{}…\"", start.trim_end())
}

/// `text` with the game's control codes written as tokens.
pub fn readable(text: &str) -> String {
    let mut readable = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        readable.push_str(&rest[..at]);
        let code = &rest[at + 1..];
        let digits = |code: &str| code.chars().take_while(char::is_ascii_digit).count();
        rest = match code.chars().next() {
            Some('N' | 'n') => {
                readable.push_str("{break}");
                &code[1..]
            }
            Some('f') => {
                readable.push_str("{click}");
                &code[1..]
            }
            Some('c') => {
                readable.push_str("{center}");
                &code[1..]
            }
            Some('s') => {
                let end = 1 + digits(&code[1..]);
                let _ = write!(readable, "{{size:{}}}", &code[1..end]);
                &code[end..]
            }
            Some('D') => {
                let end = 1 + digits(&code[1..]);
                match code[1..end].parse::<u32>() {
                    Ok(entry) => {
                        let _ = write!(readable, "{{term:{}}}", u64::from(entry) + 1);
                    }
                    Err(_) => readable.push_str("{/term}"),
                }
                let after = &code[end..];
                after.strip_prefix(';').unwrap_or(after)
            }
            _ => {
                readable.push('\\');
                code
            }
        };
    }
    readable.push_str(rest);
    readable
        .replace("＊Ａ", "{surname}")
        .replace("＊Ｂ", "{given_name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_text_shows_tokens_instead_of_codes() {
        assert_eq!(
            quoted(r"\c＊Ｂ!\f \D12;Té\D;\Nno"),
            format!(
                r#""{{center}}{{given_name}}!{{click}} {{term:{}}}Té{{/term}}{{break}}no""#,
                13
            )
        );
        let long = format!("{} end", "word ".repeat(12));
        assert_eq!(quoted(&long), format!("\"{}…\"", long[..59].trim_end()));
    }

    #[test]
    fn a_plain_line_keeps_only_what_an_image_can_show() {
        assert_eq!(
            plain(r"\s125Al \D12;lugar\D;\Ndonde\f se cumplen.").as_str(),
            "Al lugar donde se cumplen."
        );
        assert_eq!(plain("Ven, ＊Ｂ."), "Ven, {given_name}.");
    }

    #[test]
    fn a_wide_text_says_by_how_much_to_shorten_it() {
        assert_eq!(
            too_wide(r"{man-em}Abrir{}\nel menú", 312, 264),
            "is 312 px wide. The space is 264 px. Shorten it by about 2 letters."
        );
        assert_eq!(shorten(10, 101, 100), "Shorten it by about 1 letter.");
    }
}
