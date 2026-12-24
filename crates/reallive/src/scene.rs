//! A scene's text lines and choices.

use std::collections::BTreeMap;

use encoding_rs::{SHIFT_JIS, WINDOWS_1252};

use crate::bytecode::{self, Command, Element};
use crate::{Error, Scene};

/// The scene that plays voices: `farcall_with(9600, 0, koe, ...)`.
const VOICE_SCENE: i32 = 9600;
const SPEAKER_OPEN: char = '【';
const SPEAKER_CLOSE: char = '】';
/// Jump opcodes 0 to 4 are `goto`, `goto_if`, `goto_unless`, `goto_on` and `goto_case`. The
/// ones above call subroutines.
const LAST_GOTO: u16 = 4;
/// `FontSize(size)` sets the text size, and `FontSize()` resets it.
const FONT_SIZE: u16 = 101;
/// The text every scene ends with. Unreachable bytes follow it.
const SCENE_END: &str = "ＳｅｅｎＥｎｄ";
/// `title(str)` sets the window subtitle, which the save menu shows as the slot's label.
const TITLE: u16 = 0;

/// A text line or a choice, in code order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Line(Line),
    Choice(Choice),
}

/// The text shown between two clicks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    /// The voice played with the line.
    pub koe: Option<u32>,
    /// The Japanese speaker tag. `＊Ａ`/`＊Ｂ` stand for the protagonist's names and `％Ａ` for a
    /// heroine's name.
    pub speaker: Option<String>,
    pub segments: Vec<Segment>,
}

/// A piece of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    /// A call into another scene that prints text, such as a name or a Dangopedia term.
    Call {
        scene: i32,
        entry: i32,
        args: Vec<Arg>,
    },
    /// Waits for a click without clearing the window (`spause`).
    Wait,
    /// A hard line break (`br`).
    Break,
    /// Prints a string variable (`###PRINT`).
    Print,
    /// The text after it is sized (`FontSize(size)`), or back at the default size
    /// (`FontSize()`). CLANNAD computes the size at run time, so only the switch is kept.
    FontSize {
        sized: bool,
    },
}

/// A literal argument of an inline [`Segment::Call`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Int(i32),
    Str(String),
}

/// A choice between options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub options: Vec<String>,
}

