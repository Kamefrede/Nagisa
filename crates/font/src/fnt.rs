use crate::Error;

const HEADER_LEN: usize = 16;
const PADDING_OFFSET: usize = 8;

/// A `.fnt` bitmap font.
///
/// | Offset | Field |
/// |---|---|
/// | 0x00 | u16 cell width, u16 cell height, u32 glyph count |
/// | 0x08 | 8 zero bytes |
/// | 0x10 | count × u16 Shift-JIS code, sorted. Single-byte codes are stored as is. |
/// | then | count × fill cell |
/// | then | count × shadow cell |
///
/// A cell is `width × height` pixels at 4 bpp, rows top to bottom, the high nibble the left
/// pixel. Ink is left-aligned: column 0 is where [`crate::Metrics::left`] places it. The shadow
/// is the fill blurred and moved about 1.5 px right and 0.5 px down, on the same origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fnt {
    width: u16,
    height: u16,
    codes: Vec<u16>,
    fill: Vec<u8>,
    shadow: Vec<u8>,
}

/// One cell, one byte per pixel with values 0..=15, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub fill: Vec<u8>,
    pub shadow: Vec<u8>,
}

impl Fnt {
    /// Parses a `.fnt` file.
    ///
    /// # Errors
    ///
    /// Fails on a wrong length, non-zero padding, a cell that is not a whole number of bytes, or
    /// an unsorted code table.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let header = bytes.get(..HEADER_LEN).ok_or(Error::Length {
            expected: HEADER_LEN,
            actual: bytes.len(),
        })?;
        let width = u16::from_le_bytes([header[0], header[1]]);
        let height = u16::from_le_bytes([header[2], header[3]]);
        let count = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let padding = u64::from_le_bytes(header[PADDING_OFFSET..].try_into().unwrap_or_default());
        if padding != 0 {
            return Err(Error::Padding {
                offset: PADDING_OFFSET,
                value: padding,
            });
        }
        let cell_len = cell_len(width, height)?;
        let layer_len = count * cell_len;
        let codes_end = HEADER_LEN + count * 2;
        let expected = codes_end + 2 * layer_len;
        if bytes.len() != expected {
            return Err(Error::Length {
                expected,
                actual: bytes.len(),
            });
        }
        let codes: Vec<u16> = bytes[HEADER_LEN..codes_end]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        if let Some(index) = codes.windows(2).position(|pair| pair[0] >= pair[1]) {
            return Err(Error::Unsorted(index + 1));
        }
        Ok(Self {
            width,
            height,
            codes,
            fill: bytes[codes_end..codes_end + layer_len].to_vec(),
            shadow: bytes[codes_end + layer_len..].to_vec(),
        })
    }

    /// Serialises the font.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let count = u32::try_from(self.codes.len()).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(
            HEADER_LEN + self.codes.len() * 2 + self.fill.len() + self.shadow.len(),
        );
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&[0; HEADER_LEN - PADDING_OFFSET]);
        for code in &self.codes {
            out.extend_from_slice(&code.to_le_bytes());
        }
        out.extend_from_slice(&self.fill);
        out.extend_from_slice(&self.shadow);
        out
    }

    /// Cell width and height in pixels.
    #[must_use]
    pub const fn cell(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// The codes the font has glyphs for, ascending.
    #[must_use]
    pub fn codes(&self) -> &[u16] {
        &self.codes
    }

    /// The glyph for a code, unpacked to one byte per pixel.
    #[must_use]
    pub fn glyph(&self, code: u16) -> Option<Glyph> {
        let range = self.cell_range(code).ok()?;
        Some(Glyph {
            fill: unpack(&self.fill[range.clone()]),
            shadow: unpack(&self.shadow[range]),
        })
    }

    /// Replaces the glyph of a code the font already has.
    ///
    /// # Errors
    ///
    /// Fails when the font has no glyph for the code, a layer is not one cell, or a pixel is
    /// above 15.
    pub fn set_glyph(&mut self, code: u16, glyph: &Glyph) -> Result<(), Error> {
        let range = self.cell_range(code)?;
        let fill = pack(&glyph.fill, range.len())?;
        let shadow = pack(&glyph.shadow, range.len())?;
        self.fill[range.clone()].copy_from_slice(&fill);
        self.shadow[range].copy_from_slice(&shadow);
        Ok(())
    }

    fn cell_range(&self, code: u16) -> Result<std::ops::Range<usize>, Error> {
        let index = self
            .codes
            .binary_search(&code)
            .map_err(|_| Error::NoGlyph(code))?;
        let cell_len = usize::from(self.width) * usize::from(self.height) / 2;
        Ok(index * cell_len..(index + 1) * cell_len)
    }
}

fn cell_len(width: u16, height: u16) -> Result<usize, Error> {
    let pixels = usize::from(width) * usize::from(height);
    if pixels % 2 != 0 {
        return Err(Error::OddCell { width, height });
    }
    Ok(pixels / 2)
}

fn unpack(packed: &[u8]) -> Vec<u8> {
    packed
        .iter()
        .flat_map(|&byte| [byte >> 4, byte & 0x0F])
        .collect()
}

fn pack(pixels: &[u8], cell_len: usize) -> Result<Vec<u8>, Error> {
    if pixels.len() != cell_len * 2 {
        return Err(Error::GlyphSize {
            expected: cell_len * 2,
            actual: pixels.len(),
        });
    }
    if let Some(&value) = pixels.iter().find(|&&value| value > 0x0F) {
        return Err(Error::Pixel(value));
    }
    Ok(pixels
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[left, right]| left << 4 | right)
        .collect())
}
