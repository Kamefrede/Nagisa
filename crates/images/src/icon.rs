//! The Vita's button icons drawn inline in English text, cut from the player's own game.
//!
//! `icons.tsv` names each icon and where it sits: a manual page or an archive image, a
//! rectangle, and the text size it was drawn for. The repo holds only these coordinates. Text
//! names an icon as `{@name}`; the icon scales by the text's size over its own.
//!
//! `ink` icons are dark glyphs on a light manual page. They become coverage and take the colour
//! and effects of the text around them, as the Japanese pages draw the same glyph in white on
//! the label plates and in blue in headings. `art` icons are in-game button sprites, drawn as
//! they are.

use std::collections::HashMap;
use std::path::Path;

use crate::Error;
use crate::manual::Page;
use crate::raster::Rgba;
use crate::render::read_archive;
use crate::spec::{Rect, Target, parse_target, rows};

const TABLE: &str = include_str!("icons.tsv");

/// How an icon is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Coverage in the colour of the text around it.
    Ink,
    /// The sprite's own pixels.
    Art,
}

/// One row of `icons.tsv`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Source {
    /// The row's line in `icons.tsv`, for error messages.
    pub line: usize,
    pub name: &'static str,
    pub image: Target,
    pub rect: Rect,
    /// The text size, in pixels per em, the icon was drawn for.
    pub size: f32,
    pub kind: Kind,
}

/// An icon cut from the game.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    pub name: &'static str,
    pub size: f32,
    pub kind: Kind,
    /// `Ink` icons are white with their coverage as alpha.
    pub image: Rgba,
}

/// Every row of `icons.tsv`.
///
/// # Errors
///
/// Fails when a row is malformed or a name appears twice.
pub fn sources() -> Result<Vec<Source>, Error> {
    let mut sources: Vec<Source> = Vec::new();
    for (index, line) in rows(TABLE) {
        let bad = |reason| Error::Spec {
            table: "icons.tsv",
            line: index,
            reason,
        };
        let fields: Vec<&'static str> = line.split('\t').collect();
        let [name, image, x, y, width, height, size, kind] = fields[..] else {
            return Err(bad("wrong column count"));
        };
        let number = |text: &str| text.parse::<usize>().map_err(|_| bad("bad number"));
        let kind = match kind {
            "ink" => Kind::Ink,
            "art" => Kind::Art,
            _ => return Err(bad("an icon is ink or art")),
        };
        if sources.iter().any(|source| source.name == name) {
            return Err(bad("the icon appears twice"));
        }
        sources.push(Source {
            line: index,
            name,
            image: parse_target(image).ok_or_else(|| bad("bad image"))?,
            rect: Rect {
                x: number(x)?,
                y: number(y)?,
                width: number(width)?,
                height: number(height)?,
            },
            size: size.parse().map_err(|_| bad("bad size"))?,
            kind,
        });
    }
    Ok(sources)
}

/// Cuts every icon of `icons.tsv` from the decrypted `PCSG00415` folder `vita_dir`.
///
/// # Errors
///
/// Fails when an image is missing or corrupt, or a rectangle leaves its image.
pub fn load(vita_dir: &Path) -> Result<Vec<Icon>, Error> {
    let mut archives = HashMap::new();
    let mut images: HashMap<Target, Rgba> = HashMap::new();
    let mut icons = Vec::new();
    for source in sources()? {
        let image = match images.entry(source.image) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(read(&mut archives, vita_dir, source.image)?)
            }
        };
        let rect = source.rect;
        if rect.x + rect.width > image.width || rect.y + rect.height > image.height {
            return Err(Error::Spec {
                table: "icons.tsv",
                line: source.line,
                reason: "an icon leaves its image",
            });
        }
        let piece = image.crop_padded(to_i64(rect.x), to_i64(rect.y), rect.width, rect.height);
        icons.push(Icon {
            name: source.name,
            size: source.size,
            kind: source.kind,
            image: match source.kind {
                Kind::Ink => coverage(&piece),
                Kind::Art => piece,
            },
        });
    }
    Ok(icons)
}

fn read(
    archives: &mut HashMap<&'static str, tblpak::Archive>,
    vita_dir: &Path,
    target: Target,
) -> Result<Rgba, Error> {
    match target {
        Target::Archive { archive, id } => {
            let image = read_archive(archives, vita_dir, archive, id)?;
            Ok(Rgba::from_bytes(
                usize::from(image.width),
                usize::from(image.height),
                &image.to_rgba(),
            ))
        }
        Target::Manual { page } => {
            let path = vita_dir
                .join("sce_sys/manual")
                .join(format!("{page:03}.png"));
            let bytes = std::fs::read(&path).map_err(|source| Error::Io { path, source })?;
            Ok(Page::decode(&bytes)
                .map_err(|reason| Error::Manual { page, reason })?
                .rgba())
        }
    }
}

/// White, with each pixel's distance from the paper as alpha. The paper is the crop's top-left
/// pixel, which the table keeps clear of ink; the darkest pixel counts as full ink.
fn coverage(piece: &Rgba) -> Rgba {
    let paper = piece.pixels.first().copied().unwrap_or_default();
    let distance = |pixel: &[u8; 4]| -> u8 {
        pixel
            .iter()
            .zip(paper)
            .take(3)
            .map(|(&channel, background)| channel.abs_diff(background))
            .max()
            .unwrap_or(0)
    };
    let full = piece.pixels.iter().map(distance).max().unwrap_or(0).max(1);
    let pixels = piece
        .pixels
        .iter()
        .map(|pixel| {
            let alpha = u16::from(distance(pixel)) * 255 / u16::from(full);
            [255, 255, 255, u8::try_from(alpha).unwrap_or(u8::MAX)]
        })
        .collect();
    Rgba {
        width: piece.width,
        height: piece.height,
        pixels,
    }
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