impl Item {
    /// Replaces each character of the item's text that stands for another in `characters`.
    ///
    /// Shift-JIS lacks accented letters, so a translated `Seen.txt` stores them as characters
    /// its language doesn't use, and its Steam font draws those as the letters. The speaker tag
    /// stays as it is.
    pub fn replace_characters(&mut self, characters: &BTreeMap<char, char>) {
        let replace = |text: &mut String| {
            *text = text
                .chars()
                .map(|ch| characters.get(&ch).copied().unwrap_or(ch))
                .collect();
        };
        match self {
            Self::Choice(choice) => choice.options.iter_mut().for_each(replace),
            Self::Line(line) => {
                for segment in &mut line.segments {
                    match segment {
                        Segment::Text(text) => replace(text),
                        Segment::Call { args, .. } => {
                            for arg in args {
                                if let Arg::Str(text) = arg {
                                    replace(text);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

impl Line {
    /// The line's text with calls, waits and breaks left out.
    #[must_use]
    pub fn plain_text(&self) -> String {
        self.segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Moves a `【speaker】` tag out of the first text segment, when only calls (effects) come
    /// before it.
    fn take_speaker(&mut self) {
        let Some(first) = self.segments.iter().position(|segment| {
            !matches!(segment, Segment::Call { .. } | Segment::FontSize { .. })
        }) else {
            return;
        };
        let Segment::Text(text) = &mut self.segments[first] else {
            return;
        };
        let Some(rest) = text.strip_prefix(SPEAKER_OPEN) else {
            return;
        };
        let Some((speaker, after)) = rest.split_once(SPEAKER_CLOSE) else {
            return;
        };
        self.speaker = Some(speaker.to_owned());
        *text = after.to_owned();
        if text.is_empty() {
            self.segments.remove(first);
        }
    }
}

impl Scene {
    /// Every text line and choice, in code order.
    ///
    /// A line ends at a click (`pause`, `page` or `par`), a cleared or hidden window, a jump or a
    /// choice. A `goto` that only skips code showing nothing leaves the line open. A voice call
    /// starts a new line and belongs to it. Reading stops at the scene's closing `ＳｅｅｎＥｎｄ` text.
    ///
    /// The font size carries over from line to line until `FontSize()` resets it. A line starts at
    /// the default size, and a [`Segment::FontSize`] goes before any text whose size differs from
    /// the text before it.
    ///
    /// # Errors
    ///
    /// Fails when the bytecode does not walk.
    pub fn items(&self) -> Result<Vec<Item>, Error> {
        let elements = self.elements()?;
        let mut items = Vec::new();
        let mut line: Option<Line> = None;
        let mut koe = None;
        let mut sized = false;
        let close = |line: &mut Option<Line>, items: &mut Vec<Item>| {
            if let Some(mut done) = line.take() {
                done.take_speaker();
                items.push(Item::Line(done));
            }
        };
        for (index, (_, element)) in elements.iter().enumerate() {
            let segment = match element {
                Element::Other => continue,
                Element::Text(raw) => {
                    let text = unquote(raw);
                    if text.starts_with(SCENE_END) {
                        break;
                    }
                    if text.is_empty() {
                        continue;
                    }
                    Segment::Text(text)
                }
                Element::Print => Segment::Print,
                Element::Jump(command, targets) => {
                    if !skips_nothing_shown(&elements, index, *command, targets) {
                        close(&mut line, &mut items);
                    }
                    continue;
                }
                Element::Select(_, options) => {
                    close(&mut line, &mut items);
                    let options = options.iter().map(|option| unquote(option)).collect();
                    items.push(Item::Choice(Choice { options }));
                    continue;
                }
                Element::Command(command, params) => {
                    let command = *command;
                    if let Some(voice) = voice(command, params) {
                        close(&mut line, &mut items);
                        koe = Some(voice);
                        continue;
                    }
                    if ends_line(command) {
                        close(&mut line, &mut items);
                        continue;
                    }
                    if command.is(0, 3, FONT_SIZE) {
                        sized = command.argc > 0;
                        continue;
                    }
                    let Some(segment) = inline(command, params) else {
                        continue;
                    };
                    if line.is_none() {
                        continue;
                    }
                    segment
                }
            };
            let segments = &mut line
                .get_or_insert_with(|| Line {
                    koe: koe.take(),
                    ..Line::default()
                })
                .segments;
            if matches!(segment, Segment::Text(_)) && line_sized(segments) != sized {
                segments.push(Segment::FontSize { sized });
            }
            segments.push(segment);
        }
        close(&mut line, &mut items);
        Ok(items)
    }

    /// The string of every `title()` call, in code order.
    ///
    /// Steam shows a title in the game window's title bar, so it is Windows-1252, unlike the
    /// Shift-JIS of every other text.
    ///
    /// # Errors
    ///
    /// Fails when the bytecode does not walk.
    pub fn titles(&self) -> Result<Vec<String>, Error> {
        let titles = self
            .elements()?
            .into_iter()
            .filter_map(|(_, element)| match element {
                Element::Command(command, params) if command.is(1, 4, TITLE) => {
                    let [title] = params.as_slice() else {
                        return None;
                    };
                    let bytes = unquoted_bytes(title);
                    let title = WINDOWS_1252.decode_without_bom_handling(&bytes).0;
                    Some(title.into_owned())
                }
                _ => None,
            })
            .collect();
        Ok(titles)
    }

    fn elements(&self) -> Result<Vec<(usize, Element<'_>)>, Error> {
        bytecode::elements(&self.bytecode).map_err(|offset| {
            self.bytecode
                .get(offset)
                .map_or(Error::Truncated { scene: self.number }, |&byte| {
                    Error::Malformed {
                        scene: self.number,
                        offset,
                        byte,
                    }
                })
        })
    }
}

/// Whether the jump at `index` is a `goto` that only skips forward over elements that show
/// nothing, so the line goes on across it. CLANNAD rounds a computed `FontSize` this way between
/// a speaker tag and the text it sizes.
fn skips_nothing_shown(
    elements: &[(usize, Element<'_>)],
    index: usize,
    command: Command,
    targets: &[usize],
) -> bool {
    if command.opcode > LAST_GOTO {
        return false;
    }
    let at = elements[index].0;
    let Some(&end) = targets.iter().max() else {
        return false;
    };
    if targets.iter().any(|&target| target <= at) {
        return false;
    }
    elements[index + 1..]
        .iter()
        .take_while(|(offset, _)| *offset < end)
        .all(|(_, element)| match element {
            Element::Other => true,
            Element::Command(command, params) => {
                voice(*command, params).is_none()
                    && !ends_line(*command)
                    && inline(*command, params).is_none()
            }
            _ => false,
        })
}

/// Whether text added to the end of `segments` would show at a set size.
fn line_sized(segments: &[Segment]) -> bool {
    segments
        .iter()
        .rev()
        .find_map(|segment| match segment {
            Segment::FontSize { sized } => Some(*sized),
            _ => None,
        })
        .unwrap_or(false)
}

/// `pause`, `page` and `par` wait for a click and clear the line. `msgHide`, `msgClear`,
/// `msgHideAll` and `msgClearAll` start a new page.
fn ends_line(command: Command) -> bool {
    [17, 210, 3, 151, 152, 161, 162]
        .into_iter()
        .any(|opcode| command.is(0, 3, opcode))
}

fn voice(command: Command, params: &[&[u8]]) -> Option<u32> {
    if !command.is(0, 1, 18) {
        return None;
    }
    let [scene, _, koe, ..] = params else {
        return None;
    };
    if int(scene) != Some(VOICE_SCENE) {
        return None;
    }
    let Some(Arg::Int(koe)) = arg(koe) else {
        return None;
    };
    u32::try_from(koe).ok()
}

/// Commands that shape a line's text: calls that print text, `spause` and `br`.
fn inline(command: Command, params: &[&[u8]]) -> Option<Segment> {
    if command.is(0, 3, 205) {
        return Some(Segment::Wait);
    }
    if command.is(0, 3, 201) {
        return Some(Segment::Break);
    }
    if !command.is(0, 1, 12) && !command.is(0, 1, 18) {
        return None;
    }
    let [scene, entry, rest @ ..] = params else {
        return None;
    };
    Some(Segment::Call {
        scene: int(scene)?,
        entry: int(entry)?,
        args: rest.iter().filter_map(|param| arg(param)).collect(),
    })
}

/// An integer constant, `$ FF <i32>`.
const fn int(param: &[u8]) -> Option<i32> {
    let [b'$', 0xFF, a, b, c, d] = *param else {
        return None;
    };
    Some(i32::from_le_bytes([a, b, c, d]))
}

/// An integer constant or a string, optionally behind an `a <tag>` prefix.
fn arg(param: &[u8]) -> Option<Arg> {
    let param = match param {
        [b'a', _, rest @ ..] => rest,
        _ => param,
    };
    if param.first() == Some(&b'$') {
        return int(param).map(Arg::Int);
    }
    Some(Arg::Str(unquote(param)))
}

fn unquote(raw: &[u8]) -> String {
    let bytes = unquoted_bytes(raw);
    SHIFT_JIS.decode_without_bom_handling(&bytes).0.into_owned()
}

/// Reads quotes as libreallive's `TextoutElement::GetText`: quotes toggle, `\"` inside quotes is
/// a quote.
fn unquoted_bytes(raw: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(raw.len());
    let mut quoted = false;
    let mut at = 0;
    while at < raw.len() {
        let byte = raw[at];
        if byte == b'"' {
            quoted = !quoted;
            at += 1;
        } else if quoted && byte == b'\\' && raw.get(at + 1) == Some(&b'"') {
            bytes.push(b'"');
            at += 2;
        } else {
            let len = if matches!(byte, 0x81..=0x9F | 0xE0..=0xEF) {
                2
            } else {
                1
            };
            bytes.extend_from_slice(&raw[at..(at + len).min(raw.len())]);
            at += len;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int_bytes(value: i32) -> Vec<u8> {
        let mut bytes = vec![b'$', 0xFF];
        bytes.extend_from_slice(&value.to_le_bytes());
        bytes
    }

    fn sjis(text: &str) -> Vec<u8> {
        SHIFT_JIS.encode(text).0.into_owned()
    }

    const PAUSE: &[u8] = b"#\x00\x03\x11\x00\x00\x00\x00";

    /// `farcall_with(9600, 0, a koe, a 9)`.
    fn voice_call(koe: i32) -> Vec<u8> {
        let mut code = b"#\x00\x01\x12\x00\x02\x00\x00(".to_vec();
        code.extend(int_bytes(9600));
        code.extend(int_bytes(0));
        code.extend(b"a\x00");
        code.extend(int_bytes(koe));
        code.extend(b"a\x00");
        code.extend(int_bytes(9));
        code.push(b')');
        code
    }

    #[test]
    fn reads_voiced_lines_with_speakers_and_calls() {
        let mut code = voice_call(700_000_200);
        code.extend(b"@\x01\x00");
        code.extend(sjis("【秋生】\"It's \\\"you\\\", \""));
        // farcall(9820, 42): prints a name.
        code.extend(b"#\x00\x01\x0c\x00\x02\x00\x01(");
        code.extend(int_bytes(9820));
        code.extend(int_bytes(42));
        code.push(b')');
        code.extend(b"\".\"");
        code.extend(PAUSE);
        code.extend(b"@\x02\x00\"Narration.\"");
        code.extend(PAUSE);
        code.extend(b"#\x00\x02\x01\x00\x01\x00\x00{\n\x01\x00\"Go home\"\n\x02\x00}");
        let scene = Scene {
            number: 7000,
            bytecode: code,
        };
        let items = scene.items().unwrap();
        assert_eq!(
            items,
            [
                Item::Line(Line {
                    koe: Some(700_000_200),
                    speaker: Some("秋生".to_owned()),
                    segments: vec![
                        Segment::Text("It's \"you\", ".to_owned()),
                        Segment::Call {
                            scene: 9820,
                            entry: 42,
                            args: vec![]
                        },
                        Segment::Text(".".to_owned()),
                    ],
                }),
                Item::Line(Line {
                    koe: None,
                    speaker: None,
                    segments: vec![Segment::Text("Narration.".to_owned())],
                }),
                Item::Choice(Choice {
                    options: vec!["Go home".to_owned()]
                }),
            ]
        );
    }

    #[test]
    fn reads_title_calls_in_code_order() {
        let mut code = b"#\x01\x04\x00\x00\x01\x00\x00(\"First title\")".to_vec();
        code.extend(b"@\x01\x00\"Narration.\"");
        code.extend(PAUSE);
        code.extend(b"#\x01\x04\x00\x00\x01\x00\x00(");
        code.extend(b"\"Cap\xEDtulo\")");
        let scene = Scene {
            number: 1000,
            bytecode: code,
        };
        assert_eq!(scene.titles().unwrap(), ["First title", "Capítulo"]);
    }

    #[test]
    fn stand_in_characters_become_the_letters_they_stand_for() {
        let characters = BTreeMap::from([('｢', 'é'), ('ｨ', '¿')]);
        let mut line = Item::Line(Line {
            koe: None,
            speaker: Some("｢".to_owned()),
            segments: vec![
                Segment::Text("ｨQu｢ ".to_owned()),
                Segment::Call {
                    scene: 9820,
                    entry: 3,
                    args: vec![Arg::Str("t｢".to_owned())],
                },
            ],
        });
        line.replace_characters(&characters);
        assert_eq!(
            line,
            Item::Line(Line {
                koe: None,
                speaker: Some("｢".to_owned()),
                segments: vec![
                    Segment::Text("¿Qué ".to_owned()),
                    Segment::Call {
                        scene: 9820,
                        entry: 3,
                        args: vec![Arg::Str("té".to_owned())],
                    },
                ],
            })
        );
        let mut choice = Item::Choice(Choice {
            options: vec!["Caf｢".to_owned()],
        });
        choice.replace_characters(&characters);
        assert_eq!(
            choice,
            Item::Choice(Choice {
                options: vec!["Café".to_owned()]
            })
        );
    }

    /// `intA[n]`, as an assignment target or a value.
    fn int_var(index: i32) -> Vec<u8> {
        let mut code = b"$\x00[".to_vec();
        code.extend(int_bytes(index));
        code.push(b']');
        code
    }

    #[test]
    fn a_line_goes_on_across_a_font_size_and_ends_at_a_hidden_window() {
        let mut code = voice_call(342_500_440);
        code.extend(sjis("【杏】"));
        // intA[1000] = 23
        code.extend(int_var(1000));
        code.extend(b"\\\x1e");
        code.extend(int_bytes(23));
        // goto_unless(intA[1000]) @size, skipping intA[1001] += 1
        code.extend(b"#\x00\x01\x02\x00\x00\x00\x00(");
        code.extend(int_var(1000));
        code.push(b')');
        let target_at = code.len();
        code.extend([0; 4]);
        code.extend(int_var(1001));
        code.extend(b"\\\x14");
        code.extend(int_bytes(1));
        let size = u32::try_from(code.len()).unwrap();
        code[target_at..target_at + 4].copy_from_slice(&size.to_le_bytes());
        // @size: FontSize(intA[1001]) "(Small.)" FontSize() " Normal."
        code.extend(b"#\x00\x03\x65\x00\x01\x00\x00(");
        code.extend(int_var(1001));
        code.push(b')');
        code.extend(b"\"(Small.)\"");
        code.extend(b"#\x00\x03\x65\x00\x00\x00\x01");
        code.extend(b"\" Normal.\"");
        code.extend(PAUSE);
        code.extend(b"\"Shown.\"");
        // msgHide
        code.extend(b"#\x00\x03\x97\x00\x00\x00\x00");
        code.extend(b"\"Next page.\"");
        code.extend(PAUSE);
        let scene = Scene {
            number: 3425,
            bytecode: code,
        };
        let text = |text: &str| Line {
            koe: None,
            speaker: None,
            segments: vec![Segment::Text(text.to_owned())],
        };
        assert_eq!(
            scene.items().unwrap(),
            [
                Item::Line(Line {
                    koe: Some(342_500_440),
                    speaker: Some("杏".to_owned()),
                    segments: vec![
                        Segment::FontSize { sized: true },
                        Segment::Text("(Small.)".to_owned()),
                        Segment::FontSize { sized: false },
                        Segment::Text(" Normal.".to_owned()),
                    ],
                }),
                Item::Line(text("Shown.")),
                Item::Line(text("Next page.")),
            ]
        );
    }
}
