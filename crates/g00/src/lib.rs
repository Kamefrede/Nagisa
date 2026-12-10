//! `RealLive` `.g00` images, as the Steam release of CLANNAD ships them.
//!
//! [`G00::decode`] reads the three types to one straight-alpha RGBA canvas. Type 2 images are
//! sprite sheets: [`G00::regions`] keeps where each sprite sits on the canvas. The regions of
//! some sheets overlap, such as a button's states, so [`G00::decode_region`] reads one alone.
//!
//! Every file starts with u8 type, u16 width, u16 height (little-endian). Then:
//!
//! - **Type 0**, 24-bit: an LZ stream of BGR pixels with 3-byte units.
//! - **Type 1**, paletted: an LZ stream with 1-byte units holding u16 colour count, that many
//!   BGRA entries, then one index byte per pixel.
//! - **Type 2**, sheet: u32 region count, per region u32 x1, y1, x2, y2 (inclusive), origin x,
//!   origin y. Then an LZ stream with 1-byte units holding u32 block count, per block u32 offset
//!   and length (length 0 means the region is empty), then the blocks. A block is u16 type,
//!   u16 part count and 0x70 more bytes, then its parts. A part is u16 x, y (relative to the
//!   region's top left), u16 transparency, u16 width, height, 0x52 more bytes, then BGRA pixels.
//!
//! An LZ stream is u32 compressed length (counting these 8 bytes), u32 decompressed length, then
//! groups of one flag byte (LSB first, 1 = literal unit) and up to eight items. A back-reference
//! is a u16: offset in units is the high 12 bits, length in units is the low 4 bits plus 1 for
//! type 0 and plus 2 otherwise.

const BLOCK_HEADER_LEN: usize = 0x74;
const PART_HEADER_LEN: usize = 0x5C;

/// Errors from decoding an image.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{what} at offset {offset:#x} runs past the end of the data")]
    Truncated { what: &'static str, offset: usize },
    #[error("image type {0} is not 0, 1 or 2")]
    UnknownType(u8),
    #[error("back-reference at output {at} reaches {distance} bytes back")]
    BadReference { at: usize, distance: usize },
    #[error("part at ({x}, {y}) of size {width}×{height} in region {region} leaves the canvas")]
    PartOutside {
        region: usize,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    },
    #[error("palette index {0} is past the palette")]
    BadIndex(u8),
    #[error("the image has no region {0}")]
    NoRegion(usize),
}

/// One sprite of a type 2 sheet, in canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x1: u32,
    pub y1: u32,
    /// Inclusive.
    pub x2: u32,
    /// Inclusive.
    pub y2: u32,
    pub origin_x: u32,
    pub origin_y: u32,
    /// Whether the sheet stores pixels for this region.
    pub present: bool,
}

/// A decoded image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct G00 {
    /// 0, 1 or 2.
    pub kind: u8,
    pub width: u16,
    pub height: u16,
    /// The sprites of a type 2 sheet. Empty for types 0 and 1.
    pub regions: Vec<Region>,
    /// Straight-alpha RGBA, row-major. Type 0 is opaque, and type 2 is transparent outside its
    /// parts.
    pub rgba: Vec<u8>,
}

impl G00 {
    /// Decodes an image.
    ///
    /// # Errors
    ///
    /// Fails on an unknown type, truncated data or a corrupt stream.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let reader = Reader(bytes);
        let kind = reader.u8(0, "header")?;
        let width = reader.u16(1, "header")?;
        let height = reader.u16(3, "header")?;
        let pixel_count = usize::from(width) * usize::from(height);
        let (regions, rgba) = match kind {
            0 => {
                let raw = decompress(&reader, 5, 3, 1)?;
                let bgr = Reader(&raw).slice(0, pixel_count * 3, "pixels")?;
                let rgba = bgr
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|&[blue, green, red]| [red, green, blue, 0xFF])
                    .collect();
                (Vec::new(), rgba)
            }
            1 => (
                Vec::new(),
                decode_paletted(&decompress(&reader, 5, 1, 2)?, pixel_count)?,
            ),
            2 => decode_sheet(&reader, width, height, None)?,
            other => return Err(Error::UnknownType(other)),
        };
        Ok(Self {
            kind,
            width,
            height,
            regions,
            rgba,
        })
    }
}

impl G00 {
    /// Decodes region `index` of a type 2 sheet alone, cut to the region's rectangle. The
    /// result has no regions of its own.
    ///
    /// # Errors
    ///
    /// Fails when the image is not a type 2 sheet with that region, or on corrupt data.
    pub fn decode_region(bytes: &[u8], index: usize) -> Result<Self, Error> {
        let reader = Reader(bytes);
        let kind = reader.u8(0, "header")?;
        if kind != 2 {
            return Err(Error::NoRegion(index));
        }
        let width = reader.u16(1, "header")?;
        let height = reader.u16(3, "header")?;
        let (regions, rgba) = decode_sheet(&reader, width, height, Some(index))?;
        let region = regions.get(index).ok_or(Error::NoRegion(index))?;
        let (left, top) = (region.x1 as usize, region.y1 as usize);
        let region_width = (region.x2 - region.x1 + 1) as usize;
        let region_height = (region.y2 - region.y1 + 1) as usize;
        let mut cut = Vec::with_capacity(region_width * region_height * 4);
        for row in top..top + region_height {
            let start = (row * usize::from(width) + left) * 4;
            cut.extend_from_slice(
                rgba.get(start..start + region_width * 4)
                    .ok_or(Error::NoRegion(index))?,
            );
        }
        Ok(Self {
            kind,
            width: u16::try_from(region_width).map_err(|_| Error::NoRegion(index))?,
            height: u16::try_from(region_height).map_err(|_| Error::NoRegion(index))?,
            regions: Vec::new(),
            rgba: cut,
        })
    }
}

