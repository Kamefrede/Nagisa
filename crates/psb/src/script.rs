//! The `.psb` container and its bytecode.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::sjis::{SjisString, StringError};

const MAGIC: [u8; 4] = [0x04, 0x18, 0x01, 0x00];
const ENTRY_TABLE: usize = 0x10;
const TIMESTAMP: usize = 0x410;
const CODE_START: usize = 0x418;

/// Number of entry points in the header.
pub const ENTRY_POINTS: usize = 256;

const PUSH: u8 = 0xF0;
const MESSAGE: u8 = 0xF1;
/// The byte after a continuation's ID: a jump target, which does nothing should it run.
const CONTINUATION: u8 = 0xA4;
const GOTO: u8 = 0x0D;
const BRANCH: u8 = 0xA3;

const INT: u8 = 1;
const STR: u8 = 2;
const REFS: std::ops::RangeInclusive<u8> = 3..=5;

const INT_LEN: usize = 8;
const REF_LEN: usize = 4;
const MESSAGE_LEN: usize = 7;
const CONTINUATION_LEN: usize = MESSAGE_LEN + 1;
/// Token header, type byte, `u16` string length and NUL terminator.
const STR_OVERHEAD: usize = 7;

/// A symbolic code offset: the position of an [`Instruction::Label`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Label(u32);

/// One decoded instruction.
///
/// Literals are `F0 <u16 len> <type> <data>` tokens, message markers are `F1 <u16 len> <data>`,
/// and every other byte is a one-byte opcode of the stack machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Instruction {
    /// Marks where the next instruction starts. Encodes to nothing.
    Label(Label),
    /// Pushes an `i32` (literal type 1).
    Int(i32),
    /// Pushes a string (literal type 2).
    Str(SjisString),
    /// Pushes a variable reference of type 3, 4 or 5. Type 3 refers to integer variables and
    /// type 4 to string variables. Type 5 is unclear.
    Ref(u8),
    /// Marks a message or choice with its ID (`F1`).
    Message(u32),
    /// Marks a message with its ID and one byte more, `A4` (`F1 00 05 <id> A4`). The engine
    /// reads the ID and skips the rest, so it shows as a message. The patcher marks the boxes it
    /// splits off a long message this way, for the payload to recognise (`payload/split.c`).
    Continuation(u32),
    /// Pushes a label's code offset and jumps to it (`0D`).
    Goto(Label),
    /// Pushes a label's code offset and jumps to it when the compare before it holds (`A3`).
    Branch(Label),
    /// Any other opcode.
    Op(u8),
}

/// A parsed script that writes back byte for byte.
///
/// Layout, big-endian: magic `04 18 01 00`, a hash, the read-flag bit base, the message count,
/// 256 `u32` entry points, an 8-byte timestamp, then code from 0x418 to the end of the file. Entry
/// points and jump operands are offsets from the code start. An entry point of 0 is either unused
/// or the start of the code: entry point 0 is always 0, and the engine starts there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// Unchanged by the original edits, so not a checksum.
    pub hash: u32,
    /// First bit of this script's range in the global read-flag table.
    pub read_flag_base: u32,
    /// Message IDs this script uses: usually the largest `F1` ID plus one.
    pub message_count: u32,
    /// `None` encodes as 0.
    pub entry_points: [Option<Label>; ENTRY_POINTS],
    /// A FILETIME from 2014.
    pub timestamp: [u8; 8],
    pub instructions: Vec<Instruction>,
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("script is {len} bytes, shorter than its 0x418-byte header")]
    TooShort { len: usize },
    #[error("missing .psb magic")]
    BadMagic,
    #[error("token at code offset {offset:#x} runs past the end of the script")]
    Truncated { offset: usize },
    #[error("token at code offset {offset:#x} has an unexpected shape")]
    Malformed { offset: usize },
    #[error("string at code offset {offset:#x}: {source}")]
    Str { offset: usize, source: StringError },
    #[error("jump at code offset {offset:#x} does not follow a non-negative integer literal")]
    JumpWithoutTarget { offset: usize },
    #[error("code offset {target:#x} is not the start of an instruction")]
    TargetNotInstruction { target: usize },
}

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("{0:?} is placed more than once")]
    DuplicateLabel(Label),
    #[error("{0:?} is used but never placed")]
    UndefinedLabel(Label),
    #[error("opcode {0:#04x} needs its own instruction variant")]
    ReservedOpcode(u8),
    #[error("variable reference type {0} is not 3, 4 or 5")]
    BadRef(u8),
    #[error("code is longer than an i32 code offset can address")]
    TooLarge,
}

