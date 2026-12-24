//! Writes before-and-after review sheets for every rendered image.
//!
//! `cargo run --release -p images --example rendered [FILTER...]` with `CLANNADVITA_VITA_DIR`
//! and `CLANNADVITA_STEAM_DIR` set. The output goes to `CLANNADVITA_REVIEW_DIR`, by default
//! `~/.cache/clannadvita/review/rendered`. Each image gets `spoiler-free/` or `story/` pair: the
//! original on top, the rendered image below, over a backdrop that suits its text. A filter
//! keeps only images whose name (such as `imgsys_273b93c` or `manual_001`) contains it.
//! `index.md` lists every pair. The sheets also show the six cramped Steam lines of `map.tsv`
//! that are now laid out on two or more lines.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use images::{Rgba, SteamArt, Target};

const DARK: [u8; 3] = [40, 40, 56];
const LIGHT: [u8; 3] = [236, 236, 242];
const SEPARATOR: [u8; 4] = [200, 40, 40, 255];
const GAP: usize = 6;
/// The `imgcg` images whose Steam line was too long for one line: five suitcase lines and the
/// small ending poem.
const REFLOWED: [u32; 6] = [
    0x0106_f0b4,
    0x0326_2ca4,
    0x0c63_0269,
    0x0c66_d904,
    0x0e43_de79,
    0x01e2_dea3,
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let vita =
        PathBuf::from(std::env::var_os("CLANNADVITA_VITA_DIR").ok_or("set CLANNADVITA_VITA_DIR")?);
    let steam = PathBuf::from(
        std::env::var_os("CLANNADVITA_STEAM_DIR").ok_or("set CLANNADVITA_STEAM_DIR")?,
    );
    let out = std::env::var_os("CLANNADVITA_REVIEW_DIR").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".cache/clannadvita/review/rendered")
        },
        PathBuf::from,
    );
    let filters: Vec<String> = std::env::args().skip(1).collect();
    let translation = translation::Translation::english()?;
    let specs: Vec<images::Spec> = images::specs(&translation)?
        .into_iter()
        .filter(|spec| {
            filters.is_empty()
                || filters
                    .iter()
                    .any(|filter| name(spec.target).contains(filter.as_str()))
        })
        .collect();
    let rendered = images::render_specs(&vita, &steam, &translation, specs)?;

    let mut free = String::new();
    let mut story = String::new();
    for item in &rendered {
        let (folder, listing) = if item.spec.story {
            ("story", &mut story)
        } else {
            ("spoiler-free", &mut free)
        };
        let dir = out.join(folder);
        std::fs::create_dir_all(&dir)?;
        let file = format!("{}.png", name(item.spec.target));
        write_png(&dir.join(&file), &stacked(&item.original, &item.image))?;
        writeln!(listing, "- `{folder}/{file}`: {}", item.spec.note)?;
    }
    let converted = images::convert_all(&vita, &SteamArt::new(&steam, BTreeMap::new()))?;
    for item in converted
        .iter()
        .filter(|item| item.plan.archive == "imgcg" && REFLOWED.contains(&item.plan.id))
    {
        let file = format!("imgcg_{:07x}.png", item.plan.id);
        if !filters.is_empty() && !filters.iter().any(|filter| file.contains(filter.as_str())) {
            continue;
        }
        let dir = out.join("story");
        std::fs::create_dir_all(&dir)?;
        write_png(
            &dir.join(&file),
            &stacked(&rgba(&item.original), &rgba(&item.image)),
        )?;
        writeln!(
            story,
            "- `story/{file}`: Steam line laid out on more lines ({})",
            item.plan.family
        )?;
    }
    if filters.is_empty() {
        let index = format!(
            "# Rendered images\n\nEach sheet: original Vita image on top, rendered English \
             below, split by a red line.\n\n## Spoiler-free (UI, menus, manual)\n\n{free}\n\
             ## Story (do not open before playing)\n\n{story}"
        );
        std::fs::write(out.join("index.md"), index)?;
    }
    println!("{} images, sheets in {}", rendered.len(), out.display());
    Ok(())
}

fn rgba(image: &pt2::Image) -> Rgba {
    Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.to_rgba(),
    )
}

fn name(target: Target) -> String {
    match target {
        Target::Archive { archive, id } => format!("{archive}_{id:07x}"),
        Target::Manual { page } => format!("manual_{page:03}"),
    }
}

/// Both images over a backdrop, one above the other, with a separator between them.
fn stacked(top: &Rgba, bottom: &Rgba) -> Rgba {
    let backdrop = backdrop_for(top);
    let mut sheet = Rgba::new(
        top.width.max(bottom.width),
        top.height + GAP + bottom.height,
    );
    sheet.pixels.fill(SEPARATOR);
    sheet.paste(&over(top, backdrop), 0, 0);
    sheet.paste(&over(bottom, backdrop), 0, top.height + GAP);
    sheet
}

/// Dark behind bright text, light behind dark text.
fn backdrop_for(image: &Rgba) -> [u8; 3] {
    let (mut sum, mut weight) = (0.0, 0.0);
    for &[red, green, blue, alpha] in &image.pixels {
        let alpha = f64::from(alpha) / 255.0;
        sum += alpha * (f64::from(red) + f64::from(green) + f64::from(blue)) / 3.0;
        weight += alpha;
    }
    if weight == 0.0 || sum / weight > 150.0 {
        DARK
    } else {
        LIGHT
    }
}

fn over(image: &Rgba, backdrop: [u8; 3]) -> Rgba {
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
                blend(red, backdrop[0]),
                blend(green, backdrop[1]),
                blend(blue, backdrop[2]),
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
