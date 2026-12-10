//! Golden tests against the decrypted Vita game data.
//!
//! `CLANNADVITA_VITA_DIR` names the decrypted `PCSG00415` folder. Without it these tests skip,
//! which is the intended setup on machines without the game. Game data never enters the repo.

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::PathBuf;

use tblpak::{Archive, Writer};

const VITA_DIR: &str = "CLANNADVITA_VITA_DIR";

fn vita_dir(test: &str) -> Option<PathBuf> {
    let dir = std::env::var_os(VITA_DIR).map(PathBuf::from);
    if dir.is_none() {
        eprintln!("{test}: skipped, {VITA_DIR} is not set");
    }
    dir
}

/// A sink that checks everything written against an existing file, so a 1.7 GB repack needs no
/// scratch space.
struct Compare {
    original: BufReader<File>,
    position: u64,
    buffer: Vec<u8>,
}

impl Write for Compare {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buffer.resize(bytes.len(), 0);
        self.original.read_exact(&mut self.buffer)?;
        if let Some(at) = bytes.iter().zip(&self.buffer).position(|(a, b)| a != b) {
            return Err(io::Error::other(format!(
                "byte {:#x} differs",
                self.position + at as u64
            )));
        }
        self.position += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn repacks_byte_identically(name: &str) {
    let Some(dir) = vita_dir(name) else { return };
    let tbl_path = dir.join(format!("{name}.tbl"));
    let pak_path = dir.join(format!("{name}00.pak"));
    let mut archive = Archive::open(&tbl_path).unwrap();
    let pak_id = archive.table().pak_id;
    let original = File::open(&pak_path).unwrap();
    let pak_len = original.metadata().unwrap().len();
    let sink = Compare {
        original: BufReader::with_capacity(1 << 22, original),
        position: 0,
        buffer: Vec::new(),
    };

    let mut writer = Writer::new(sink, pak_id).unwrap();
    let entries = archive.table().in_storage_order();
    for entry in &entries {
        let data = archive.read_entry(entry).unwrap();
        writer
            .add(entry.id, &data)
            .unwrap_or_else(|error| panic!("{name} {:#x}: {error}", entry.id));
    }
    let (sink, tbl) = writer.finish().unwrap();
    assert_eq!(sink.position, pak_len, "{name}: pak length");
    assert!(tbl == fs::read(&tbl_path).unwrap(), "{name}: tbl differs");
    eprintln!(
        "{name}: {} entries, {pak_len} bytes repacked byte-identically",
        entries.len()
    );
}

#[test]
fn imgscr_repacks_byte_identically() {
    repacks_byte_identically("imgscr");
}

#[test]
fn imgsys_repacks_byte_identically() {
    repacks_byte_identically("imgsys");
}

#[test]
fn imgcg_repacks_byte_identically() {
    repacks_byte_identically("imgcg");
}

#[test]
fn imgpcm_repacks_byte_identically() {
    repacks_byte_identically("imgpcm");
}

#[test]
fn reads_an_entry_by_id() {
    let Some(dir) = vita_dir("reads_an_entry_by_id") else {
        return;
    };
    let mut archive = Archive::open(&dir.join("imgscr.tbl")).unwrap();
    let entries = archive.table().entries().to_vec();
    assert_eq!(entries.len(), 244);
    let scripts = entries
        .iter()
        .filter(|entry| {
            archive
                .read(entry.id)
                .unwrap()
                .starts_with(&[4, 0x18, 1, 0])
        })
        .count();
    assert_eq!(scripts, 234, "imgscr holds 234 .psb scripts");
}
