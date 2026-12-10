//! The game manual's pages: 960×544 paletted PNGs in `sce_sys/manual`.
//!
//! A rendered page is written back on the original palette, each pixel mapped to its nearest
//! entry. The palette already holds the anti-aliasing ramps of the original text colours.

use std::collections::HashMap;
use std::io::Cursor;

use crate::raster::Rgba;

/// A decoded manual page.
#[derive(Debug, Clone)]
pub struct Page {
    width: u32,
    height: u32,
    /// RGBA palette entries; alpha comes from `tRNS`, 255 elsewhere.
    palette: Vec<[u8; 4]>,
    indices: Vec<u8>,
}

impl Page {
    /// Decodes a page.
    ///
    /// # Errors
    ///
    /// Fails when the PNG is corrupt or not 8-bit paletted.
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::IDENTITY);
        let mut reader = decoder
            .read_info()
            .map_err(|_| "the PNG header is corrupt")?;
        let info = reader.info();
        if info.color_type != png::ColorType::Indexed || info.bit_depth != png::BitDepth::Eight {
            return Err("the page is not an 8-bit paletted PNG");
        }
        let (width, height) = (info.width, info.height);
        let rgb = info.palette.as_deref().ok_or("the page has no palette")?;
        let alpha = info.trns.as_deref().unwrap_or_default();
        let palette = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .map(|(index, &[red, green, blue])| {
                [red, green, blue, alpha.get(index).copied().unwrap_or(255)]
            })
            .collect();
        let size = reader.output_buffer_size().ok_or("the page is too large")?;
        let mut indices = vec![0; size];
        reader
            .next_frame(&mut indices)
            .map_err(|_| "the PNG data is corrupt")?;
        Ok(Self {
            width,
            height,
            palette,
            indices,
        })
    }

    /// The page as RGBA.
    #[must_use]
    pub fn rgba(&self) -> Rgba {
        let pixels = self
            .indices
            .iter()
            .map(|&index| {
                self.palette
                    .get(usize::from(index))
                    .copied()
                    .unwrap_or_default()
            })
            .collect();
        Rgba {
            width: to_usize(self.width),
            height: to_usize(self.height),
            pixels,
        }
    }

    /// Encodes `canvas` on this page's palette.
    ///
    /// # Errors
    ///
    /// Fails when the canvas size differs from the page.
    pub fn encode(&self, canvas: &Rgba) -> Result<Vec<u8>, &'static str> {
        if (canvas.width, canvas.height) != (to_usize(self.width), to_usize(self.height)) {
            return Err("the rendered page has another size");
        }
        let mut nearest: HashMap<[u8; 4], u8> = HashMap::new();
        let indices: Vec<u8> = canvas
            .pixels
            .iter()
            .map(|pixel| {
                *nearest
                    .entry(*pixel)
                    .or_insert_with(|| self.nearest(*pixel))
            })
            .collect();
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette(
            self.palette
                .iter()
                .flat_map(|&[red, green, blue, _]| [red, green, blue])
                .collect::<Vec<u8>>(),
        );
        if self.palette.iter().any(|entry| entry[3] != 255) {
            encoder.set_trns(
                self.palette
                    .iter()
                    .map(|entry| entry[3])
                    .collect::<Vec<u8>>(),
            );
        }
        let mut writer = encoder
            .write_header()
            .map_err(|_| "the PNG header can't be written")?;
        writer
            .write_image_data(&indices)
            .map_err(|_| "the PNG data can't be written")?;
        writer.finish().map_err(|_| "the PNG can't be finished")?;
        Ok(out)
    }

    fn nearest(&self, pixel: [u8; 4]) -> u8 {
        let distance = |entry: &[u8; 4]| -> u32 {
            entry
                .iter()
                .zip(pixel)
                .map(|(&a, b)| u32::from(a.abs_diff(b)).pow(2))
                .sum()
        };
        let best = self
            .palette
            .iter()
            .enumerate()
            .min_by_key(|(_, entry)| distance(entry))
            .map_or(0, |(index, _)| index);
        u8::try_from(best).unwrap_or(0)
    }
}

fn to_usize(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}