fn decode_paletted(raw: &[u8], pixel_count: usize) -> Result<Vec<u8>, Error> {
    let raw = Reader(raw);
    let colours = usize::from(raw.u16(0, "palette")?);
    let palette = raw.slice(2, colours * 4, "palette")?.as_chunks::<4>().0;
    let indices = raw.slice(2 + colours * 4, pixel_count, "pixels")?;
    let mut rgba = Vec::with_capacity(pixel_count * 4);
    for &index in indices {
        let [blue, green, red, alpha] = *palette
            .get(usize::from(index))
            .ok_or(Error::BadIndex(index))?;
        rgba.extend_from_slice(&[red, green, blue, alpha]);
    }
    Ok(rgba)
}

/// Decodes a sheet's regions onto its canvas, or only region `only`.
fn decode_sheet(
    reader: &Reader,
    width: u16,
    height: u16,
    only: Option<usize>,
) -> Result<(Vec<Region>, Vec<u8>), Error> {
    let (width, height) = (usize::from(width), usize::from(height));
    let region_count = reader.u32(5, "region table")? as usize;
    let table = 9;
    let mut regions = (0..region_count)
        .map(|index| {
            let field = |n: usize| reader.u32(table + 24 * index + 4 * n, "region table");
            Ok(Region {
                x1: field(0)?,
                y1: field(1)?,
                x2: field(2)?,
                y2: field(3)?,
                origin_x: field(4)?,
                origin_y: field(5)?,
                present: false,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let raw = decompress(reader, table + 24 * region_count, 1, 2)?;
    let raw = Reader(&raw);

    let mut rgba = vec![0; width * height * 4];
    let block_count = raw.u32(0, "block table")? as usize;
    for (index, region) in regions.iter_mut().enumerate().take(block_count) {
        let offset = raw.u32(4 + 8 * index, "block table")? as usize;
        let len = raw.u32(8 + 8 * index, "block table")?;
        if len == 0 {
            continue;
        }
        region.present = true;
        if only.is_some_and(|only| only != index) {
            continue;
        }
        let parts = usize::from(raw.u16(offset + 2, "block")?);
        let mut at = offset + BLOCK_HEADER_LEN;
        for _ in 0..parts {
            let field = |n: usize| raw.u16(at + 2 * n, "part");
            let x = region.x1 as usize + usize::from(field(0)?);
            let y = region.y1 as usize + usize::from(field(1)?);
            let part_width = usize::from(field(3)?);
            let part_height = usize::from(field(4)?);
            at += PART_HEADER_LEN;
            if x + part_width > width || y + part_height > height {
                return Err(Error::PartOutside {
                    region: index,
                    x,
                    y,
                    width: part_width,
                    height: part_height,
                });
            }
            let pixels = raw.slice(at, part_width * part_height * 4, "part pixels")?;
            at += pixels.len();
            for (row, source) in pixels.chunks_exact(part_width * 4).enumerate() {
                let start = ((y + row) * width + x) * 4;
                let target = &mut rgba[start..start + part_width * 4];
                for (out, &[blue, green, red, alpha]) in target
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(source.as_chunks::<4>().0)
                {
                    *out = [red, green, blue, alpha];
                }
            }
        }
    }
    Ok((regions, rgba))
}

/// Decompresses the LZ stream whose 8-byte header starts at `position`.
fn decompress(
    reader: &Reader,
    position: usize,
    unit: usize,
    min_len: usize,
) -> Result<Vec<u8>, Error> {
    let compressed = reader.u32(position, "stream header")? as usize;
    let expected = reader.u32(position + 4, "stream header")? as usize;
    let end = position + compressed;
    reader.slice(position, compressed, "stream")?;
    let mut out = Vec::with_capacity(expected);
    let mut at = position + 8;
    while at < end {
        let flags = reader.u8(at, "stream")?;
        at += 1;
        for bit in 0..8 {
            if at >= end {
                break;
            }
            if flags >> bit & 1 == 1 {
                out.extend_from_slice(reader.slice(at, unit, "stream")?);
                at += unit;
                continue;
            }
            let code = usize::from(reader.u16(at, "stream")?);
            at += 2;
            let distance = (code >> 4) * unit;
            let len = ((code & 0xF) + min_len) * unit;
            let from = out
                .len()
                .checked_sub(distance)
                .filter(|_| distance > 0)
                .ok_or(Error::BadReference {
                    at: out.len(),
                    distance,
                })?;
            for index in from..from + len {
                out.push(out[index]);
            }
        }
    }
    Ok(out)
}

/// Bounds-checked little-endian reads.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn slice(&self, offset: usize, len: usize, what: &'static str) -> Result<&'a [u8], Error> {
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
