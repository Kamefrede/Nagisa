//! The build-time model of the run-time word wrap.
//!
//! It simulates the payload's word wrap (`payload/wrap.c`) with a font's `.pro` metrics, to tell
//! whether a text fits the message window. A box holds the window's [`BOX_LINES`] lines: a 4th
//! line is drawn below the screen and lost. Large print (`\s` above 100) takes more height per
//! line, so a text also overflows when its lines are taller than three default lines.
//!
//! The simulation follows the engine's layout routine (`docs/technical.md#word-wrap`): a glyph is
//! `(advance + left) × size / 32` pixels wide, the engine breaks before the glyph that takes the
//! line past [`BOX_WIDTH`], and the payload moves that break back to the last space on the line,
//! dropping the space. The window's last line ends at [`LAST_LINE_WIDTH`] instead. A line
//! without a space keeps the engine's per-character break. Two engine details are left out: the
//! one-pixel step between some character classes, and the 4-character look-back for characters
//! that must not start a line. The step never applies to Latin text, and the look-back moves a
//! break within a word or to the space before it, where the payload breaks the line anyway.

use font::Pro;
use psb::SjisString;

pub mod choice;
pub mod plate;

/// The message window's maximum line width in pixels, from the layout parameters at run time.
pub const BOX_WIDTH: i32 = 848;
/// Lines the message window shows.
pub const BOX_LINES: usize = 3;
/// The width of the window's last line, which stops short of the click-wait icon at the
/// window's bottom right (`payload/wrap.c`).
pub const LAST_LINE_WIDTH: i32 = 816;
/// The cell size the `.pro` metrics are in, and the default text size.
const FONT_SIZE: i32 = 32;
/// The gap between lines. A line is as tall as its largest glyph, plus this gap.
const LINE_GAP: i32 = 9;
const PERCENT: i32 = 100;
/// The longest text the backlog shows, in bytes with the names expanded. It copies a box into a
/// buffer of 256 bytes.
pub const BOX_BYTES: usize = 255;

const IDEOGRAPHIC_SPACE: u16 = 0x8140;
const FULL_WIDTH_ASTERISK: u16 = 0x8196;
const FULL_WIDTH_PERCENT: u16 = 0x8193;
const FULL_WIDTH_A: u16 = 0x8260;
const FULL_WIDTH_B: u16 = 0x8261;
const FULL_WIDTH_D: u16 = 0x8263;

/// The values `％Ａ` to `％Ｄ` take, in the game's codes. The payload's `substitute`
/// (`payload/names.c`) picks one by the script variables 900 to 903.
pub type FixedNames = [Vec<Vec<u8>>; 4];

/// The text the run-time name placeholders expand to. `％Ｅ` and `％Ｆ` stay as they are: no
/// English message uses them.
#[derive(Debug, Clone, Copy)]
pub struct Names<'a> {
    /// `＊Ａ`
    pub surname: &'a [u8],
    /// `＊Ｂ`
    pub given: &'a [u8],
    /// `％Ａ` to `％Ｄ`, one of the [`FixedNames`] each.
    pub fixed: [&'a [u8]; 4],
}

/// The letters and digits a typed name may hold (`check_name` in `payload/names.c`).
fn name_letters() -> impl Iterator<Item = u8> {
    (b'0'..=b'9').chain(b'A'..=b'Z').chain(b'a'..=b'z')
}

/// The widest letter a typed name may hold in `pro`, the worst case for a name.
#[must_use]
pub fn widest_letter(pro: &Pro) -> u8 {
    name_letters()
        .max_by_key(|&letter| width(pro, u16::from(letter), FONT_SIZE))
        .unwrap_or(b'W')
}

/// The narrowest letter a typed name may hold in `pro`.
#[must_use]
pub fn narrowest_letter(pro: &Pro) -> u8 {
    name_letters()
        .min_by_key(|&letter| width(pro, u16::from(letter), FONT_SIZE))
        .unwrap_or(b'i')
}

/// A name placeholder: `＊Ａ`, `＊Ｂ`, or `％Ａ` to `％Ｄ` as 0 to 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placeholder {
    Surname,
    Given,
    Fixed(usize),
}

/// The placeholder whose 4 bytes start at `text[at]`, if any.
#[must_use]
pub fn placeholder_at(text: &[u8], at: usize) -> Option<Placeholder> {
    let pair = |at: usize| {
        text.get(at..at + 2)
            .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
    };
    match (pair(at)?, pair(at + 2)?) {
        (FULL_WIDTH_ASTERISK, FULL_WIDTH_A) => Some(Placeholder::Surname),
        (FULL_WIDTH_ASTERISK, FULL_WIDTH_B) => Some(Placeholder::Given),
        (FULL_WIDTH_PERCENT, token @ FULL_WIDTH_A..=FULL_WIDTH_D) => {
            Some(Placeholder::Fixed(usize::from(token - FULL_WIDTH_A)))
        }
        _ => None,
    }
}

