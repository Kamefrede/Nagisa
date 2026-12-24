//! The Shift-JIS codes Latin text renders through.
//!
//! The engine draws single bytes 0x20..=0x7E as proportional Latin, so ASCII keeps its own code.
//! Typographic punctuation reuses the JIS code of the same character. Accented letters have no
//! JIS code, so they take over half-width katakana, which no Latin text uses. A few of those codes
//! are fixed, and a translation's other letters take the [`free_codes`]. Every other code keeps
//! its Japanese glyph, including the symbols Sekai's text uses (♪ ☆ ※ ─).

use std::ops::RangeInclusive;

/// The single-byte codes of half-width katakana.
const HALF_WIDTH_KATAKANA: RangeInclusive<u16> = 0xA1..=0xDF;

/// Every character with a fixed code, which every translation's font draws.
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

/// The half-width katakana codes that [`CHARS`] leaves to a translation's other letters.
pub fn free_codes() -> impl Iterator<Item = u16> {
    HALF_WIDTH_KATAKANA.filter(|&code| !is_fixed(code))
}

/// Whether `code` draws one of [`CHARS`].
#[must_use]
pub fn is_fixed(code: u16) -> bool {
    CHARS.iter().any(|&(_, fixed)| fixed == code)
}

/// The fixed code of a character, or `None` when it has none.
#[must_use]
pub fn code(ch: char) -> Option<u16> {
    CHARS
        .iter()
        .find(|&&(candidate, _)| candidate == ch)
        .map(|&(_, code)| code)
}
