//! Writes before-and-after review images of the opening's name cards.
//!
//! `cargo run --release -p opening --example opening-review [OUT_DIR]` with `CLANNADVITA_STEAM_DIR` set.
//! The default output is `~/.cache/clannadvita/review/opening-cards`:
//!
//! - `cards.png`: each card's band in its hold, the original above the English.
//! - `frame.png`: the first card's whole frame, the original above the English.
//! - `steps/<n>.png`: frames through each card's entry, hold and exit, original left and English
//!   right, at twice the size.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use opening::{HEIGHT, WIDTH};

/// A frame in the middle of each card's hold.
const HOLDS: [usize; 8] = [1340, 1540, 1740, 2730, 2925, 3055, 3145, 3245];
/// Frames through each card, from before its kanji to after its exit.
const STEPS: [&[usize]; 8] = [
    &[
        1288, 1294, 1298, 1302, 1306, 1310, 1340, 1362, 1366, 1370, 1374,
    ],
    &[
        1488, 1494, 1500, 1506, 1512, 1520, 1540, 1556, 1560, 1564, 1568, 1572,
    ],
    &[
        1688, 1694, 1700, 1706, 1712, 1720, 1740, 1762, 1768, 1774, 1780, 1786,
    ],
    &[
        2681, 2686, 2690, 2694, 2698, 2704, 2730, 2750, 2754, 2758, 2762,
    ],
    &[
        2879, 2884, 2888, 2892, 2896, 2902, 2925, 2948, 2951, 2954, 2957,
    ],
    &[
        3002, 3008, 3014, 3020, 3026, 3032, 3055, 3070, 3076, 3082, 3088,
    ],
    &[
        3093, 3098, 3102, 3106, 3110, 3116, 3145, 3164, 3170, 3176, 3182,
    ],
    &[
        3190, 3196, 3200, 3204, 3208, 3212, 3245, 3264, 3270, 3276, 3282,
    ],
];
/// The first card's frame for `frame.png`.
const FIRST: usize = 1340;
const BAND: (usize, usize) = (0, 150);