/// Both names `name`, and the widest value of each of the `fixed` names in `pro`: the worst case
/// for a text laid out once.
#[must_use]
pub fn widest_names<'a>(name: &'a [u8], fixed: &'a FixedNames, pro: &Pro) -> Names<'a> {
    let text_width = |text: &[u8]| -> i32 { layout(text, pro).iter().map(|line| line.width).sum() };
    Names {
        surname: name,
        given: name,
        fixed: fixed.each_ref().map(|values| {
            values
                .iter()
                .max_by_key(|value| text_width(value))
                .map_or(&b""[..], Vec::as_slice)
        }),
    }
}

/// Replaces the name placeholders the way the eboot does before layout.
#[must_use]
pub fn expand(text: &[u8], names: Names) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let name = placeholder_at(text, i).map(|placeholder| match placeholder {
            Placeholder::Surname => names.surname,
            Placeholder::Given => names.given,
            Placeholder::Fixed(token) => names.fixed[token],
        });
        if let Some(name) = name {
            out.extend_from_slice(name);
            i += 4;
            continue;
        }
        let len = if is_lead_byte(text[i]) { 2 } else { 1 };
        out.extend_from_slice(&text[i..(i + len).min(text.len())]);
        i += len;
    }
    out
}

/// The placeholders in `text`, in order.
#[must_use]
pub fn placeholders(text: &[u8]) -> Vec<Placeholder> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if let Some(placeholder) = placeholder_at(text, i) {
            found.push(placeholder);
            i += 4;
            continue;
        }
        i += if is_lead_byte(text[i]) { 2 } else { 1 };
    }
    found
}

/// A text of a message or choice that has no room in the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misfit {
    /// The message or choice: its script's archive ID and its ID.
    pub at: (u32, u32),
    pub text: Vec<u8>,
    /// What is wrong, to follow the quoted text.
    pub what: String,
}

/// How many letters of `text` show.
pub(crate) fn letters(text: &[u8]) -> usize {
    SjisString::from_bytes(text.to_vec()).map_or(0, |text| translation::letters(&text.decode()))
}

/// Says what a text's size was measured with, when it holds a name.
pub(crate) fn with_names(text: &[u8]) -> &'static str {
    if placeholders(text).is_empty() {
        ""
    } else {
        " with the longest names"
    }
}

/// Whether `byte` starts a 2-byte Shift-JIS character.
#[must_use]
pub const fn is_lead_byte(byte: u8) -> bool {
    matches!(byte, 0x81..=0x9F | 0xE0..=0xFF)
}

fn width(pro: &Pro, code: u16, size: i32) -> i32 {
    pro.get(code).map_or(0, |metrics| {
        (i32::from(metrics.advance) + i32::from(metrics.left)) * size / FONT_SIZE
    })
}

/// What the layout routine makes of one piece of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Glyph { code: u16, size: i32 },
    Newline,
}

/// Splits text the way the layout routine's escape parser does, with `base` as the default text
/// size that `\s` scales.
fn tokens(text: &[u8], base: i32) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut size = base;
    let mut i = 0;
    let digits = |i: &mut usize| {
        let mut value = 0;
        while let Some(digit) = text.get(*i).filter(|byte| byte.is_ascii_digit()) {
            value = value * 10 + i32::from(digit - b'0');
            *i += 1;
        }
        value
    };
    while i < text.len() {
        let byte = text[i];
        if byte == b'\\' {
            let letter = text.get(i + 1).copied().unwrap_or(0);
            i += 2;
            match letter {
                b'E' => {
                    digits(&mut i);
                    tokens.push(Token::Glyph {
                        code: IDEOGRAPHIC_SPACE,
                        size,
                    });
                }
                b'e' => tokens.push(Token::Glyph {
                    code: IDEOGRAPHIC_SPACE,
                    size,
                }),
                b's' | b'S' => {
                    let percent = digits(&mut i);
                    size = if percent == 0 {
                        base
                    } else {
                        base * percent / PERCENT
                    };
                }
                b'N' | b'n' | b'r' => tokens.push(Token::Newline),
                b'b' | b'c' | b'f' | b'i' => {}
                b'D' => {
                    digits(&mut i);
                    i += usize::from(text.get(i) == Some(&b';'));
                }
                _ if is_lead_byte(letter) => {
                    let trail = text.get(i).copied().unwrap_or(0);
                    i += 1;
                    tokens.push(Token::Glyph {
                        code: u16::from_be_bytes([letter, trail]),
                        size,
                    });
                }
                _ => tokens.push(Token::Glyph {
                    code: u16::from(letter),
                    size,
                }),
            }
        } else if is_lead_byte(byte) {
            let trail = text.get(i + 1).copied().unwrap_or(0);
            i += 2;
            tokens.push(Token::Glyph {
                code: u16::from_be_bytes([byte, trail]),
                size,
            });
        } else {
            i += 1;
            tokens.push(Token::Glyph {
                code: u16::from(byte),
                size,
            });
        }
    }
    tokens
}