/// An instruction as read, with jump targets still raw code offsets.
enum Decoded {
    Plain(Instruction),
    Goto(usize),
    Branch(usize),
}

impl Script {
    /// Parses a script, giving every entry point and jump target a label.
    ///
    /// Labels are numbered in code order, so parsing a relocated script yields the same labels.
    ///
    /// # Errors
    ///
    /// Fails when the header is short, a token is truncated or malformed, a jump lacks its target
    /// literal, or an entry point or jump lands inside an instruction.
    pub fn parse(bytes: &[u8]) -> Result<Self, ParseError> {
        if bytes.len() < CODE_START {
            return Err(ParseError::TooShort { len: bytes.len() });
        }
        if !bytes.starts_with(&MAGIC) {
            return Err(ParseError::BadMagic);
        }
        let entry_offsets: Vec<usize> = (0..ENTRY_POINTS)
            .map(|index| read_u32(bytes, ENTRY_TABLE + 4 * index) as usize)
            .collect();
        let decoded = decode(&bytes[CODE_START..])?;

        let jump_targets = decoded
            .iter()
            .filter_map(|(_, instruction)| match instruction {
                Decoded::Goto(target) | Decoded::Branch(target) => Some(*target),
                Decoded::Plain(_) => None,
            });
        let targets: BTreeSet<usize> = entry_offsets
            .iter()
            .copied()
            .filter(|&offset| offset != 0)
            .chain(jump_targets)
            .collect();
        let starts: HashSet<usize> = decoded.iter().map(|(offset, _)| *offset).collect();
        if let Some(&target) = targets.iter().find(|target| !starts.contains(target)) {
            return Err(ParseError::TargetNotInstruction { target });
        }
        let labels: HashMap<usize, Label> = targets.into_iter().zip((0..).map(Label)).collect();

        let mut instructions = Vec::with_capacity(decoded.len() + labels.len());
        for (offset, instruction) in decoded {
            if let Some(&label) = labels.get(&offset) {
                instructions.push(Instruction::Label(label));
            }
            instructions.push(match instruction {
                Decoded::Plain(instruction) => instruction,
                Decoded::Goto(target) => Instruction::Goto(labels[&target]),
                Decoded::Branch(target) => Instruction::Branch(labels[&target]),
            });
        }

        let mut entry_points = [None; ENTRY_POINTS];
        for (entry, offset) in entry_points.iter_mut().zip(entry_offsets) {
            if offset != 0 {
                *entry = Some(labels[&offset]);
            }
        }
        let mut timestamp = [0; 8];
        timestamp.copy_from_slice(&bytes[TIMESTAMP..CODE_START]);
        Ok(Self {
            hash: read_u32(bytes, 4),
            read_flag_base: read_u32(bytes, 8),
            message_count: read_u32(bytes, 0xC),
            entry_points,
            timestamp,
            instructions,
        })
    }

