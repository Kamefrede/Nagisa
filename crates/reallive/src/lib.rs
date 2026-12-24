//! `RealLive` scenes as the Steam release of CLANNAD ships them.
//!
//! [`Seen`] reads the `Seen.txt` archive and decompresses its scenes. [`Scene::items`] walks a
//! scene's bytecode and returns its text lines and choices in code order, with each line's voice,
//! speaker tag and inline calls. [`Scene::titles`] returns its `title()` strings, which label
//! save slots, [`Scene::definitions`] the Dangopedia's entries and [`Scene::local_names`] the names
//! it gives to characters. [`names`] reads the speaker name table of `Gameexe.ini`, and
//! [`dangopedia`] the Dangopedia's entries from `dat/dangopedia.dbs`.
//!
//! The bytecode walker and the decompression key follow libreallive, part of rlvm, by Peter
//! Jolly (MIT licence).

mod bytecode;
mod dbs;
mod gameexe;
mod lz;
mod scene;
mod seen;

pub use dbs::{Entry, dangopedia};
pub use gameexe::names;
pub use scene::{Arg, Choice, Item, Line, Segment, replace_characters};
pub use seen::{Scene, Seen};

/// Errors from reading `Seen.txt`, walking a scene or reading `dangopedia.dbs`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Seen.txt is {len} bytes, shorter than its scene index")]
    NoIndex { len: usize },
    #[error("scene {scene} lies outside Seen.txt")]
    SceneOutOfBounds { scene: u16 },
    #[error("scene {scene} has a header for compiler {version}, not 10002")]
    UnsupportedCompiler { scene: u16, version: u32 },
    #[error("scene {scene} is corrupt: {what}")]
    Corrupt { scene: u16, what: &'static str },
    #[error("scene {scene}: unexpected byte {byte:#04x} at bytecode offset {offset:#x}")]
    Malformed { scene: u16, offset: usize, byte: u8 },
    #[error("scene {scene}: bytecode ends inside an element")]
    Truncated { scene: u16 },
    #[error("dangopedia.dbs is damaged: {0}")]
    Database(&'static str),
}
