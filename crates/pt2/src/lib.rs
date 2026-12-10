//! Prototype engine `.pt2` images, as the CLANNAD Vita release ships them.
//!
//! [`Image::decode`] reads every image of the game: the LZW pixel formats (0x80 RGBA, 0x81 8-bit
//! paletted, 0xA8 RGB, optionally delta-filtered) and the tiled LZSS formats (0x01 linear and
//! 0x02 PSP-swizzled, 8-bit paletted). [`Image::encode`] writes the LZW formats only. It
//! reproduces the original LZW images byte for byte, and writes tiled images as LZW 0x81 with the
//! same pixels.
//!
//! The header is little-endian:
//!
//! | Offset | Field |
//! |---|---|
//! | 0x00 | u8 2, u8 1, u8 0x28 with a palette block or 0x20 without, u8 4 with a palette or 0 |
//! | 0x04 | u16 texture width, height: the stored pixel grid |
//! | 0x08 | u8 tile columns, u8 tile rows, u8 pixel format, u8 filter (0 none, 2 vertical delta) |
//! | 0x0C | u32 [`Image::tag`], meaning unknown |
//! | 0x10 | u16 image width, height |
//! | 0x14 | u16 x, y, width, height: the opaque bounding box |
//! | 0x1C | u32 0 |
//! | 0x20 | with a palette: u32 0x408, u32 0, 256 × RGBA |
//!
//! An LZW image follows with a block header (u32 0x10, u32 absolute chunk table offset, u32 bytes
//! after this header, u16 width, height) and a chunk table (u16 table length, u16 chunk count,
//! u32 raw total, u32 compressed total, then u32 compressed and u32 raw size per chunk) before
//! the chunks. A tiled image follows with one block header per tile, then the tile streams.

mod lzw;
mod tiled;

const HEADER_LEN: usize = 0x20;
const PALETTE_BLOCK_LEN: usize = 8 + 0x400;
const BLOCK_HEADER_LEN: usize = 0x10;
const CHUNK_TABLE_HEADER_LEN: usize = 12;
const KIND_PLAIN: u8 = 0x20;
const KIND_PALETTE: u8 = 0x28;
const FLAGS_PALETTE: u8 = 4;
const FILTER_NONE: u8 = 0;
const FILTER_UP: u8 = 2;
const FORMAT_RGBA: u8 = 0x80;
const FORMAT_INDEXED: u8 = 0x81;
const FORMAT_RGB: u8 = 0xA8;
const FORMAT_TILED: u8 = 0x01;
const FORMAT_TILED_SWIZZLED: u8 = 0x02;

/// 256 RGBA entries.
pub type Palette = [[u8; 4]; 256];

/// Errors from decoding or encoding an image.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{what} at offset {offset:#x} runs past the end of the image")]
    Truncated { what: &'static str, offset: usize },
    #[error("header field {field} is {value:#x}, which this crate doesn't know")]
    UnsupportedHeader { field: &'static str, value: u32 },
    #[error("chunk {chunk}: code {code:#x} is past the next dictionary entry {next:#x}")]
    BadCode {
        chunk: usize,
        code: u16,
        next: usize,
    },
    #[error("chunk {chunk} decodes to {actual} bytes, but the table says {expected}")]
    ChunkSize {
        chunk: usize,
        expected: usize,
        actual: usize,
    },
    #[error("tile {tile}: {reason}")]
    Lzss { tile: usize, reason: &'static str },
    #[error("tiles cover {actual:?} pixels, but the texture is {expected:?}")]
    TileLayout {
        expected: (u16, u16),
        actual: (usize, usize),
    },
    #[error("an indexed image needs a palette")]
    MissingPalette,
    #[error("the pixel buffer is {actual} bytes, but {width}×{height} needs {expected}")]
    PixelCount {
        width: u16,
        height: u16,
        expected: usize,
        actual: usize,
    },
    #[error("the encoded image is too large for the format's 32-bit sizes")]
    TooLarge,
}

/// How the stored bytes relate to the pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    None,
    /// Each byte minus the byte one row up, restarting at every LZW chunk.
    Up,
}

/// A rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// Pixels of the texture grid, row-major, without padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pixels {
    /// Format 0x80.
    Rgba(Vec<u8>),
    /// Format 0xA8.
    Rgb(Vec<u8>),
    /// Format 0x81, indices into [`Image::palette`].
    Indexed(Vec<u8>),
}

impl Pixels {
    const fn bytes_per_pixel(&self) -> usize {
        match self {
            Self::Rgba(_) => 4,
            Self::Rgb(_) => 3,
            Self::Indexed(_) => 1,
        }
    }