    /// Serialises the script, recomputing every entry point and jump offset from its label.
    ///
    /// # Errors
    ///
    /// Fails when a label is placed twice or used without being placed, an [`Instruction::Op`]
    /// holds an opcode with its own variant, an [`Instruction::Ref`] has a type other than 3 to 5,
    /// or the code outgrows `i32` offsets.
    pub fn to_bytes(&self) -> Result<Vec<u8>, EncodeError> {
        let (labels, code_len) = self.label_offsets()?;
        let resolve = |label: Label| {
            labels
                .get(&label)
                .copied()
                .ok_or(EncodeError::UndefinedLabel(label))
        };

        let mut bytes = Vec::with_capacity(CODE_START + code_len);
        bytes.extend_from_slice(&MAGIC);
        for word in [self.hash, self.read_flag_base, self.message_count] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        for entry in self.entry_points {
            let offset = entry.map(resolve).transpose()?.unwrap_or(0);
            bytes.extend_from_slice(&offset.to_be_bytes());
        }
        bytes.extend_from_slice(&self.timestamp);
        for instruction in &self.instructions {
            match instruction {
                Instruction::Label(_) => {}
                Instruction::Int(value) => push_int(&mut bytes, *value),
                Instruction::Str(string) => push_str(&mut bytes, string),
                Instruction::Ref(kind) => {
                    if !REFS.contains(kind) {
                        return Err(EncodeError::BadRef(*kind));
                    }
                    bytes.extend_from_slice(&[PUSH, 0, 1, *kind]);
                }
                Instruction::Message(id) => {
                    bytes.extend_from_slice(&[MESSAGE, 0, 4]);
                    bytes.extend_from_slice(&id.to_be_bytes());
                }
                Instruction::Continuation(id) => {
                    bytes.extend_from_slice(&[MESSAGE, 0, 5]);
                    bytes.extend_from_slice(&id.to_be_bytes());
                    bytes.push(CONTINUATION);
                }
                Instruction::Goto(label) => {
                    push_int(&mut bytes, offset_operand(resolve(*label)?));
                    bytes.push(GOTO);
                }
                Instruction::Branch(label) => {
                    push_int(&mut bytes, offset_operand(resolve(*label)?));
                    bytes.push(BRANCH);
                }
                Instruction::Op(opcode) => {
                    if [PUSH, MESSAGE, GOTO, BRANCH].contains(opcode) {
                        return Err(EncodeError::ReservedOpcode(*opcode));
                    }
                    bytes.push(*opcode);
                }
            }
        }
        Ok(bytes)
    }

    /// A label no instruction or entry point uses yet.
    #[must_use]
    pub fn new_label(&self) -> Label {
        let used = self
            .instructions
            .iter()
            .filter_map(|instruction| match instruction {
                Instruction::Label(label)
                | Instruction::Goto(label)
                | Instruction::Branch(label) => Some(*label),
                _ => None,
            });
        let highest = used
            .chain(self.entry_points.iter().flatten().copied())
            .max();
        Label(highest.map_or(0, |Label(number)| number + 1))
    }

    /// The code offset of every placed label, and the code length.
    fn label_offsets(&self) -> Result<(HashMap<Label, u32>, usize), EncodeError> {
        let mut labels = HashMap::new();
        let mut offset = 0;
        for instruction in &self.instructions {
            if let Instruction::Label(label) = instruction {
                let at = i32::try_from(offset).map_err(|_| EncodeError::TooLarge)?;
                let at = u32::try_from(at).expect("i32 offsets are non-negative");
                if labels.insert(*label, at).is_some() {
                    return Err(EncodeError::DuplicateLabel(*label));
                }
            }
            offset += encoded_len(instruction);
        }
        Ok((labels, offset))
    }
}

fn encoded_len(instruction: &Instruction) -> usize {
    match instruction {
        Instruction::Label(_) => 0,
        Instruction::Int(_) => INT_LEN,
        Instruction::Str(string) => STR_OVERHEAD + string.as_bytes().len(),
        Instruction::Ref(_) => REF_LEN,
        Instruction::Message(_) => MESSAGE_LEN,
        Instruction::Continuation(_) => CONTINUATION_LEN,
        Instruction::Goto(_) | Instruction::Branch(_) => INT_LEN + 1,
        Instruction::Op(_) => 1,
    }
}

/// Label offsets were checked against `i32` when they were laid out.
fn offset_operand(offset: u32) -> i32 {
    i32::try_from(offset).expect("label offsets fit an i32")
}

