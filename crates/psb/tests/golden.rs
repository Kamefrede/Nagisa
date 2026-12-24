//! Golden tests against the 234 scripts of the original Vita `imgscr` archive.
//!
//! They run only when `CLANNADVITA_SCRIPTS_DIR` names a directory holding those scripts, unpacked
//! from that archive, for example with the `tblpak` crate. Game data never enters the repo.

use std::fs;
use std::path::PathBuf;

use psb::{Instruction, Script, SjisString};

const SCRIPTS: &str = "CLANNADVITA_SCRIPTS_DIR";
const SCRIPT_COUNT: usize = 234;

/// Every `.psb` file in the fixture directory, by file name.
fn scripts() -> Option<Vec<(String, Vec<u8>)>> {
    let Some(dir) = std::env::var_os(SCRIPTS).map(PathBuf::from) else {
        eprintln!("skipped: set {SCRIPTS} to run this golden test");
        return None;
    };
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "psb"))
        .map(|path| {
            let name = path
                .file_name()
                .expect("file name")
                .to_string_lossy()
                .into_owned();
            (name, fs::read(&path).expect("readable fixture"))
        })
        .collect();
    files.sort();
    assert_eq!(files.len(), SCRIPT_COUNT, "{}", dir.display());
    Some(files)
}

fn parse(name: &str, bytes: &[u8]) -> Script {
    Script::parse(bytes).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn encode(name: &str, script: &Script) -> Vec<u8> {
    script
        .to_bytes()
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn every_script_round_trips() {
    let Some(scripts) = scripts() else {
        return;
    };
    for (name, bytes) in &scripts {
        assert!(
            encode(name, &parse(name, bytes)) == *bytes,
            "{name} changed"
        );
    }
}

/// Lengthens every string, so every label after the first string moves. Labels are numbered in
/// code order, so the relocated script parses back to the edited one exactly when every entry
/// point and jump still lands on the instruction its label marked.
#[test]
fn lengthened_strings_keep_every_label() {
    let Some(scripts) = scripts() else {
        return;
    };
    let mut grown = 0;
    for (name, bytes) in &scripts {
        let mut script = parse(name, bytes);
        for instruction in &mut script.instructions {
            if let Instruction::Str(string) = instruction {
                *string = SjisString::encode(&(string.decode() + " (padding)"))
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
            }
        }
        let relocated = encode(name, &script);
        assert_eq!(parse(name, &relocated), script, "{name} moved a label");
        if relocated.len() > bytes.len() {
            grown += 1;
        }
    }
    eprintln!("{grown} of {SCRIPT_COUNT} scripts have strings and grew");
    assert!(grown > SCRIPT_COUNT - 10, "only {grown} scripts grew");
}

#[test]
fn messages_read_and_rewrite() {
    let Some(scripts) = scripts() else {
        return;
    };
    let sjis = |text: &str| SjisString::encode(text).expect("ASCII");
    let mut total = 0;
    let mut voiced = 0;
    for (name, bytes) in &scripts {
        let mut script = parse(name, bytes);
        let messages = script.messages();
        total += messages.len();
        voiced += messages
            .iter()
            .filter(|message| message.voice.is_some())
            .count();
        for message in &messages {
            assert!(message.id < script.message_count, "{name}: {}", message.id);
            script
                .set_text(message.at, sjis(&format!(r"Line {}.\fMore.", message.id)))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            script
                .set_speaker(message.at, sjis("Tomoya"))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        let rewritten = parse(name, &encode(name, &script)).messages();
        assert_eq!(rewritten.len(), messages.len(), "{name}");
        for (before, after) in messages.iter().zip(&rewritten) {
            assert_eq!(after.text, format!(r"Line {}.\fMore.", before.id));
            assert_eq!(after.speaker, "Tomoya");
            assert_eq!(after.voice, before.voice);
        }
    }
    assert!(total > 100_000, "{total} messages");
    assert!(voiced > 40_000, "{voiced} voiced messages");
}