    const fn format(&self) -> u8 {
        match self {
            Self::Rgba(_) => FORMAT_RGBA,
            Self::Rgb(_) => FORMAT_RGB,
            Self::Indexed(_) => FORMAT_INDEXED,
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Self::Rgba(bytes) | Self::Rgb(bytes) | Self::Indexed(bytes) => bytes,
        }
    }
}

/// A decoded image with every header field needed to write it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Texture width: the width of the stored pixel grid.
    pub width: u16,
    /// Texture height.
    pub height: u16,
    /// The image size the engine draws, within the texture.
    pub image_width: u16,
    pub image_height: u16,
    /// The opaque bounding box within the image.
    pub bounds: Rect,
    /// Header u32 at 0x0C. Its meaning is unknown. The v1.0 fan patch kept it when replacing
    /// pixels, and the engine accepted that.
    pub tag: u32,
    pub filter: Filter,
    /// The palette block. Images converted from 0x81 to RGBA or RGB by the v1.0 fan patch keep
    /// it unused, and the engine accepts that.
    pub palette: Option<Box<Palette>>,
    pub pixels: Pixels,
}

impl Image {
    /// Decodes an image.
    ///
    /// # Errors
    ///
    /// Fails on an unknown header value, truncated data or a corrupt stream.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let reader = Reader(bytes);
        expect("magic", reader.u16(0, "header")?.into(), 0x0102)?;
        let kind = reader.u8(2, "header")?;
        let flags = reader.u8(3, "header")?;
        let has_palette = match (kind, flags) {
            (KIND_PLAIN, 0) => false,
            (KIND_PALETTE, FLAGS_PALETTE) => true,
            _ => {
                return Err(Error::UnsupportedHeader {
                    field: "kind and flags",
                    value: u32::from(kind) << 8 | u32::from(flags),
                });
            }
        };
        let width = reader.u16(4, "header")?;
        let height = reader.u16(6, "header")?;
        let columns = reader.u8(8, "header")?;
        let rows = reader.u8(9, "header")?;
        let format = reader.u8(0x0A, "header")?;
        let filter = match reader.u8(0x0B, "header")? {
            FILTER_NONE => Filter::None,
            FILTER_UP => Filter::Up,
            other => {
                return Err(Error::UnsupportedHeader {
                    field: "filter",
                    value: other.into(),
                });
            }
        };
        expect("u32 at 0x1C", reader.u32(0x1C, "header")?, 0)?;
        let mut position = HEADER_LEN;
        let palette = if has_palette {
            expect(
                "palette block length",
                reader.u32(position, "palette")?,
                0x408,
            )?;
            expect("palette block u32", reader.u32(position + 4, "palette")?, 0)?;
            let entries = reader.slice(position + 8, 0x400, "palette")?;
            let mut palette = Box::new([[0; 4]; 256]);
            palette.copy_from_slice(entries.as_chunks::<4>().0);
            position += PALETTE_BLOCK_LEN;
            Some(palette)
        } else {
            None
        };

        let pixels = match format {
            FORMAT_RGBA | FORMAT_RGB | FORMAT_INDEXED => {
                expect("tile columns", columns.into(), 1)?;
                expect("tile rows", rows.into(), 1)?;
                let bytes_per_pixel = match format {
                    FORMAT_RGBA => 4,
                    FORMAT_RGB => 3,
                    _ => 1,
                };
                let raw = decode_lzw(&reader, position, width, height, bytes_per_pixel, filter)?;
                match format {
                    FORMAT_RGBA => Pixels::Rgba(raw),
                    FORMAT_RGB => Pixels::Rgb(raw),
                    _ => Pixels::Indexed(raw),
                }
            }
            FORMAT_TILED | FORMAT_TILED_SWIZZLED => {
                if palette.is_none() {
                    return Err(Error::MissingPalette);
                }
                expect(
                    "filter of a tiled image",
                    u32::from(filter == Filter::Up),
                    0,
                )?;
                let grid = (usize::from(columns), usize::from(rows));
                let swizzled = format == FORMAT_TILED_SWIZZLED;
                Pixels::Indexed(decode_tiles(
                    &reader, position, width, height, grid, swizzled,
                )?)
            }
            other => {
                return Err(Error::UnsupportedHeader {
                    field: "pixel format",
                    value: other.into(),
                });
            }
        };