type Rgb = Vec<u8>;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let steam = PathBuf::from(
        std::env::var_os("CLANNADVITA_STEAM_DIR").ok_or("set CLANNADVITA_STEAM_DIR")?,
    );
    let out = std::env::args_os().nth(1).map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".cache/clannadvita/review/opening-cards")
        },
        PathBuf::from,
    );
    std::fs::create_dir_all(out.join("steps"))?;
    let video = steam.join("mov").join("op00_kfx.wmv");

    let names = opening::names(&steam, &translation::Translation::english()?.opening_cards)?;
    println!("names: {names:?}");
    let mut capture = opening::Capture::new();
    let mut failure = None;
    native::decode_movie(&video, opening::FILTERS, &mut |index, picture| {
        let planes = [
            &picture.planes[0][..],
            &picture.planes[1][..],
            &picture.planes[2][..],
        ];
        if let Err(error) = capture.add(index, planes) {
            failure.get_or_insert(error);
        }
    })?;
    if let Some(error) = failure {
        return Err(error.into());
    }
    let started = std::time::Instant::now();
    let cards = capture.finish(&names)?;
    println!("fitted in {:.1} s", started.elapsed().as_secs_f64());
    for (card, (glyphs, exit)) in cards.strengths().into_iter().enumerate() {
        let show = |values: &[f64]| {
            values
                .iter()
                .map(|v| format!("{v:.2}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        println!("card {card}: first kanji {}", show(&glyphs[0]));
        println!(
            "card {card}: last kanji {}",
            show(glyphs.last().map_or(&[][..], Vec::as_slice))
        );
        println!("card {card}: exit {}", show(exit));
    }

    let wanted: Vec<usize> = HOLDS
        .iter()
        .chain(STEPS.iter().flat_map(|steps| steps.iter()))
        .copied()
        .collect();
    let mut pairs: BTreeMap<usize, (Rgb, Rgb)> = BTreeMap::new();
    let mut failure = None;
    native::decode_movie(&video, opening::FILTERS, &mut |index, picture| {
        if !wanted.contains(&index) {
            return;
        }
        let before = rgb(&picture.planes);
        let mut planes = picture.planes.clone();
        let [luma, blue, red] = &mut planes;
        if let Err(error) = cards.draw(index, [&mut luma[..], &mut blue[..], &mut red[..]]) {
            failure.get_or_insert(error);
        }
        pairs.insert(index, (before, rgb(&planes)));
    })?;
    if let Some(error) = failure {
        return Err(error.into());
    }

    let band = |image: &Rgb| crop(image, WIDTH, BAND.0, BAND.1, 0, WIDTH);
    let mut sheet = Vec::new();
    for index in HOLDS {
        let (before, after) = &pairs[&index];
        sheet.push(band(before));
        sheet.push(band(after));
        sheet.push(vec![255; WIDTH * 3 * 8]);
    }
    let sheet: Rgb = sheet.concat();
    write_png(
        &out.join("cards.png"),
        &sheet,
        WIDTH,
        sheet.len() / (WIDTH * 3),
    )?;

    let (before, after) = &pairs[&FIRST];
    let frame: Rgb = [before.clone(), vec![255; WIDTH * 3 * 8], after.clone()].concat();
    write_png(
        &out.join("frame.png"),
        &frame,
        WIDTH,
        frame.len() / (WIDTH * 3),
    )?;

    write_steps(&out, &pairs)?;
    println!("review images in {}", out.display());
    Ok(())
}

/// Writes `steps/<card>.png`: each card's step frames, original left and English right, at
/// twice the size.
fn write_steps(
    out: &Path,
    pairs: &BTreeMap<usize, (Rgb, Rgb)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let band = |image: &Rgb| crop(image, WIDTH, BAND.0, BAND.1, 0, WIDTH);
    for (card, steps) in STEPS.iter().enumerate() {
        let mut rows = Vec::new();
        for index in *steps {
            let (before, after) = &pairs[index];
            let left = magnify(&band(before), WIDTH, 2);
            let right = magnify(&band(after), WIDTH, 2);
            for line in 0..(BAND.1 - BAND.0) * 2 {
                let span = WIDTH * 2 * 3;
                rows.extend_from_slice(&left[line * span..(line + 1) * span]);
                rows.extend_from_slice(&[255; 8 * 3]);
                rows.extend_from_slice(&right[line * span..(line + 1) * span]);
            }
            rows.extend(std::iter::repeat_n(255, (WIDTH * 4 + 8) * 3 * 4));
        }
        let width = WIDTH * 4 + 8;
        write_png(
            &out.join("steps").join(format!("{card}.png")),
            &rows,
            width,
            rows.len() / (width * 3),
        )?;
    }
    Ok(())
}

/// BT.709 limited range to RGB.
fn rgb(planes: &[Vec<u8>; 3]) -> Rgb {
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 3);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let luma = (f64::from(planes[0][y * WIDTH + x]) - 16.0) * 255.0 / 219.0;
            let chroma = (y / 2) * (WIDTH / 2) + x / 2;
            let blue = (f64::from(planes[1][chroma]) - 128.0) * 255.0 / 224.0;
            let red = (f64::from(planes[2][chroma]) - 128.0) * 255.0 / 224.0;
            for value in [
                1.5748f64.mul_add(red, luma),
                (-0.4681f64).mul_add(red, (-0.1873f64).mul_add(blue, luma)),
                1.8556f64.mul_add(blue, luma),
            ] {
                out.push(images::to_u8(value + 0.5));
            }
        }
    }
    out
}

fn crop(image: &Rgb, width: usize, top: usize, bottom: usize, left: usize, right: usize) -> Rgb {
    (top..bottom)
        .flat_map(|y| {
            image[(y * width + left) * 3..(y * width + right) * 3]
                .iter()
                .copied()
        })
        .collect()
}

fn magnify(image: &Rgb, width: usize, factor: usize) -> Rgb {
    let height = image.len() / (width * 3);
    let mut out = Vec::with_capacity(image.len() * factor * factor);
    for y in 0..height * factor {
        for x in 0..width * factor {
            let source = ((y / factor) * width + x / factor) * 3;
            out.extend_from_slice(&image[source..source + 3]);
        }
    }
    out
}

fn write_png(
    path: &Path,
    rgb: &[u8],
    width: usize,
    height: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        u32::try_from(width)?,
        u32::try_from(height)?,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(rgb)?;
    Ok(())
}