fn push_int(bytes: &mut Vec<u8>, value: i32) {
    bytes.extend_from_slice(&[PUSH, 0, 5, INT]);
    bytes.extend_from_slice(&value.to_be_bytes());
}

fn push_str(bytes: &mut Vec<u8>, string: &SjisString) {
    let text = string.as_bytes();
    let token_len = u16::try_from(text.len() + 4).expect("SjisString bounds its length");
    let text_len = token_len - 4;
    bytes.push(PUSH);
    bytes.extend_from_slice(&token_len.to_be_bytes());
    bytes.push(STR);
    bytes.extend_from_slice(&text_len.to_be_bytes());
    bytes.extend_from_slice(text);
    bytes.push(0);
}

/// Decodes the code into instructions keyed by code offset, fusing each jump with the literal
/// that pushes its target.
fn decode(code: &[u8]) -> Result<Vec<(usize, Decoded)>, ParseError> {
    let mut decoded: Vec<(usize, Decoded)> = Vec::new();
    let mut offset = 0;
    while offset < code.len() {
        let (instruction, len) = token(code, offset)?;
        if let Instruction::Op(opcode @ (GOTO | BRANCH)) = instruction {
            let Some((at, Decoded::Plain(Instruction::Int(target)))) = decoded.pop() else {
                return Err(ParseError::JumpWithoutTarget { offset });
            };
            let target =
                usize::try_from(target).map_err(|_| ParseError::JumpWithoutTarget { offset })?;
            let jump = if opcode == GOTO {
                Decoded::Goto(target)
            } else {
                Decoded::Branch(target)
            };
            decoded.push((at, jump));
        } else {
            decoded.push((offset, Decoded::Plain(instruction)));
        }
        offset += len;
    }
    Ok(decoded)
}

