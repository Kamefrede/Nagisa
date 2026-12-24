//! The English ending of the CLANNAD Vita patch: the staff-roll sheets and title cards drawn
//! from the credits list, and the frames of the rebuilt ending movie `ed00.mp4`.
//!
//! [`render_credits`] draws the 12 sheets and 5 cards in the Vita's `imgcg`. [`Movie`] draws
//! each frame of the movie from Steam's CGs and lyrics and those credits, for the `native` crate
//! to encode. `docs/technical.md#the-ending` explains the timeline and layout.

mod credits;
mod movie;
mod roll;
mod text;

use std::path::PathBuf;

pub use images::Rgba;
pub use movie::{FRAME_COUNT, FRAME_DURATION, FRAME_SIZE, Movie};
pub use roll::{CARDS, CreditImage, Credits, render as render_credits};

/// The archive holding the staff-roll images.
pub const IMGCG: &str = "imgcg";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("credits.txt line {line}: {reason}")]
    Credits { line: usize, reason: &'static str },
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error("credits.txt has no roll {0}")]
    UnknownRoll(String),
    #[error("the bundled font doesn't load")]
    Font,
    #[error("{archive}: {source}")]
    Archive {
        archive: &'static str,
        #[source]
        source: tblpak::Error,
    },
    #[error("imgcg {id:07x}: {source}")]
    Image {
        id: u32,
        #[source]
        source: pt2::Error,
    },
    #[error("imgcg {id:07x}: {reason}")]
    Layout { id: u32, reason: &'static str },
    #[error("the credits don't fit the staff-roll sheets at any line pitch")]
    TooLong,
    #[error("{text}: the font has no {ch:?}")]
    MissingGlyph { text: String, ch: char },
    #[error("credits: {text:?} runs past the edge of the image {roll}. Shorten it")]
    Overflow { roll: &'static str, text: String },
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{name}.g00: {source}")]
    G00 {
        name: &'static str,
        #[source]
        source: g00::Error,
    },
}
