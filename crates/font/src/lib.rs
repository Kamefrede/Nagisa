//! Prototype engine `.fnt`/`.pro` bitmap fonts, as the CLANNAD Vita release ships them.
//!
//! The game ships four 32 px fonts that the player picks between in the config menu: `gothp32`
//! (Gothic), `mgothp32` (Maru Gothic), `minp32` (Mincho) and `mdnp32` (Modern). A font is a
//! [`Fnt`] bitmap file and a [`Pro`] metrics file. Both are little-endian.
//!
//! [`Fnt`] holds the cell size, a sorted table of Shift-JIS codes and two 4 bpp layers per code:
//! the white fill and a soft drop shadow. [`Pro`] holds a left bearing, a downward offset and an
//! advance for every code slot, so Latin text is proportional.
//!
//! [`charmap`] lists the codes English text renders through. [`Rasteriser`] draws those
//! characters from a TrueType font, and [`build`] writes them into a font pair.

pub mod charmap;
mod fnt;
mod pro;
mod raster;

pub use fnt::{Fnt, Glyph};
pub use pro::{Metrics, Pro, slot};
pub use raster::{BASELINE, Rasteriser, SHADOW_BLEED, SHADOW_STRETCH, Shadow};

/// Errors from reading, writing or rasterising a font.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the file is {actual} bytes, but its header needs {expected}")]
    Length { expected: usize, actual: usize },
    #[error("header bytes {offset:#x}.. are {value:#x}, expected 0")]
    Padding { offset: usize, value: u64 },
    #[error("a {width}×{height} cell does not pack into whole 4 bpp bytes")]
    OddCell { width: u16, height: u16 },
    #[error("the code table is not sorted at entry {0}")]
    Unsorted(usize),
    #[error("the font has no glyph for code {0:#06x}")]
    NoGlyph(u16),
    #[error("code {0:#06x} has no slot in the metrics table")]
    NoSlot(u16),
    #[error("a {actual}-pixel glyph does not fit a {expected}-pixel cell")]
    GlyphSize { expected: usize, actual: usize },
    #[error("pixel value {0} does not fit 4 bits")]
    Pixel(u8),
    #[error("the TrueType font is invalid")]
    Truetype,
    #[error("the TrueType font has no glyph for {0:?}")]
    Missing(char),
    #[error("{ch:?} is {width} px wide, wider than the {cell} px cell")]
    TooWide { ch: char, width: i32, cell: usize },
    #[error("{ch:?} starts on row {top}, above the cell, which no metric can move it into")]
    TooTall { ch: char, top: i32 },
    #[error("{ch:?} has metric {value}, beyond the byte the metrics table stores")]
    Metric { ch: char, value: i32 },
}

/// Draws every [`charmap`] character into a 32 px font pair, replacing those codes' glyphs and
/// metrics. Every other code keeps its original Japanese glyph.
///
/// # Errors
///
/// Fails when the TrueType font lacks a character, a character does not fit the cell, or the font
/// pair lacks one of the codes.
pub fn build(fnt: &mut Fnt, pro: &mut Pro, rasteriser: &Rasteriser) -> Result<(), Error> {
    for &(ch, code) in charmap::CHARS {
        let (glyph, metrics) = rasteriser.render(ch)?;
        fnt.set_glyph(code, &glyph)?;
        pro.set(code, metrics)?;
    }
    Ok(())
}
