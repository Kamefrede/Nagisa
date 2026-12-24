//! English for the CLANNAD Vita images: Steam art scaled in, or text rendered.
//!
//! [`plans`] lists every Vita image that has a Steam English counterpart, from the hand-checked
//! table in `map.tsv`. [`convert`] builds one new image: it starts from the original Vita
//! pixels, clears each target rectangle and fills it with the Steam source rectangle, resampled
//! with Lanczos in premultiplied alpha. The result keeps the original's dimensions, pixel
//! format, filter and tag, so the engine sees the same header semantics.
//!
//! [`render_all`] covers the images Steam has no fitting art for, and the manual pages, from
//! the specs in `render.tsv` and `styles.tsv`: it erases the Japanese and draws the English of
//! `translation.json` with the bundled OFL fonts in `fonts/`.
//!
//! Text can carry the Vita's button icons, which [`icon`] cuts from the game at patch time.
//!
//! [`dango::art`] builds the Dangopedia page, which has no Vita original, from Steam's page art.

pub mod choice;
pub mod dango;
mod erase;
pub mod icon;
mod manual;
mod map;
mod raster;
mod render;
mod spec;
mod text;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use map::{Action, Plan, Region, SourceRect, plans};
pub use raster::{Rgba, downscale, to_f64, to_u8};
pub use render::{Output, Rendered, render, render_all, render_specs};
pub use spec::{
    Align, Effect, Erase, Fade, Operation, Rect, Spec, Step, Style, Target, TextOptions, specs,
    styles,
};
pub use text::{TextError, blur_mask, to_f32, to_i64};

/// Errors from building the images.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error("translation.json: {text} names {{{name}}}, which is no style or icon")]
    Markup { text: String, name: String },
    #[error("{text}: {source}")]
    Text { text: String, source: TextError },
    #[error("map.tsv line {line}: {reason}")]
    Table { line: usize, reason: &'static str },
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{archive}: {source}")]
    Archive {
        archive: &'static str,
        #[source]
        source: tblpak::Error,
    },
    #[error("{archive} {id:07x}: {source}")]
    Image {
        archive: &'static str,
        id: u32,
        #[source]
        source: pt2::Error,
    },
    #[error("{name}.g00: {source}")]
    G00 {
        name: &'static str,
        #[source]
        source: g00::Error,
    },
    #[error("{table} line {line}: {reason}")]
    Spec {
        table: &'static str,
        line: usize,
        reason: &'static str,
    },
    #[error("render.tsv line {line}: {reason}")]
    Step { line: usize, reason: &'static str },
    #[error("manual page {page}: {reason}")]
    Manual { page: u16, reason: &'static str },
    #[error("{}: {source}", path.display())]
    Seen {
        path: PathBuf,
        #[source]
        source: reallive::Error,
    },
    #[error("{archive} {id:07x}: {reason}")]
    Layout {
        archive: &'static str,
        id: u32,
        reason: &'static str,
    },
}

/// A converted image next to its original.
#[derive(Debug, Clone)]
pub struct Converted {
    pub plan: Plan,
    pub original: pt2::Image,
    pub image: pt2::Image,
}

/// Converts every `scale` image of the table.
///
/// `vita_dir` is the decrypted `PCSG00415` folder and `steam_dir` the Steam `CLANNAD` folder.
///
/// # Errors
///
/// Fails when a file is missing or corrupt, or the table doesn't fit an image.
pub fn convert_all(vita_dir: &Path, steam_dir: &Path) -> Result<Vec<Converted>, Error> {
    let mut archives: HashMap<&'static str, tblpak::Archive> = HashMap::new();
    let mut sources: HashMap<&'static str, Rgba> = HashMap::new();
    let mut converted = Vec::new();
    for plan in plans()?
        .into_iter()
        .filter(|plan| plan.action == Action::Scale)
    {
        let archive = match archives.entry(plan.archive) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let path = vita_dir.join(format!("{}.tbl", plan.archive));
                let opened = tblpak::Archive::open(&path).map_err(|source| Error::Archive {
                    archive: plan.archive,
                    source,
                })?;
                entry.insert(opened)
            }
        };
        let bytes = archive.read(plan.id).map_err(|source| Error::Archive {
            archive: plan.archive,
            source,
        })?;
        let original = pt2::Image::decode(&bytes).map_err(|source| Error::Image {
            archive: plan.archive,
            id: plan.id,
            source,
        })?;
        for region in &plan.regions {
            if !sources.contains_key(region.g00) {
                sources.insert(region.g00, load_g00(steam_dir, region.g00)?);
            }
        }
        let image = convert(&plan, &original, &sources)?;
        converted.push(Converted {
            plan,
            original,
            image,
        });
    }
    Ok(converted)
}

