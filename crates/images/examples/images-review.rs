//! Writes before-and-after review sheets for every converted image.
//!
//! `cargo run --release -p images --example images-review [OUT_DIR]` with `CLANNADVITA_VITA_DIR` and
//! `CLANNADVITA_STEAM_DIR` set. The default output is `~/.cache/clannadvita/review/images`.
//! Each pair shows the original Vita image on the left and the new one on the right, over a
//! blue-grey backdrop. `index.md` lists every sheet and whether it is free of story content.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use images::{Converted, Rgba, SteamArt, downscale};

const BACKDROP: [u8; 4] = [90, 90, 130, 255];
const SEPARATOR: [u8; 4] = [20, 20, 20, 255];
const GAP: usize = 8;
const MAX_PAIR_WIDTH: usize = 1600;
const MAX_PAIR_HEIGHT: usize = 1200;
const MAX_SHEET_HEIGHT: usize = 3000;
/// Families whose images carry only UI or calendar text. Everything else may show story text.
const SPOILER_FREE: [&str; 1] = ["date"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let vita =
        PathBuf::from(std::env::var_os("CLANNADVITA_VITA_DIR").ok_or("set CLANNADVITA_VITA_DIR")?);
    let steam = PathBuf::from(
        std::env::var_os("CLANNADVITA_STEAM_DIR").ok_or("set CLANNADVITA_STEAM_DIR")?,
    );
    let out = std::env::args_os().nth(1).map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".cache/clannadvita/review/images")
        },
        PathBuf::from,
    );
    let converted = images::convert_all(&vita, &SteamArt::new(&steam, BTreeMap::new()))?;

    let mut families: Vec<&str> = converted.iter().map(|item| item.plan.family).collect();
    families.dedup();
    families.sort_unstable();
    families.dedup();

    let mut free = String::new();
    let mut story = String::new();
    for family in families {
        let items: Vec<&Converted> = converted
            .iter()
            .filter(|item| item.plan.family == family)
            .collect();
        let pair_dir = out.join("pairs").join(family);
        std::fs::create_dir_all(&pair_dir)?;
        let mut sheet: Vec<(String, Rgba)> = Vec::new();
        let mut sheet_number = 0;
        for item in items {
            let plan = &item.plan;
            let name = format!("{}_{:04}_{:07x}", plan.archive, plan.index, plan.id);
            let pair = side_by_side(&rgba(&item.original), &rgba(&item.image));
            write_png(&pair_dir.join(format!("{name}.png")), &pair)?;
            let thumb = shrink(&pair);
            let height: usize = sheet.iter().map(|(_, image)| image.height + GAP).sum();
            if !sheet.is_empty() && height + thumb.height > MAX_SHEET_HEIGHT {
                let listing = if SPOILER_FREE.contains(&family) {
                    &mut free
                } else {
                    &mut story
                };
                flush(&out, family, sheet_number, &sheet, listing)?;
                sheet.clear();
                sheet_number += 1;
            }
            sheet.push((name, thumb));
        }
        let listing = if SPOILER_FREE.contains(&family) {
            &mut free
        } else {
            &mut story
        };
        flush(&out, family, sheet_number, &sheet, listing)?;
    }
    let index = format!(
        "# Image review sheets\n\nEach row: original Vita image (left), new image (right).\n\n\
         ## Spoiler-free (UI and calendar text only)\n\n{free}\n\
         ## Story (narration, story items, title cards; not spoiler-free)\n\n{story}"
    );
    std::fs::write(out.join("index.md"), index)?;
    println!("{} images, sheets in {}", converted.len(), out.display());
    Ok(())
}

/// The pair scaled down to fit [`MAX_PAIR_WIDTH`] × [`MAX_PAIR_HEIGHT`], keeping its aspect.
fn shrink(image: &Rgba) -> Rgba {
    let (width, height) = (image.width, image.height);
    if width <= MAX_PAIR_WIDTH && height <= MAX_PAIR_HEIGHT {
        return image.clone();
    }
    let (new_width, new_height) = if MAX_PAIR_WIDTH * height <= MAX_PAIR_HEIGHT * width {
        (MAX_PAIR_WIDTH, (height * MAX_PAIR_WIDTH / width).max(1))
    } else {
        ((width * MAX_PAIR_HEIGHT / height).max(1), MAX_PAIR_HEIGHT)
    };
    downscale(image, new_width, new_height)
}

fn flush(
    out: &Path,
    family: &str,
    number: usize,
    pairs: &[(String, Rgba)],
    listing: &mut String,
) -> Result<(), Box<dyn std::error::Error>> {
    let width = pairs
        .iter()
        .map(|(_, image)| image.width)
        .max()
        .unwrap_or(1);
    let height: usize = pairs.iter().map(|(_, image)| image.height + GAP).sum();
    let mut sheet = Rgba::new(width, height);
    sheet.pixels.fill(SEPARATOR);
    let mut y = 0;
    for (_, image) in pairs {
        sheet.paste(image, 0, y);
        y += image.height + GAP;
    }
    let file = format!("{family}_{number:02}.png");
    std::fs::create_dir_all(out.join("sheets"))?;
    write_png(&out.join("sheets").join(&file), &sheet)?;
    let names: Vec<&str> = pairs.iter().map(|(name, _)| name.as_str()).collect();
    writeln!(listing, "- `sheets/{file}`: {}", names.join(", "))?;
    Ok(())
}

fn rgba(image: &pt2::Image) -> Rgba {
    Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.to_rgba(),
    )
}

/// Both images over the backdrop, left and right, with a separator column between them.
fn side_by_side(left: &Rgba, right: &Rgba) -> Rgba {
    let mut pair = Rgba::new(
        left.width + GAP + right.width,
        left.height.max(right.height),
    );
    pair.pixels.fill(SEPARATOR);
    pair.paste(&over_backdrop(left), 0, 0);
    pair.paste(&over_backdrop(right), left.width + GAP, 0);
    pair
}

fn over_backdrop(image: &Rgba) -> Rgba {
    let pixels = image
        .pixels
        .iter()
        .map(|&[red, green, blue, alpha]| {
            let blend = |top: u8, bottom: u8| {
                let value = u16::from(top) * u16::from(alpha)
                    + u16::from(bottom) * (255 - u16::from(alpha));
                u8::try_from((value + 127) / 255).unwrap_or(u8::MAX)
            };
            [
                blend(red, BACKDROP[0]),
                blend(green, BACKDROP[1]),
                blend(blue, BACKDROP[2]),
                255,
            ]
        })
        .collect();
    Rgba {
        width: image.width,
        height: image.height,
        pixels,
    }
}

fn write_png(path: &Path, image: &Rgba) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        u32::try_from(image.width)?,
        u32::try_from(image.height)?,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()?
        .write_image_data(&image.to_bytes())?;
    Ok(())
}