        Ok(Self {
            width,
            height,
            image_width: reader.u16(0x10, "header")?,
            image_height: reader.u16(0x12, "header")?,
            bounds: Rect {
                x: reader.u16(0x14, "header")?,
                y: reader.u16(0x16, "header")?,
                width: reader.u16(0x18, "header")?,
                height: reader.u16(0x1A, "header")?,
            },
            tag: reader.u32(0x0C, "header")?,
            filter,
            palette,
            pixels,
        })
    }

    /// Encodes the image in its LZW pixel format.
    ///
    /// # Errors
    ///
    /// Fails when the pixel buffer doesn't match the texture size, an indexed image lacks a
    /// palette, or the result overflows the format's sizes.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let raw = self.pixels.bytes();
        let bytes_per_pixel = self.pixels.bytes_per_pixel();
        let stride = usize::from(self.width) * bytes_per_pixel;
        let expected = stride * usize::from(self.height);
        if raw.len() != expected {
            return Err(Error::PixelCount {
                width: self.width,
                height: self.height,
                expected,
                actual: raw.len(),
            });
        }
        if matches!(self.pixels, Pixels::Indexed(_)) && self.palette.is_none() {
            return Err(Error::MissingPalette);
        }

        let mut out = Vec::new();
        let (kind, flags) = if self.palette.is_some() {
            (KIND_PALETTE, FLAGS_PALETTE)
        } else {
            (KIND_PLAIN, 0)
        };
        out.extend_from_slice(&[2, 1, kind, flags]);
        for value in [self.width, self.height] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        let filter = match self.filter {
            Filter::None => FILTER_NONE,
            Filter::Up => FILTER_UP,
        };
        out.extend_from_slice(&[1, 1, self.pixels.format(), filter]);
        out.extend_from_slice(&self.tag.to_le_bytes());
        let bounds = self.bounds;
        for value in [
            self.image_width,
            self.image_height,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&0_u32.to_le_bytes());
        if let Some(palette) = &self.palette {
            out.extend_from_slice(&0x408_u32.to_le_bytes());
            out.extend_from_slice(&0_u32.to_le_bytes());
            out.extend(palette.iter().flatten());
        }

        let delta = (self.filter == Filter::Up).then_some(stride);
        let chunks = lzw::encode(raw, delta);
        let table_len = CHUNK_TABLE_HEADER_LEN + 8 * chunks.len();
        let compressed: usize = chunks.iter().map(|chunk| chunk.codes.len()).sum();
        let block_start = out.len();
        let size = |value: usize| u32::try_from(value).map_err(|_| Error::TooLarge);
        out.extend_from_slice(&size(BLOCK_HEADER_LEN)?.to_le_bytes());
        out.extend_from_slice(&size(block_start + BLOCK_HEADER_LEN)?.to_le_bytes());
        out.extend_from_slice(&size(table_len + compressed)?.to_le_bytes());
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        let table_len = u16::try_from(table_len).map_err(|_| Error::TooLarge)?;
        let chunk_count = u16::try_from(chunks.len()).map_err(|_| Error::TooLarge)?;
        out.extend_from_slice(&table_len.to_le_bytes());
        out.extend_from_slice(&chunk_count.to_le_bytes());
        out.extend_from_slice(&size(raw.len())?.to_le_bytes());
        out.extend_from_slice(&size(compressed)?.to_le_bytes());
        for chunk in &chunks {
            out.extend_from_slice(&size(chunk.codes.len())?.to_le_bytes());
            out.extend_from_slice(&size(chunk.raw_len)?.to_le_bytes());
        }
        for chunk in &chunks {
            out.extend_from_slice(&chunk.codes);
        }
        Ok(out)
    }

    /// The texture's pixels as RGBA. RGB pixels get an opaque alpha.
    #[must_use]
    pub fn to_rgba(&self) -> Vec<u8> {
        match &self.pixels {
            Pixels::Rgba(bytes) => bytes.clone(),
            Pixels::Rgb(bytes) => bytes
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|&[red, green, blue]| [red, green, blue, 0xFF])
                .collect(),
            Pixels::Indexed(indices) => {
                let palette = self.palette.as_deref().unwrap_or(&[[0; 4]; 256]);
                indices
                    .iter()
                    .flat_map(|&index| palette[usize::from(index)])
                    .collect()
            }
        }
    }
}