const fn is_space(code: u16) -> bool {
    code == 0x20 || code == IDEOGRAPHIC_SPACE
}

/// The lines `text` takes after the run-time word wrap, with names already expanded.
#[must_use]
pub fn lines(text: &[u8], pro: &Pro) -> usize {
    layout(text, pro).len()
}

/// Whether `text`, with names already expanded, fits the message window: [`BOX_LINES`] lines,
/// no taller than they are at the default size, in [`BOX_BYTES`] bytes.
#[must_use]
pub fn fits_box(text: &[u8], pro: &Pro) -> bool {
    let lines = layout(text, pro);
    let heights: Vec<i32> = lines.iter().map(|line| line.height).collect();
    text.len() <= BOX_BYTES
        && lines.len() <= BOX_LINES
        && height(&heights) <= height(&[FONT_SIZE; BOX_LINES])
}

/// The height of lines laid out one under another, from the first line's top to the last
/// line's bottom.
fn height(heights: &[i32]) -> i32 {
    heights.iter().map(|height| height + LINE_GAP).sum::<i32>() - LINE_GAP
}

#[derive(Debug, Clone, Copy)]
struct Glyph {
    width: i32,
    size: i32,
    space: bool,
}

/// One line of laid-out text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// The pixels its glyphs take, without the spaces it ends on.
    pub width: i32,
    /// The size of its largest glyph, or the default size when it is empty.
    pub height: i32,
}

impl Line {
    fn new(glyphs: &[Glyph]) -> Self {
        let kept = glyphs.len() - glyphs.iter().rev().take_while(|glyph| glyph.space).count();
        Self {
            width: glyphs[..kept].iter().map(|glyph| glyph.width).sum(),
            height: glyphs
                .iter()
                .map(|glyph| glyph.size)
                .max()
                .unwrap_or(FONT_SIZE),
        }
    }
}

/// The lines `text` takes in the message window after the run-time word wrap, with names
/// already expanded.
#[must_use]
pub fn layout(text: &[u8], pro: &Pro) -> Vec<Line> {
    let limit = |line: usize| {
        if line + 1 == BOX_LINES {
            LAST_LINE_WIDTH
        } else {
            BOX_WIDTH
        }
    };
    wrapped_lines(text, pro, FONT_SIZE, limit)
}

/// The lines `text` takes after the run-time word wrap at the default text size `base`, with
/// names already expanded, when line `n` may be `limit(n)` pixels wide.
fn wrapped_lines(text: &[u8], pro: &Pro, base: i32, limit: impl Fn(usize) -> i32) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut line: Vec<Glyph> = Vec::new();
    for token in tokens(text, base) {
        let Token::Glyph { code, size } = token else {
            lines.push(Line::new(&line));
            line.clear();
            continue;
        };
        let glyph = Glyph {
            width: width(pro, code, size),
            size,
            space: is_space(code),
        };
        let used: i32 = line.iter().map(|glyph| glyph.width).sum();
        if line.is_empty() || used + glyph.width <= limit(lines.len()) {
            line.push(glyph);
            continue;
        }
        if glyph.space {
            lines.push(Line::new(&line));
            line.clear();
            continue;
        }
        let last_space = line.iter().skip(1).rposition(|glyph| glyph.space);
        let moved = last_space.map_or_else(Vec::new, |space| line.split_off(space + 2));
        lines.push(Line::new(&line));
        line = moved;
        line.push(glyph);
    }
    lines.push(Line::new(&line));
    lines
}

#[cfg(test)]
mod tests {
    use font::{Metrics, Pro};

    use super::{BOX_WIDTH, Line, Names, expand, fits_box, height, layout, lines, widest_letter};

    const SLOTS: u32 = 8064;
    const ADVANCE: u8 = 16;

    /// A font whose every ASCII glyph and the ideographic space are 16 px, except `W` at 32.
    fn pro() -> Pro {
        let mut bytes = SLOTS.to_le_bytes().to_vec();
        bytes.resize(16 + SLOTS as usize * 3, 0);
        let mut pro = Pro::parse(&bytes).expect("parses");
        for code in (0x20..0x7F).chain([0x8140]) {
            let advance = if code == u16::from(b'W') { 32 } else { ADVANCE };
            pro.set(
                code,
                Metrics {
                    left: 0,
                    top: 0,
                    advance,
                },
            )
            .expect("has a slot");
        }
        pro
    }

