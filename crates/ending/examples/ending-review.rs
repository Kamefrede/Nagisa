//! Writes before-and-after review sheets of the staff-roll sheets and title cards.
//!
//! `cargo run --release -p ending --example ending-review [OUT_DIR]` with `CLANNADVITA_VITA_DIR` set.
//! The default output is `~/.cache/clannadvita/review/credits`. Each pair shows the original
//! Vita image on the left and the English one on the right, over white. The movie roll's first
//! sheet lists cast members who appear late in the story, so its pair goes under `story/`.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use ending::{CARDS, Rgba};

const SEPARATOR: [u8; 4] = [120, 120, 120, 255];
const GAP: usize = 8;
/// The movie roll's first sheet, whose cast list names late-story characters.
const STORY: [u32; 1] = [0x017_6af2];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let vita =
        PathBuf::from(std::env::var_os("CLANNADVITA_VITA_DIR").ok_or("set CLANNADVITA_VITA_DIR")?);
    let out = std::env::args_os().nth(1).map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".cache/clannadvita/review/credits")
        },
        PathBuf::from,
    );
    let credits = ending::render_credits(&vita, &translation::Translation::english()?.credits)?;
    std::fs::create_dir_all(out.join("story"))?;

    let card_ids: Vec<u32> = CARDS.iter().map(|(_, id)| *id).collect();
    let mut cards = Vec::new();
    for item in &credits.images {
        let pair = side_by_side(&rgba(&item.original), &rgba(&item.image));
        if card_ids.contains(&item.id) {
            cards.push(pair);
            continue;
        }
        let dir = if STORY.contains(&item.id) {
            out.join("story")
        } else {
            out.clone()
        };
        write_png(&dir.join(format!("sheet_{:07x}.png", item.id)), &pair)?;
    }
    write_png(&out.join("cards.png"), &magnify(&stack(&cards), 3))?;
    println!(
        "{} images at line pitch {}, sheets in {}",
        credits.images.len(),
        credits.pitch,
        out.display()
    );
    Ok(())
}

fn rgba(image: &pt2::Image) -> Rgba {
    Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.to_rgba(),
    )
}

fn side_by_side(left: &Rgba, right: &Rgba) -> Rgba {
    let mut pair = Rgba::new(
        left.width + GAP + right.width,
        left.height.max(right.height),
    );
    pair.pixels.fill(SEPARATOR);
    pair.paste(&on_white(left), 0, 0);
    pair.paste(&on_white(right), left.width + GAP, 0);
    pair
}

fn stack(images: &[Rgba]) -> Rgba {
    let width = images.iter().map(|image| image.width).max().unwrap_or(1);
    let height = images.iter().map(|image| image.height + GAP).sum();
    let mut sheet = Rgba::new(width, height);
    sheet.pixels.fill(SEPARATOR);
    let mut y = 0;
    for image in images {
        sheet.paste(image, 0, y);
        y += image.height + GAP;
    }
    sheet
}

fn magnify(image: &Rgba, factor: usize) -> Rgba {
    let mut big = Rgba::new(image.width * factor, image.height * factor);
    for (index, pixel) in big.pixels.iter_mut().enumerate() {
        let (x, y) = (index % big.width / factor, index / big.width / factor);
        *pixel = image.pixels[y * image.width + x];
    }
    big
}

fn on_white(image: &Rgba) -> Rgba {
    let pixels = image
        .pixels
        .iter()
        .map(|&[red, green, blue, alpha]| {
            let blend = |top: u8| {
                let value = u16::from(top) * u16::from(alpha) + 255 * (255 - u16::from(alpha));
                u8::try_from((value + 127) / 255).unwrap_or(u8::MAX)
            };
            [blend(red), blend(green), blend(blue), 255]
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
