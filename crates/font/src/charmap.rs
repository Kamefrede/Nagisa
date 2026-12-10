//! The Shift-JIS codes English text renders through.
//!
//! The engine draws single bytes 0x20..=0x7E as proportional Latin, so ASCII keeps its own code.
//! Typographic punctuation reuses the JIS code of the same character. Accented letters have no
//! JIS code, so they take over half-width katakana, which no English line uses. Every other code
//! keeps its Japanese glyph, including the symbols Sekai's text uses (♪ ☆ ※ ─).

/// Every character [`crate::build`] draws, with the code it is drawn into.
pub const CHARS: &[(char, u16)] = &{
    let mut chars = [(' ', 0); ASCII_LEN + EXTRA.len()];
    let mut byte = ASCII_FIRST;
    while byte <= ASCII_LAST {
        chars[(byte - ASCII_FIRST) as usize] = (byte as char, byte as u16);
        byte += 1;
    }
    let mut index = 0;
    while index < EXTRA.len() {
        chars[ASCII_LEN + index] = EXTRA[index];
        index += 1;
    }
    chars
};

const ASCII_FIRST: u8 = 0x20;
const ASCII_LAST: u8 = 0x7E;
const ASCII_LEN: usize = (ASCII_LAST - ASCII_FIRST) as usize + 1;

const EXTRA: [(char, u16); 22] = [
    ('‘', 0x8165),
    ('’', 0x8166),
    ('“', 0x8167),
    ('”', 0x8168),
    ('…', 0x8163),
    ('—', 0x815C),
    ('–', 0x815D),
    ('à', 0xA1),
    ('â', 0xA2),
    ('ç', 0xA3),
    ('è', 0xA4),
    ('é', 0xA5),
    ('ê', 0xA6),
    ('ë', 0xA7),
    ('î', 0xA8),
    ('ï', 0xA9),
    ('ñ', 0xAA),
    ('ô', 0xAB),
    ('ö', 0xAC),
    ('ù', 0xAD),
    ('û', 0xAE),
    ('ü', 0xAF),
];

/// The code a character renders through, or `None` when English text has no use for it.
#[must_use]
pub fn code(ch: char) -> Option<u16> {
    CHARS
        .iter()
        .find(|&&(candidate, _)| candidate == ch)
        .map(|&(_, code)| code)
}
