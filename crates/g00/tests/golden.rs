//! Golden tests over every g00 image of the Steam release.
//!
//! `CLANNADVITA_STEAM_DIR` names the Steam `CLANNAD` folder. Without it these tests skip, which is
//! the intended setup on machines without the game. The spike decoder's hashes live in
//! `~/.cache/clannadvita/golden/g00/` (`gen.py` there), outside the repo. Game data never enters
//! the repo.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::thread;

use g00::G00;
use sha2::{Digest, Sha256};

const STEAM_DIR: &str = "CLANNADVITA_STEAM_DIR";
/// g00 files in the Steam release.
const FILE_COUNT: usize = 3573;

/// Every g00 file with its contents, or `None` when the Steam folder isn't configured.
fn g00_files(test: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let Some(dir) = std::env::var_os(STEAM_DIR).map(PathBuf::from) else {
        eprintln!("{test}: skipped, {STEAM_DIR} is not set");
        return None;
    };
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir.join("g00"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("g00"))
        })
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(&path).unwrap())
        })
        .collect();
    files.sort();
    Some(files)
}

/// Decodes every file on every core and returns `(name, width, height, sha256 of RGBA)`.
fn decode_all(files: &[(String, Vec<u8>)]) -> Vec<(String, u16, u16, String)> {
    let threads = thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let per_thread = files.len().div_ceil(threads).max(1);
    let mut results = Vec::with_capacity(files.len());
    thread::scope(|scope| {
        let handles: Vec<_> = files
            .chunks(per_thread)
            .map(|slice| scope.spawn(move || slice.iter().map(decode_one).collect::<Vec<_>>()))
            .collect();
        for handle in handles {
            results.extend(handle.join().unwrap());
        }
    });
    results
}

fn decode_one((name, bytes): &(String, Vec<u8>)) -> (String, u16, u16, String) {
    let image = G00::decode(bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
    let expected = usize::from(image.width) * usize::from(image.height) * 4;
    assert_eq!(image.rgba.len(), expected, "{name}: canvas size");
    (name.clone(), image.width, image.height, hex(&image.rgba))
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0xF])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

/// `name → (width, height, sha256)` from the spike decoder.
fn spike_hashes() -> BTreeMap<String, (u16, u16, String)> {
    let path = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join(".cache/clannadvita/golden/g00/g00.sha256");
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
                fields[0].to_owned(),
                (
                    fields[1].parse().unwrap(),
                    fields[2].parse().unwrap(),
                    fields[3].to_owned(),
                ),
            )
        })
        .collect()
}

#[test]
fn every_g00_decodes_like_the_spike() {
    let Some(files) = g00_files("every_g00_decodes_like_the_spike") else {
        return;
    };
    assert_eq!(files.len(), FILE_COUNT, "g00 file count");
    let decoded = decode_all(&files);
    let expected = spike_hashes();
    let mut checked = 0;
    for (name, width, height, hash) in &decoded {
        let Some((spike_width, spike_height, spike_hash)) = expected.get(name) else {
            continue;
        };
        assert_eq!(
            (width, height, hash),
            (spike_width, spike_height, spike_hash),
            "{name}: pixels differ from the spike"
        );
        checked += 1;
    }
    eprintln!(
        "{} g00 files decode, {checked} match the spike",
        decoded.len()
    );
    assert_eq!(checked, expected.len(), "every spike hash was checked");
}

/// The Dangopedia art's sheets stack their states in one rectangle. Each region decodes alone
/// like the spike's one-canvas-per-region decoder, whose sheet-sized canvases sit in
/// `~/.cache/clannadvita/dango-look/regions/` as `<name>.<region>.<width>x<height>.rgba`.
#[test]
fn overlapping_regions_decode_alone_like_the_spike() {
    let Some(dir) = std::env::var_os(STEAM_DIR).map(PathBuf::from) else {
        eprintln!(
            "overlapping_regions_decode_alone_like_the_spike: skipped, {STEAM_DIR} is not set"
        );
        return;
    };
    let spike = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join(".cache/clannadvita/dango-look/regions");
    let mut checked = 0;
    for entry in std::fs::read_dir(&spike).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "rgba") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let fields: Vec<&str> = stem.split('.').collect();
        let (name, index) = (fields[0], fields[1].parse::<usize>().unwrap());
        let bytes = std::fs::read(dir.join("g00").join(format!("{name}.g00"))).unwrap();
        let sheet = G00::decode(&bytes).unwrap();
        assert_eq!(
            format!("{}x{}", sheet.width, sheet.height),
            fields[2],
            "{stem}"
        );
        let rect = sheet.regions[index];
        let canvas = std::fs::read(&path).unwrap();
        let expected: Vec<u8> = (rect.y1..=rect.y2)
            .flat_map(|row| {
                let start = (row as usize * usize::from(sheet.width) + rect.x1 as usize) * 4;
                canvas[start..start + (rect.x2 - rect.x1 + 1) as usize * 4].to_vec()
            })
            .collect();
        let region = G00::decode_region(&bytes, index).unwrap();
        assert!(region.rgba == expected, "{stem}: pixels");
        checked += 1;
    }
    assert!(checked > 60, "only {checked} spike regions");
}
