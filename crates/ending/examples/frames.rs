//! Writes frames of the rebuilt ending movie as PNGs, for checking the timeline against
//! `ed00.mp4` without an encode.
//!
//! `cargo run --release -p ending --example frames OUT_DIR FRAME...` with `CLANNADVITA_VITA_DIR`
//! and `CLANNADVITA_STEAM_DIR` set. Frames show story CGs: keep them away from spoiler-free
//! review folders.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use images::SteamArt;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let vita =
        PathBuf::from(std::env::var_os("CLANNADVITA_VITA_DIR").ok_or("set CLANNADVITA_VITA_DIR")?);
    let steam = PathBuf::from(
        std::env::var_os("CLANNADVITA_STEAM_DIR").ok_or("set CLANNADVITA_STEAM_DIR")?,
    );
    let mut args = std::env::args_os().skip(1);
    let out = PathBuf::from(args.next().ok_or("give an output folder")?);
    let frames = args
        .map(|arg| arg.to_string_lossy().parse::<usize>())
        .collect::<Result<Vec<_>, _>>()?;
    std::fs::create_dir_all(&out)?;
    let credits = ending::render_credits(&vita, &translation::Translation::english()?.credits)?;
    let movie = ending::Movie::new(&SteamArt::new(&steam, BTreeMap::new()), &credits)?;
    let (width, height) = ending::FRAME_SIZE;
    let mut rgb = vec![0; usize::from(width) * usize::from(height) * 3];
    for index in frames {
        movie.draw(index, &mut rgb);
        let mut encoder = png::Encoder::new(
            BufWriter::new(File::create(out.join(format!("{index:05}.png")))?),
            u32::from(width),
            u32::from(height),
        );
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&rgb)?;
    }
    Ok(())
}