    /// Words of 4 letters and a space: 80 px each, so 10 words and 4 letters fill 848 px.
    fn words(count: usize) -> Vec<u8> {
        vec!["abcd"; count].join(" ").into_bytes()
    }

    #[test]
    fn breaks_at_the_last_space_that_fits() {
        let pro = pro();
        assert_eq!(BOX_WIDTH, 53 * i32::from(ADVANCE));
        // 11 words are 54 glyphs: the 11th word moves down whole, so 10 words fit a line.
        assert_eq!(lines(&words(10), &pro), 1);
        assert_eq!(lines(&words(11), &pro), 2);
        assert_eq!(lines(&words(30), &pro), 3);
        assert_eq!(lines(&words(31), &pro), 4);
    }

    #[test]
    fn the_last_line_stops_short_of_the_click_wait_icon() {
        let pro = pro();
        let mut text = b"a\\Nb\\N".to_vec();
        text.extend(words(10));
        assert_eq!(lines(&text, &pro), 3);
        // 832 px: within the 848 px of the first two lines, past the last line's 816.
        text.extend_from_slice(b" ab");
        assert_eq!(lines(&text[6..], &pro), 1);
        assert_eq!(lines(&text, &pro), 4);
    }

    #[test]
    fn a_space_at_the_edge_becomes_the_break() {
        let pro = pro();
        let mut text = vec![b'a'; 53];
        text.extend_from_slice(b" bc");
        assert_eq!(lines(&text, &pro), 2);
    }

    #[test]
    fn a_word_wider_than_the_box_breaks_per_character() {
        let pro = pro();
        assert_eq!(lines(&[b'a'; 53], &pro), 1);
        assert_eq!(lines(&[b'a'; 54], &pro), 2);
        assert_eq!(lines(&[b'a'; 107], &pro), 3);
    }

    #[test]
    fn escapes_follow_the_engine() {
        let pro = pro();
        assert_eq!(lines(b"one\\Ntwo\\nthree\\f four", &pro), 3);
        // At 50 % every glyph is 8 px, so 21 words fit one line.
        let mut small = b"\\s50".to_vec();
        small.extend(words(21));
        assert_eq!(lines(&small, &pro), 1);
        assert_eq!(lines(&words(21), &pro), 3);
    }

    #[test]
    fn term_marks_take_no_width() {
        let pro = pro();
        let mut marked = b"\\D12;".to_vec();
        marked.extend_from_slice(&[b'a'; 53]);
        marked.extend_from_slice(b"\\D;");
        assert_eq!(lines(&marked, &pro), 1);
    }

    #[test]
    fn large_print_takes_more_height() {
        let pro = pro();
        let heights = |text: &[u8]| -> Vec<i32> {
            layout(text, &pro).iter().map(|line| line.height).collect()
        };
        // 125 % is 40 px. Two large lines fit the height of three default lines, and a large 3rd
        // line does not.
        assert_eq!(height(&heights(b"\\s125a\\Nb")), 89);
        assert!(fits_box(b"\\s125a\\Nb", &pro));
        assert!(!fits_box(b"a\\Nb\\s125\\Nc", &pro));
        assert!(fits_box(b"a\\Nb\\Nc", &pro));
    }

    #[test]
    fn a_box_must_fit_the_backlogs_buffer() {
        let pro = pro();
        // At 50 % a line holds 106 glyphs.
        let small = |count: usize| [b"\\s50".to_vec(), vec![b'a'; count]].concat();
        assert!(fits_box(&small(251), &pro));
        assert!(!fits_box(&small(252), &pro));
    }

    #[test]
    fn a_line_broken_at_a_space_leaves_the_space_out() {
        let pro = pro();
        let text = words(11);
        assert_eq!(
            layout(&text, &pro),
            [
                Line {
                    width: 10 * 64 + 9 * 16,
                    height: 32
                },
                Line {
                    width: 64,
                    height: 32
                }
            ]
        );
    }

    #[test]
    fn names_count_toward_the_width() {
        let pro = pro();
        let name = vec![widest_letter(&pro); 16];
        let names = Names {
            surname: &name,
            given: &name,
            fixed: [b"X"; 4],
        };
        let sjis = psb::SjisString::encode("＊Ａ ＊Ｂ ％Ａ").expect("encodes");
        let expanded = expand(sjis.as_bytes(), names);
        assert_eq!(expanded.len(), 16 + 1 + 16 + 1 + 1);
        // Two 512 px names cannot share an 848 px line.
        assert_eq!(lines(&expanded, &pro), 2);
    }
}
