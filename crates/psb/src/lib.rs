//! Prototype `.psb` scripts as the CLANNAD Vita release stores them.
//!
//! Decodes the big-endian stack bytecode into instructions with symbolic labels, re-encodes it
//! with every code offset recomputed, and reads and rewrites the text, speaker and voice of each
//! message. Strings are Shift-JIS (code page 932).

mod message;
mod script;
mod sjis;

pub use message::{EditError, Message};
pub use script::{ENTRY_POINTS, EncodeError, Instruction, Label, ParseError, Script};
pub use sjis::{SjisString, StringError};
