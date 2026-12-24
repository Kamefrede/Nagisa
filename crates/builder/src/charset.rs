//! The game codes a translation's text takes, assigned as the text is written.
//!
//! Text is Unicode until [`Charset::encode`], the one place it becomes the engine's Shift-JIS.
//! English characters have fixed codes ([`font::charmap`]). Every other letter Shift-JIS lacks
//! takes the next free half-width katakana code, a single byte that no translation needs. So
//! the font is built after all text is encoded, with [`Charset::drawn`] as its Latin characters.

use std::collections::BTreeMap;
use std::fmt::Display;

use font::charmap;
use psb::{SjisString, StringError};

/// Unicode's half-width katakana, whose codes the Latin letters take.
const HALF_WIDTH_KATAKANA: std::ops::RangeInclusive<char> = '｡'..='ﾟ';

#[derive(Debug, thiserror::Error)]
pub enum CharsetError {
    #[error(
        "{place} has {ch:?}, which no longer shows as itself. When it stands for a letter in the \
         translated Seen.txt, list it under characters in translation.json"
    )]
    Katakana { ch: char, place: String },
    #[error(
        "{place} has {ch:?}, one more letter than the game font has room for. A translation can \
         use {room} letters that Shift-JIS lacks"
    )]
    Full {
        ch: char,
        place: String,
        room: usize,
    },
    #[error("{place}: {source}")]
    Text { place: String, source: StringError },
}

/// Where a character is first used, for error messages.
#[derive(Debug, Clone)]
struct Used {
    code: u16,
    place: String,
}

/// The codes of every character the translation has used so far.
#[derive(Debug, Clone, Default)]
pub struct Charset {
    /// The letters that took a katakana code.
    letters: Vec<(char, u16)>,
    /// Every character that is not ASCII.
    used: BTreeMap<char, Used>,
}

impl Charset {
    /// Encodes `text`. `place` names the text in error messages.
    ///
    /// # Errors
    ///
    /// Fails when the text has half-width katakana, whose codes draw other letters now, when no
    /// code is left for a letter, or when a string literal can't hold the text.
    pub fn encode(&mut self, text: &str, place: &impl Display) -> Result<SjisString, CharsetError> {
        let mut bytes = Vec::with_capacity(text.len());
        for ch in text.chars() {
            if let Ok(ascii) = u8::try_from(ch)
                && ascii.is_ascii()
            {
                bytes.push(ascii);
                continue;
            }
            let code = match self.used.get(&ch) {
                Some(used) => used.code,
                None => self.assign(ch, place)?,
            };
            match code.to_be_bytes() {
                [0, single] => bytes.push(single),
                double => bytes.extend_from_slice(&double),
            }
        }
        SjisString::from_bytes(bytes).map_err(|source| CharsetError::Text {
            place: place.to_string(),
            source,
        })
    }

    fn assign(&mut self, ch: char, place: &impl Display) -> Result<u16, CharsetError> {
        let place = place.to_string();
        if HALF_WIDTH_KATAKANA.contains(&ch) {
            return Err(CharsetError::Katakana { ch, place });
        }
        let code = if let Some(code) = charmap::code(ch).or_else(|| shift_jis(ch)) {
            code
        } else {
            let Some(code) = charmap::free_codes().nth(self.letters.len()) else {
                let room = self.letters.len();
                return Err(CharsetError::Full { ch, place, room });
            };
            self.letters.push((ch, code));
            code
        };
        self.used.insert(ch, Used { code, place });
        Ok(code)
    }

    /// Every character the Latin font draws, with its code: the fixed ones, then this
    /// translation's own.
    #[must_use]
    pub fn drawn(&self) -> Vec<(char, u16)> {
        [charmap::CHARS, &self.letters].concat()
    }

    /// Every character used so far that is not ASCII, with its code and the place that uses it
    /// first.
    pub fn used(&self) -> impl Iterator<Item = (char, u16, &str)> {
        self.used
            .iter()
            .map(|(&ch, used)| (ch, used.code, used.place.as_str()))
    }

    /// Reads encoded text back, for error messages and checks.
    #[must_use]
    pub fn decode(&self, text: &[u8]) -> String {
        let drawn = self.drawn();
        let letter = |katakana| {
            let encoded = SjisString::encode(char::encode_utf8(katakana, &mut [0; 4])).ok()?;
            let &[code] = encoded.as_bytes() else {
                return None;
            };
            let letter = drawn.iter().find(|&&(_, drawn)| drawn == u16::from(code));
            letter.map(|&(ch, _)| ch)
        };
        SjisString::from_bytes(text.to_vec())
            .map_or_else(|_| String::new(), |text| text.decode())
            .chars()
            .map(|ch| {
                if HALF_WIDTH_KATAKANA.contains(&ch) {
                    letter(ch).unwrap_or(ch)
                } else {
                    ch
                }
            })
            .collect()
    }
}

/// The double-byte Shift-JIS code of a character. `¥` and `‾` have none: they encode as the
/// backslash and tilde bytes, which the engine reads as those.
fn shift_jis(ch: char) -> Option<u16> {
    let encoded = SjisString::encode(ch.encode_utf8(&mut [0; 4])).ok()?;
    let double = <[u8; 2]>::try_from(encoded.as_bytes()).ok()?;
    Some(u16::from_be_bytes(double))
}

#[cfg(test)]
mod tests {
    use super::{Charset, CharsetError};

    #[test]
    fn english_keeps_its_codes_and_other_letters_take_the_free_ones_in_order() {
        let mut charset = Charset::default();
        let mut encode = |text: &str| {
            let encoded = charset.encode(text, &"a test").expect("encodes");
            encoded.as_bytes().to_vec()
        };
        assert_eq!(encode("Don’t＊Ａ"), b"Don\x81\x66t\x81\x96\x82\x60");
        // é and ñ have fixed codes. ¿ comes first, then ó, then the repeated ¿.
        assert_eq!(encode("¿Qué?"), b"\xB0Qu\xA5?");
        assert_eq!(encode("niñó¿"), b"ni\xAA\xB1\xB0");
        // Shift-JIS writes ¥ as a backslash, which starts an escape.
        assert_eq!(encode("¥"), b"\xB2");
        let text = "¿Qué? ＊Ａ’♪";
        let encoded = charset.encode(text, &"a test").expect("encodes");
        assert_eq!(charset.decode(encoded.as_bytes()), text);
    }

    #[test]
    fn errors_name_the_character_and_its_place() {
        let mut charset = Charset::default();
        let error = |charset: &mut Charset, text: &str, place: &str| {
            charset.encode(text, &place).expect_err("fails").to_string()
        };
        assert!(
            error(&mut charset, "caf｢", "Seen.txt 415:3").starts_with("Seen.txt 415:3 has '｢'")
        );

        // 48 of the 63 katakana codes are free.
        let cyrillic_supplement: String = ('\u{500}'..'\u{530}').collect();
        charset
            .encode(&cyrillic_supplement, &"lines.a:1")
            .expect("all fit");
        assert!(matches!(
            charset.encode("ő", &"lines.a:2"),
            Err(CharsetError::Full {
                ch: 'ő',
                room: 48,
                ..
            })
        ));
    }
}
