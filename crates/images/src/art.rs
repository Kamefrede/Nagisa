//! Steam's g00 pictures, and the translator's pictures that stand in for some of them.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use crate::map::cut_pictures;
use crate::raster::Rgba;
use crate::{Error, dango};

/// The alpha from which a pixel counts as ink. The suitcase lines have a soft glow, which reaches
/// alpha 9 at the cut of Steam's own `KTC03_03`.
const INK: u8 = 32;

/// Where the patch reads Steam's pictures from.
#[derive(Debug, Clone)]
pub struct SteamArt {
    steam_dir: PathBuf,
    /// The translator's `.png` or `.g00` files, by the name of the g00 each replaces.
    overrides: BTreeMap<&'static str, PathBuf>,
}

/// What is wrong with a translator's picture. The messages continue its file name.
#[derive(Debug, thiserror::Error)]
pub enum OverrideError {
    #[error("can't be read: {0}")]
    Unreadable(Error),
    #[error("can't be checked, because Steam's own picture can't be read: {0}")]
    Original(Error),
    #[error(
        "is {}×{} pixels, but Steam's picture is {}×{}. Export it at Steam's size",
        found.0, found.1, steam.0, steam.1
    )]
    Size {
        found: (usize, usize),
        steam: (usize, usize),
    },
    #[error(
        "lays out its regions differently from Steam's file. Keep the number, order and place of \
         Steam's regions"
    )]
    Regions,
    #[error(
        "must be a .g00 file, because Steam's file holds the ticked and unticked box in the same \
         place, which a PNG can't"
    )]
    NeedsG00,
    #[error(
        "has ink at column {column}, row {row}, where Nagisa cuts the picture into lines. Move the \
         text so that it keeps clear of the cut (see \
         docs/technical.md#pictures-that-are-cut)"
    )]
    Cut { column: usize, row: usize },
}

impl SteamArt {
    /// Reads from the Steam `CLANNAD` folder `steam_dir`, except for the pictures in `overrides`.
    #[must_use]
    pub fn new(steam_dir: &Path, overrides: BTreeMap<&'static str, PathBuf>) -> Self {
        Self {
            steam_dir: steam_dir.to_owned(),
            overrides,
        }
    }

    /// The picture called `name`.
    ///
    /// # Errors
    ///
    /// Fails when its file is missing or corrupt.
    pub fn load(&self, name: &'static str) -> Result<Rgba, Error> {
        match self.overrides.get(name) {
            Some(path) if is_png(path) => read_png(path),
            Some(path) => Ok(canvas(&decode(name, path)?)),
            None => Ok(canvas(&decode(name, &self.original(name))?)),
        }
    }

    /// Region `index` of the sheet `name`, alone.
    pub(crate) fn region(&self, name: &'static str, index: usize) -> Result<Rgba, Error> {
        let path = match self.overrides.get(name) {
            Some(path) if is_png(path) => {
                let steam = decode(name, &self.original(name))?;
                let region = steam.regions.get(index).ok_or(Error::G00 {
                    name,
                    source: g00::Error::NoRegion(index),
                })?;
                return Ok(read_png(path)?.crop_padded(
                    i64::from(region.x1),
                    i64::from(region.y1),
                    (region.x2 - region.x1 + 1) as usize,
                    (region.y2 - region.y1 + 1) as usize,
                ));
            }
            Some(path) => path.clone(),
            None => self.original(name),
        };
        let bytes = read(&path)?;
        let image =
            g00::G00::decode_region(&bytes, index).map_err(|source| Error::G00 { name, source })?;
        Ok(canvas(&image))
    }

    /// Everything wrong with the picture that replaces `name`. Nothing when none does.
    ///
    /// # Errors
    ///
    /// Fails when the image map doesn't parse.
    pub fn check(&self, name: &'static str) -> Result<Vec<OverrideError>, Error> {
        let Some(path) = self.overrides.get(name) else {
            return Ok(Vec::new());
        };
        let image = match self.fits(name, path) {
            Ok(image) => image,
            Err(error) => return Ok(vec![error]),
        };
        Ok(cut_pictures()?
            .iter()
            .filter(|cut| cut.g00 == name)
            .flat_map(|cut| cut.crossed(&image, INK))
            .map(|(column, row)| OverrideError::Cut { column, row })
            .collect())
    }

    /// Reads the picture at `path`, which must have the size and regions of Steam's `name`.
    fn fits(&self, name: &'static str, path: &Path) -> Result<Rgba, OverrideError> {
        let steam = decode(name, &self.original(name)).map_err(OverrideError::Original)?;
        let image = if is_png(path) {
            if dango::CHECKBOXES.contains(&name) {
                return Err(OverrideError::NeedsG00);
            }
            read_png(path).map_err(OverrideError::Unreadable)?
        } else {
            let own = decode(name, path).map_err(OverrideError::Unreadable)?;
            // Only the Dangopedia page's pictures are read region by region.
            let same_size = (own.width, own.height) == (steam.width, steam.height);
            if same_size && dango::STEAM_ART.contains(&name) && own.regions != steam.regions {
                return Err(OverrideError::Regions);
            }
            canvas(&own)
        };
        let found = (image.width, image.height);
        let steam = (usize::from(steam.width), usize::from(steam.height));
        if found == steam {
            Ok(image)
        } else {
            Err(OverrideError::Size { found, steam })
        }
    }

    fn original(&self, name: &str) -> PathBuf {
        self.steam_dir.join("g00").join(format!("{name}.g00"))
    }
}

fn is_png(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "png")
}

fn read(path: &Path) -> Result<Vec<u8>, Error> {
    std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

fn decode(name: &'static str, path: &Path) -> Result<g00::G00, Error> {
    g00::G00::decode(&read(path)?).map_err(|source| Error::G00 { name, source })
}

fn canvas(image: &g00::G00) -> Rgba {
    Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.rgba,
    )
}

/// Reads a PNG of any colour type and depth.
fn read_png(path: &Path) -> Result<Rgba, Error> {
    let bytes = read(path)?;
    let bad = |source| Error::Png {
        path: path.to_owned(),
        source,
    };
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(bad)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| bad(png::DecodingError::LimitsExceeded))?;
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels).map_err(bad)?;
    pixels.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::Grayscale => pixels.iter().map(|&grey| [grey, grey, grey, 255]).collect(),
        png::ColorType::GrayscaleAlpha => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[grey, alpha]| [grey, grey, grey, alpha])
            .collect(),
        png::ColorType::Rgba => pixels.as_chunks::<4>().0.to_vec(),
        // The decoder expands palettes to RGB or RGBA.
        png::ColorType::Rgb | png::ColorType::Indexed => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[red, green, blue]| [red, green, blue, 255])
            .collect(),
    };
    Ok(Rgba {
        width: info.width as usize,
        height: info.height as usize,
        pixels,
    })
}
