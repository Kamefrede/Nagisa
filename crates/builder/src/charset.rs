//! The game codes a translation's text takes, assigned as the text is written.
//!
//! Text is Unicode until [`Charset::encode`], the one place it becomes the engine's Shift-JIS.
//! English characters have fixed codes ([`font::charmap`]). Every other letter Shift-JIS lacks
//! takes the next free half-width katakana code, a single byte that no translation needs. So
//! the font is built after all text is encoded, with [`Charset::drawn`] as its Latin characters.

use std::collections::BTreeMap;

use font::charmap;
use psb::SjisString;
use translation::{Place, Problem};

/// Unicode's half-width katakana, whose codes the Latin letters take.
const HALF_WIDTH_KATAKANA: std::ops::RangeInclusive<char> = '｡'..='ﾟ';
/// Stands in the text for a character that has no code, so that the rest can still be checked.
const NO_CODE: u16 = b'?' as u16;

/// Where a character is first used, for problems the font finds.
#[derive(Debug, Clone)]
struct Used {
    code: u16,
    place: Place,
}

/// The codes of every character the translation has used so far.
#[derive(Debug, Clone, Default)]
pub struct Charset {
    /// The letters that took a katakana code.
    letters: Vec<(char, u16)>,
    /// Every character that is not ASCII.
    used: BTreeMap<char, Used>,
    /// The characters that have no code, each where it is first used, and the texts that no
    /// string literal can hold.
    pub problems: Vec<Problem>,
}

impl Charset {
    /// Encodes `text`, which sits at `place`.
    ///
    /// Half-width katakana have no code, since theirs draw other letters now, and neither has a
    /// letter past the last free code. Each is one of [`Self::problems`].
    pub fn encode(&mut self, text: &str, place: &Place) -> SjisString {
        let mut bytes = Vec::with_capacity(text.len());
        for ch in text.chars() {
            if let Ok(ascii) = u8::try_from(ch)
                && ascii.is_ascii()
            {
                bytes.push(ascii);
                continue;
            }
            let known = self.used.get(&ch).map(|used| used.code);
            let code = known.unwrap_or_else(|| self.assign(ch, text, place));
            match code.to_be_bytes() {
                [0, single] => bytes.push(single),
                double => bytes.extend_from_slice(&double),
            }
        }
        SjisString::from_bytes(bytes).unwrap_or_else(|error| {
            let what = format!("can't be stored: {error}.");
            self.problems
                .push(Problem::of_text(place.clone(), text, &what));
            SjisString::default()
        })
    }

    fn assign(&mut self, ch: char, text: &str, place: &Place) -> u16 {
        let free = || charmap::free_codes().nth(self.letters.len());
        let no_code = if HALF_WIDTH_KATAKANA.contains(&ch) {
            Err(format!(
                "has '{ch}', which the game no longer shows as itself. When it stands for a \
                 letter in the translated Seen.txt, list it under characters in translation.json."
            ))
        } else if let Some(code) = charmap::code(ch).or_else(|| shift_jis(ch)) {
            Ok(code)
        } else if let Some(code) = free() {
            self.letters.push((ch, code));
            Ok(code)
        } else {
            Err(format!(
                "has '{ch}', one more letter than the game font has room for. A translation can \
                 use {} letters beyond the built-in ones.",
                self.letters.len()
            ))
        };
        let code = no_code.unwrap_or_else(|what| {
            self.problems
                .push(Problem::of_text(place.clone(), text, &what));
            NO_CODE
        });
        let place = place.clone();
        self.used.insert(ch, Used { code, place });
        code
    }

    /// Every character the Latin font draws, with its code: the fixed ones, then this
    /// translation's own.
    #[must_use]
    pub fn drawn(&self) -> Vec<(char, u16)> {
        [charmap::CHARS, &self.letters].concat()
    }

    /// Every character used so far that is not ASCII, with its code and the place that uses it
    /// first.
    pub fn used(&self) -> impl Iterator<Item = (char, u16, &Place)> {
        self.used
            .iter()
            .map(|(&ch, used)| (ch, used.code, &used.place))
    }

    /// Reads encoded text back, to quote it.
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
    use translation::Place;

    use super::Charset;

    #[test]
    fn english_keeps_its_codes_and_other_letters_take_the_free_ones_in_order() {
        let mut charset = Charset::default();
        let place = Place::json("a test");
        let mut encode = |text: &str| charset.encode(text, &place).as_bytes().to_vec();
        assert_eq!(encode("Don’t＊Ａ"), b"Don\x81\x66t\x81\x96\x82\x60");
        // é and ñ have fixed codes. ¿ comes first, then ó, then the repeated ¿.
        assert_eq!(encode("¿Qué?"), b"\xB0Qu\xA5?");
        assert_eq!(encode("niñó¿"), b"ni\xAA\xB1\xB0");
        // Shift-JIS writes ¥ as a backslash, which starts an escape.
        assert_eq!(encode("¥"), b"\xB2");
        let text = "¿Qué? ＊Ａ’♪";
        let encoded = charset.encode(text, &place);
        assert_eq!(charset.decode(encoded.as_bytes()), text);
        assert_eq!(charset.problems, []);
    }

    #[test]
    fn a_character_without_a_code_is_told_once_where_it_is_first_used() {
        let mut charset = Charset::default();
        charset.encode("caf｢", &Place::seen("scene 415, line 3"));
        charset.encode("t｢", &Place::seen("scene 415, line 4"));

        // 48 of the 63 katakana codes are free.
        let cyrillic_supplement: String = ('\u{500}'..'\u{530}').collect();
        charset.encode(&cyrillic_supplement, &Place::json("lines.a:1"));
        let encoded = charset.encode("tő", &Place::json("lines.a:2"));
        assert_eq!(encoded.as_bytes(), b"t?");
        let problems: Vec<String> = charset.problems.iter().map(ToString::to_string).collect();
        assert_eq!(
            problems,
            [
                "scene 415, line 3: \"caf｢\" has '｢', which the game no longer shows as itself. \
                 When it stands for a letter in the translated Seen.txt, list it under characters \
                 in translation.json.",
                "lines.a:2: \"tő\" has 'ő', one more letter than the game font has room for. A \
                 translation can use 48 letters beyond the built-in ones.",
            ]
        );
    }
}
