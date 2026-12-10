//! Golden tests over every image of imgsys, imgscr and imgcg.
//!
//! `CLANNADVITA_VITA_DIR` names the decrypted `PCSG00415` folder. Without it these tests skip,
//! which is the intended setup on machines without the game. The spike decoder's hashes live in
//! `~/.cache/clannadvita/golden/pt2/` (`gen.py` there), outside the repo. Game data never enters
//! the repo.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread;

use pt2::{Image, Pixels};
use sha2::{Digest, Sha256};
use tblpak::Archive;

const VITA_DIR: &str = "CLANNADVITA_VITA_DIR";
/// Pixel formats of the tiled LZSS codec, which this crate re-encodes as LZW.
const TILED_FORMATS: [u8; 2] = [0x01, 0x02];
/// Entries read at once, to bound memory on imgcg.
const BATCH: usize = 256;

fn vita_dir(test: &str) -> Option<PathBuf> {
    let dir = std::env::var_os(VITA_DIR).map(PathBuf::from);
    if dir.is_none() {
        eprintln!("{test}: skipped, {VITA_DIR} is not set");
    }
    dir
}

/// Runs `check` on every image of an archive on every core and returns the per-image results.
fn for_each_image<R: Send>(
    dir: &Path,
    archive: &str,
    check: impl Fn(u32, &[u8]) -> R + Sync,
) -> Vec<R> {
    let mut archive = Archive::open(&dir.join(format!("{archive}.tbl"))).unwrap();
    let entries = archive.table().in_storage_order();
    let threads = thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let mut results = Vec::new();
    for batch in entries.chunks(BATCH) {
        let files: Vec<(u32, Vec<u8>)> = batch
            .iter()
            .map(|entry| (entry.id, archive.read_entry(entry).unwrap()))
            .filter(|(_, bytes)| bytes.starts_with(&[2, 1]))
            .collect();
        let per_thread = files.len().div_ceil(threads).max(1);
        let check = &check;
        thread::scope(|scope| {
            let handles: Vec<_> = files
                .chunks(per_thread)
                .map(|slice| {
                    scope.spawn(move || {
                        slice
                            .iter()
                            .map(|(id, bytes)| check(*id, bytes))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            for handle in handles {
                results.extend(handle.join().unwrap());
            }
        });
    }
    results
}

/// Decodes, re-encodes and decodes again. Returns whether the image used the tiled codec and
/// whether the re-encode was byte-identical.
fn round_trip(archive: &str, id: u32, bytes: &[u8]) -> (bool, bool) {
    let image = Image::decode(bytes).unwrap_or_else(|error| panic!("{archive} {id:#x}: {error}"));
    let encoded = image
        .encode()
        .unwrap_or_else(|error| panic!("{archive} {id:#x}: {error}"));
    let tiled = TILED_FORMATS.contains(&bytes[0x0A]);
    let identical = encoded == bytes;
    assert!(
        identical || tiled,
        "{archive} {id:#x}: LZW re-encode differs from the original"
    );
    let decoded = Image::decode(&encoded).unwrap();
    assert!(
        decoded == image,
        "{archive} {id:#x}: decode(encode(x)) != x"
    );
    (tiled, identical)
}

fn round_trips(name: &str, expected_images: usize, expected_tiled: usize) {
    let Some(dir) = vita_dir(name) else { return };
    let results = for_each_image(&dir, name, |id, bytes| round_trip(name, id, bytes));
    let tiled = results.iter().filter(|(tiled, _)| *tiled).count();
    let identical = results.iter().filter(|(_, identical)| *identical).count();
    eprintln!(
        "{name}: {} images, {identical} byte-identical, {tiled} tiled re-encoded as LZW",
        results.len()
    );
    assert_eq!(results.len(), expected_images, "{name}: image count");
    assert_eq!(tiled, expected_tiled, "{name}: tiled image count");
    assert_eq!(identical, expected_images - expected_tiled);
}

#[test]
fn imgsys_images_round_trip() {
    round_trips("imgsys", 122, 47);
}

#[test]
fn imgscr_images_round_trip() {
    round_trips("imgscr", 9, 0);
}

#[test]
fn imgcg_images_round_trip() {
    round_trips("imgcg", 3166, 0);
}

/// `(mode, width, height, sha256)` per image ID, as the spike decoded them.
fn spike_hashes(archive: &str) -> BTreeMap<u32, (String, usize, usize, String)> {
    let path = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join(".cache/clannadvita/golden/pt2")
        .join(format!("{archive}.sha256"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}; generate it with gen.py in the same folder",
            path.display()
        )
    });
    text.lines()
        .map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            (
                u32::from_str_radix(fields[0], 16).unwrap(),
                (
                    fields[1].to_owned(),
                    fields[2].parse().unwrap(),
                    fields[3].parse().unwrap(),
                    fields[4].to_owned(),
                ),
            )
        })
        .collect()
}

/// The spike emits RGB for 0xA8, RGBA otherwise, and crops tiled images to the image size.
fn spike_view(image: &Image, tiled: bool) -> (&'static str, usize, usize, Vec<u8>) {
    let width = usize::from(image.width);
    if let Pixels::Rgb(bytes) = &image.pixels {
        return ("RGB", width, usize::from(image.height), bytes.clone());
    }
    let rgba = image.to_rgba();
    if !tiled {
        return ("RGBA", width, usize::from(image.height), rgba);
    }
    let (crop_width, crop_height) = (
        usize::from(image.image_width),
        usize::from(image.image_height),
    );
    let cropped = rgba
        .chunks_exact(width * 4)
        .take(crop_height)
        .flat_map(|row| &row[..crop_width * 4])
        .copied()
        .collect();
    ("RGBA", crop_width, crop_height, cropped)
}

fn matches_the_spike(name: &str) {
    let Some(dir) = vita_dir(name) else { return };
    let expected = spike_hashes(name);
    let checked = for_each_image(&dir, name, |id, bytes| {
        let Some((mode, width, height, hash)) = expected.get(&id) else {
            return false;
        };
        let image = Image::decode(bytes).unwrap();
        let (actual_mode, actual_width, actual_height, pixels) =
            spike_view(&image, TILED_FORMATS.contains(&bytes[0x0A]));
        let digest: String = Sha256::digest(&pixels)
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 0xF])
            .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
            .collect();
        assert_eq!(
            (actual_mode, actual_width, actual_height, digest.as_str()),
            (mode.as_str(), *width, *height, hash.as_str()),
            "{name} {id:#x}: pixels differ from the spike"
        );
        true
    });
    let count = checked.iter().filter(|checked| **checked).count();
    eprintln!("{name}: {count} images match the spike decoder");
    assert_eq!(
        count,
        expected.len(),
        "{name}: every spike hash was checked"
    );
}

#[test]
fn imgsys_decodes_like_the_spike() {
    matches_the_spike("imgsys");
}

#[test]
fn imgscr_decodes_like_the_spike() {
    matches_the_spike("imgscr");
}

#[test]
fn imgcg_sample_decodes_like_the_spike() {
    matches_the_spike("imgcg");
}
