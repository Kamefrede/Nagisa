//! Golden tests against the Steam release's `Seen.txt` and `Gameexe.ini`.
//!
//! They run only when `CLANNADVITA_STEAM_DIR` names the Steam CLANNAD folder. Game data never
//! enters the repo.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use reallive::{Item, Seen, Segment, names};

const STEAM: &str = "CLANNADVITA_STEAM_DIR";
const SCENE_COUNT: usize = 235;
const NAME_COUNT: usize = 176;
const ENTRY_COUNT: usize = 95;
const TITLE_COUNT: usize = 218;

fn steam_dir() -> Option<PathBuf> {
    let dir = std::env::var_os(STEAM).map(PathBuf::from);
    if dir.is_none() {
        eprintln!("skipped: set {STEAM} to run this golden test");
    }
    dir
}

#[test]
fn every_scene_walks_to_its_end() {
    let Some(dir) = steam_dir() else {
        return;
    };
    let seen = Seen::new(fs::read(dir.join("Seen.txt")).expect("Seen.txt")).unwrap();
    let numbers: Vec<_> = seen.scene_numbers().collect();
    assert_eq!(numbers.len(), SCENE_COUNT);
    let (mut lines, mut voiced, mut tagged, mut choices, mut calls) = (0, 0, 0, 0, 0);
    let mut koes = BTreeSet::new();
    let mut titles = 0;
    for number in numbers {
        let scene = seen.scene(number).unwrap().expect("listed scene");
        titles += scene
            .titles()
            .unwrap_or_else(|error| panic!("{error}"))
            .len();
        for item in scene.items().unwrap_or_else(|error| panic!("{error}")) {
            match item {
                Item::Line(line) => {
                    lines += 1;
                    tagged += usize::from(line.speaker.is_some());
                    calls += line
                        .segments
                        .iter()
                        .filter(|segment| matches!(segment, Segment::Call { .. }))
                        .count();
                    if let Some(koe) = line.koe {
                        voiced += 1;
                        koes.insert(koe);
                    }
                }
                Item::Choice(choice) => {
                    choices += 1;
                    assert!(!choice.options.is_empty(), "scene {number}");
                }
            }
        }
    }
    eprintln!(
        "{lines} lines, {voiced} voiced ({} distinct voices), {tagged} with a speaker, \
         {choices} choices, {calls} inline calls",
        koes.len()
    );
    assert!(lines > 90_000, "{lines} lines");
    assert!(koes.len() > 42_000, "{} voices", koes.len());
    assert!(choices > 300, "{choices} choices");
    assert_eq!(titles, TITLE_COUNT);
}

#[test]
fn gameexe_names_every_speaker() {
    let Some(dir) = steam_dir() else {
        return;
    };
    let pairs = names(&fs::read(dir.join("Gameexe.ini")).expect("Gameexe.ini"));
    assert_eq!(pairs.len(), NAME_COUNT);
    assert!(
        pairs
            .iter()
            .all(|(jp, en)| !jp.is_empty() && !en.is_empty())
    );
}

#[test]
fn dangopedia_has_every_entry() {
    let Some(dir) = steam_dir() else {
        return;
    };
    let dbs = fs::read(dir.join("dat/dangopedia.dbs")).expect("dangopedia.dbs");
    let entries = reallive::dangopedia(&dbs).unwrap();
    assert_eq!(entries.len(), ENTRY_COUNT);
    assert!(entries.iter().zip(0..).all(|(entry, id)| entry.id == id));
    assert!(entries.iter().all(|entry| !entry.term.is_empty()));
    let described = entries.iter().filter(|entry| !entry.description.is_empty());
    assert_eq!(described.count(), ENTRY_COUNT);

    // Scene 9820 defines the same terms once each in the same order. It adds one the database
    // lacks in the middle, and one for unknown IDs at the end.
    let seen = Seen::new(fs::read(dir.join("Seen.txt")).expect("Seen.txt")).unwrap();
    let scene = seen.scene(9820).unwrap().expect("the Dangopedia's scene");
    let definitions = scene.definitions().unwrap();
    assert_eq!(definitions.len(), ENTRY_COUNT + 2);
    let defined: Vec<&String> = definitions
        .iter()
        .map(|(term, _)| term)
        .filter(|term| entries.iter().any(|entry| entry.term == **term))
        .collect();
    let terms: Vec<&String> = entries.iter().map(|entry| &entry.term).collect();
    assert_eq!(defined, terms);
}