fn decode_lzw(
    reader: &Reader,
    position: usize,
    width: u16,
    height: u16,
    bytes_per_pixel: usize,
    filter: Filter,
) -> Result<Vec<u8>, Error> {
    expect("block tag", reader.u32(position, "block header")?, 0x10)?;
    let table = reader.u32(position + 4, "block header")? as usize;
    expect(
        "block width",
        reader.u16(position + 12, "block header")?.into(),
        width.into(),
    )?;
    expect(
        "block height",
        reader.u16(position + 14, "block header")?.into(),
        height.into(),
    )?;
    let table_len = usize::from(reader.u16(table, "chunk table")?);
    let chunk_count = usize::from(reader.u16(table + 2, "chunk table")?);
    let stride = usize::from(width) * bytes_per_pixel;
    let expected = stride * usize::from(height);
    expect(
        "raw total",
        reader.u32(table + 4, "chunk table")?,
        u32::try_from(expected).map_err(|_| Error::TooLarge)?,
    )?;
    let delta = (filter == Filter::Up).then_some(stride);

    let mut out = Vec::with_capacity(expected);
    let mut data = table + table_len;
    for chunk in 0..chunk_count {
        let entry = table + CHUNK_TABLE_HEADER_LEN + 8 * chunk;
        let compressed = reader.u32(entry, "chunk table")? as usize;
        let raw = reader.u32(entry + 4, "chunk table")? as usize;
        let codes = reader.slice(data, compressed, "chunk")?;
        let before = out.len();
        lzw::decode_chunk(codes, delta, &mut out, chunk)?;
        if out.len() - before != raw {
            return Err(Error::ChunkSize {
                chunk,
                expected: raw,
                actual: out.len() - before,
            });
        }
        data += compressed;
    }
    if out.len() != expected {
        return Err(Error::PixelCount {
            width,
            height,
            expected,
            actual: out.len(),
        });
    }
    Ok(out)
}

/// Decodes a grid of tiles into one 8bpp canvas the size of the texture.
fn decode_tiles(
    reader: &Reader,
    position: usize,
    width: u16,
    height: u16,
    (columns, rows): (usize, usize),
    swizzled: bool,
) -> Result<Vec<u8>, Error> {
    if columns == 0 || rows == 0 {
        return Err(Error::TileLayout {
            expected: (width, height),
            actual: (0, 0),
        });
    }
    let mut tiles = Vec::with_capacity(columns * rows);
    for tile in 0..columns * rows {
        let at = position + BLOCK_HEADER_LEN * tile;
        expect("tile tag", reader.u32(at, "tile header")?, 0x10)?;
        let offset = reader.u32(at + 4, "tile header")? as usize;
        let len = reader.u32(at + 8, "tile header")? as usize;
        let tile_width = usize::from(reader.u16(at + 12, "tile header")?);
        let tile_height = usize::from(reader.u16(at + 14, "tile header")?);
        let stream = reader.slice(offset, len, "tile")?;
        let mut pixels = tiled::decode(stream, tile_width * tile_height, tile)?;
        if swizzled {
            pixels = tiled::unswizzle(&pixels, tile_width, tile_height, tile)?;
        }
        tiles.push((tile_width, tile_height, pixels));
    }

    let canvas_width: usize = tiles[..columns].iter().map(|tile| tile.0).sum();
    let canvas_height: usize = tiles.iter().step_by(columns).map(|tile| tile.1).sum();
    if (canvas_width, canvas_height) != (usize::from(width), usize::from(height)) {
        return Err(Error::TileLayout {
            expected: (width, height),
            actual: (canvas_width, canvas_height),
        });
    }
    let mut canvas = vec![0; canvas_width * canvas_height];
    let mut y = 0;
    for row in tiles.chunks_exact(columns) {
        let mut x = 0;
        for (tile_width, tile_height, pixels) in row {
            if *tile_height != row[0].1
                || y + tile_height > canvas_height
                || x + tile_width > canvas_width
            {
                return Err(Error::TileLayout {
                    expected: (width, height),
                    actual: (x + tile_width, y + tile_height),
                });
            }
            for (line, source) in pixels.chunks_exact(*tile_width).enumerate() {
                let at = (y + line) * canvas_width + x;
                canvas[at..at + tile_width].copy_from_slice(source);
            }
            x += tile_width;
        }
        y += row[0].1;
    }
    Ok(canvas)
}

/// Bounds-checked little-endian reads.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn slice(&self, offset: usize, len: usize, what: &'static str) -> Result<&[u8], Error> {
        offset
            .checked_add(len)
            .and_then(|end| self.0.get(offset..end))
            .ok_or(Error::Truncated { what, offset })
    }

    fn u8(&self, offset: usize, what: &'static str) -> Result<u8, Error> {
        Ok(self.slice(offset, 1, what)?[0])
    }

    fn u16(&self, offset: usize, what: &'static str) -> Result<u16, Error> {
        let bytes = self.slice(offset, 2, what)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&self, offset: usize, what: &'static str) -> Result<u32, Error> {
        let bytes = self.slice(offset, 4, what)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

/// Checks a header field that has only one known value.
const fn expect(field: &'static str, value: u32, expected: u32) -> Result<(), Error> {
    if value == expected {
        Ok(())
    } else {
        Err(Error::UnsupportedHeader { field, value })
    }
}