fn load_g00(steam_dir: &Path, name: &'static str) -> Result<Rgba, Error> {
    let path = steam_dir.join("g00").join(format!("{name}.g00"));
    let bytes = std::fs::read(&path).map_err(|source| Error::Io { path, source })?;
    let image = g00::G00::decode(&bytes).map_err(|source| Error::G00 { name, source })?;
    Ok(Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.rgba,
    ))
}

/// Builds the new image for one `scale` plan from the original and the decoded g00 canvases.
///
/// # Errors
///
/// Fails when the original's size or format doesn't match the plan, a g00 is missing from
/// `sources`, or a target rectangle leaves the image.
pub fn convert<S: std::hash::BuildHasher>(
    plan: &Plan,
    original: &pt2::Image,
    sources: &HashMap<&'static str, Rgba, S>,
) -> Result<pt2::Image, Error> {
    let layout = |reason| Error::Layout {
        archive: plan.archive,
        id: plan.id,
        reason,
    };
    if (original.width, original.height) != (plan.width, plan.height)
        || (original.image_width, original.image_height) != (plan.width, plan.height)
    {
        return Err(layout("the image size differs from the table"));
    }
    let (width, height) = (usize::from(plan.width), usize::from(plan.height));
    let mut canvas = Rgba::from_bytes(width, height, &original.to_rgba());
    for region in &plan.regions {
        let source = sources
            .get(region.g00)
            .ok_or_else(|| layout("a g00 of the plan was not loaded"))?;
        let target = region.target;
        let (x, y) = (usize::from(target.x), usize::from(target.y));
        let (target_width, target_height) = (usize::from(target.width), usize::from(target.height));
        if x + target_width > width || y + target_height > height {
            return Err(layout("a target rectangle leaves the image"));
        }
        let piece = source.crop_padded(
            i64::from(region.source.x),
            i64::from(region.source.y),
            usize::from(region.source.width),
            usize::from(region.source.height),
        );
        canvas.paste(
            &raster::downscale(&piece, target_width, target_height),
            x,
            y,
        );
    }

    let pixels = match original.pixels {
        pt2::Pixels::Rgba(_) => pt2::Pixels::Rgba(canvas.to_bytes()),
        pt2::Pixels::Rgb(_) => pt2::Pixels::Rgb(
            canvas
                .pixels
                .iter()
                .flat_map(|&[red, green, blue, _]| [red, green, blue])
                .collect(),
        ),
        pt2::Pixels::Indexed(_) => {
            return Err(layout(
                "paletted images are not converted; see image-pipeline.md",
            ));
        }
    };
    let full = pt2::Rect {
        x: 0,
        y: 0,
        width: plan.width,
        height: plan.height,
    };
    // Originals either declare the whole image or the exact non-transparent box. Keep that.
    let bounds = if original.bounds == full || matches!(pixels, pt2::Pixels::Rgb(_)) {
        original.bounds
    } else {
        let (x, y, box_width, box_height) = canvas
            .opaque_bounds()
            .ok_or_else(|| layout("the new image is fully transparent"))?;
        let narrow = |value: usize| u16::try_from(value).map_err(|_| layout("bounds overflow"));
        pt2::Rect {
            x: narrow(x)?,
            y: narrow(y)?,
            width: narrow(box_width)?,
            height: narrow(box_height)?,
        }
    };
    Ok(pt2::Image {
        width: original.width,
        height: original.height,
        image_width: original.image_width,
        image_height: original.image_height,
        bounds,
        tag: original.tag,
        filter: original.filter,
        palette: original.palette.clone(),
        pixels,
    })
}