/// Decodes the token at `offset`, returning it and its length in bytes.
fn token(code: &[u8], offset: usize) -> Result<(Instruction, usize), ParseError> {
    let opcode = code[offset];
    if !matches!(opcode, PUSH | MESSAGE) {
        return Ok((Instruction::Op(opcode), 1));
    }
    let truncated = || ParseError::Truncated { offset };
    let malformed = || ParseError::Malformed { offset };
    let payload_len = code.get(offset + 1..offset + 3).ok_or_else(truncated)?;
    let payload_len = usize::from(u16::from_be_bytes([payload_len[0], payload_len[1]]));
    let len = 3 + payload_len;
    let payload = code.get(offset + 3..offset + len).ok_or_else(truncated)?;

    if opcode == MESSAGE {
        let instruction = match *payload {
            [a, b, c, d] => Instruction::Message(u32::from_be_bytes([a, b, c, d])),
            [a, b, c, d, CONTINUATION] => {
                Instruction::Continuation(u32::from_be_bytes([a, b, c, d]))
            }
            _ => return Err(malformed()),
        };
        return Ok((instruction, len));
    }
    let (&kind, data) = payload.split_first().ok_or_else(malformed)?;
    let instruction = match kind {
        INT => {
            let value: [u8; 4] = data.try_into().map_err(|_| malformed())?;
            Instruction::Int(i32::from_be_bytes(value))
        }
        STR => {
            let [high, low, text @ .., 0] = data else {
                return Err(malformed());
            };
            if usize::from(u16::from_be_bytes([*high, *low])) != text.len() {
                return Err(malformed());
            }
            let string = SjisString::from_bytes(text.to_vec())
                .map_err(|source| ParseError::Str { offset, source })?;
            Instruction::Str(string)
        }
        kind if REFS.contains(&kind) && data.is_empty() => Instruction::Ref(kind),
        _ => return Err(malformed()),
    };
    Ok((instruction, len))
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(
        bytes[at..at + 4]
            .try_into()
            .expect("callers read inside the header"),
    )
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const ENTRY: u8 = 0xA4;

    fn int(value: i32) -> Vec<u8> {
        let mut bytes = vec![PUSH, 0, 5, INT];
        bytes.extend_from_slice(&value.to_be_bytes());
        bytes
    }

    fn string(text: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_str(&mut bytes, &SjisString::from_bytes(text.to_vec()).unwrap());
        bytes
    }

    /// A script with entry point 1 at code offset 1, a branch to it and a goto past a message.
    pub fn sample() -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        for word in [0xDEAD_BEEF_u32, 0x80, 2] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        let mut entries = [0u32; ENTRY_POINTS];
        entries[1] = 1;
        for entry in entries {
            bytes.extend_from_slice(&entry.to_be_bytes());
        }
        bytes.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);

        let before_goto = [
            vec![ENTRY, ENTRY],
            vec![PUSH, 0, 1, 3],
            int(1),
            vec![BRANCH],
            vec![MESSAGE, 0, 4, 0, 0, 0, 1],
            string(b"Hi"),
            string(b""),
            int(1),
            int(1),
            vec![0x10],
        ]
        .concat();
        let after_goto = before_goto.len() + INT_LEN + 1;
        let code = [
            before_goto,
            int(i32::try_from(after_goto).unwrap()),
            vec![GOTO, ENTRY, 0x09],
        ]
        .concat();
        bytes.extend_from_slice(&code);
        bytes
    }

    #[test]
    fn round_trips() {
        let bytes = sample();
        let script = Script::parse(&bytes).unwrap();
        assert_eq!(script.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn labels_every_target_in_code_order() {
        let script = Script::parse(&sample()).unwrap();
        assert_eq!(script.entry_points[0], None);
        assert_eq!(script.entry_points[1], Some(Label(0)));
        assert_eq!(
            &script.instructions[..6],
            [
                Instruction::Op(ENTRY),
                Instruction::Label(Label(0)),
                Instruction::Op(ENTRY),
                Instruction::Ref(3),
                Instruction::Branch(Label(0)),
                Instruction::Message(1),
            ]
        );
        assert_eq!(script.instructions[11], Instruction::Goto(Label(1)));
        assert_eq!(script.instructions[12], Instruction::Label(Label(1)));
        assert_eq!(script.new_label(), Label(2));
    }

    #[test]
    fn relocates_jumps_and_entry_points() {
        let mut script = Script::parse(&sample()).unwrap();
        script
            .instructions
            .splice(0..0, vec![Instruction::Op(0x38); 5]);
        script.instructions[11] = Instruction::Str(SjisString::encode("Hello there").unwrap());
        let bytes = script.to_bytes().unwrap();

        assert_eq!(Script::parse(&bytes).unwrap(), script);
        let entry = read_u32(&bytes, ENTRY_TABLE + 4) as usize;
        assert_eq!(entry, 6);
        assert_eq!(bytes[CODE_START + entry], ENTRY);
        let goto_operand = bytes.len() - 2 - 5;
        let goto_target = read_u32(&bytes, goto_operand) as usize;
        assert_eq!(bytes[CODE_START + goto_target..], [ENTRY, 0x09]);
    }

    #[test]
    fn rejects_jumps_into_instructions() {
        let mut bytes = sample();
        bytes[ENTRY_TABLE + 4..ENTRY_TABLE + 8].copy_from_slice(&3u32.to_be_bytes());
        assert!(matches!(
            Script::parse(&bytes),
            Err(ParseError::TargetNotInstruction { target: 3 })
        ));
    }

    #[test]
    fn rejects_a_jump_without_its_literal() {
        let mut bytes = sample();
        bytes.push(GOTO);
        assert!(matches!(
            Script::parse(&bytes),
            Err(ParseError::JumpWithoutTarget { .. })
        ));
    }

    #[test]
    fn rejects_undefined_labels_and_reserved_opcodes() {
        let mut script = Script::parse(&sample()).unwrap();
        script.instructions.push(Instruction::Goto(Label(9)));
        assert!(matches!(
            script.to_bytes(),
            Err(EncodeError::UndefinedLabel(Label(9)))
        ));
        script.instructions.pop();
        script.instructions.push(Instruction::Op(GOTO));
        assert!(matches!(
            script.to_bytes(),
            Err(EncodeError::ReservedOpcode(GOTO))
        ));
    }
}
