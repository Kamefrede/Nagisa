//! Golden tests: align every Vita script with the Steam release and check the coverage, then
//! write the English into every story script.
//!
//! They run only when `CLANNADVITA_VITA_DIR` (the decrypted `PCSG00415` folder, holding
//! `imgscr.tbl`) and `CLANNADVITA_STEAM_DIR` (the Steam CLANNAD folder) are set. When
//! `CLANNADVITA_ALIGN_DUMP` names a directory, the alignment test also writes one TSV per script
//! there, with both texts side by side, plus `summary.tsv`. `CLANNADVITA_TEXT_OUT` and
//! `CLANNADVITA_REVIEW_DIR` make the insertion test write the repacked `imgscr` and the override
//! review. Game data never enters the repo.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use psb::{Instruction, Script, SjisString};
use reallive::{Item, Segment};
use translation::Translation;

use super::align::TEST_SCRIPTS;
use super::align::{
    Entry, Evidence, Kind, Steam, SteamRef, Target, Unmatched, align_all, voice_koe,
};
use super::english::{TERM_MARK, TERM_MARK_END};
use super::insert::{InsertError, Missing, Report};
use super::labels::{self, SET_LABEL, TITLES};
use super::overrides::MessageRef;
use super::reveal::reveals;
use super::seen::Titles;
use super::speakers::Speakers;
use super::{SCRIPTS, TextError, encode, read_scripts, read_steam};
use crate::archive::repack;
use crate::strings::SPEAKER_JOINER;
use crate::{BuildError, write_text};

const VITA: &str = "CLANNADVITA_VITA_DIR";
const STEAM: &str = "CLANNADVITA_STEAM_DIR";
const DUMP: &str = "CLANNADVITA_ALIGN_DUMP";
const SCRIPT_COUNT: usize = 234;
const TERMS: usize = 446;
/// Save labels that change: all 220 but the 4 blank ones.
const SAVE_LABELS: usize = 216;
/// [`TITLES`] labels that start with a name in `Gameexe.ini`, all but the routes of `有紀寧`
/// and `直幸`.
const NAMED_LABELS: usize = 29;
const HIDE_EVERY: usize = 2;
/// A voice is `#0 'v/<id>' #0 38` right before its message, so its string is 3 instructions up.
const VOICE_STRING_BEFORE: usize = 3;

#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    messages: usize,
    choices: usize,
    menus: usize,
    by_voice: usize,
    by_order: usize,
    variants: usize,
    repeats: usize,
    merged: usize,
    choices_matched: usize,
    vita_only: usize,
    choice: usize,
    system: usize,
    unpaired: usize,
}

impl Tally {
    fn add(&mut self, entry: &Entry) {
        match entry.kind {
            Kind::Message => self.messages += 1,
            Kind::Choice => self.choices += 1,
            Kind::Menu => self.menus += 1,
        }
        match &entry.target {
            Target::Steam { lines, evidence } => {
                if entry.kind == Kind::Choice {
                    self.choices_matched += 1;
                } else {
                    match evidence {
                        Evidence::Voice => self.by_voice += 1,
                        Evidence::Order => self.by_order += 1,
                        Evidence::Variant => self.variants += 1,
                        Evidence::Repeat => self.repeats += 1,
                    }
                }
                if lines.len() > 1 {
                    self.merged += 1;
                }
            }
            Target::Unmatched(Unmatched::VitaOnly) => self.vita_only += 1,
            Target::Unmatched(Unmatched::Choice) => self.choice += 1,
            Target::Unmatched(Unmatched::System) => self.system += 1,
            Target::Unmatched(Unmatched::Unpaired) => self.unpaired += 1,
        }
    }

    fn sum(&mut self, other: &Self) {
        self.messages += other.messages;
        self.choices += other.choices;
        self.menus += other.menus;
        self.by_voice += other.by_voice;
        self.by_order += other.by_order;
        self.variants += other.variants;
        self.repeats += other.repeats;
        self.merged += other.merged;
        self.choices_matched += other.choices_matched;
        self.vita_only += other.vita_only;
        self.choice += other.choice;
        self.system += other.system;
        self.unpaired += other.unpaired;
    }

    const HEADER: &str = "messages\tchoices\tmenus\tby_voice\tby_order\tvariants\trepeats\tmerged\tchoices_matched\tvita_only\tchoice\tsystem\tunpaired";

    fn row(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.messages,
            self.choices,
            self.menus,
            self.by_voice,
            self.by_order,
            self.variants,
            self.repeats,
            self.merged,
            self.choices_matched,
            self.vita_only,
            self.choice,
            self.system,
            self.unpaired
        )
    }
}

fn steam_text(item: Option<&Item>) -> String {
    match item {
        Some(Item::Line(line)) => {
            let mut text = String::new();
            if let Some(speaker) = &line.speaker {
                let _ = write!(text, "【{speaker}】");
            }
            for segment in &line.segments {
                match segment {
                    Segment::Text(part) => text.push_str(part),
                    Segment::Call { scene, entry, args } => {
                        let _ = write!(text, "{{{scene}:{entry}{args:?}}}");
                    }
                    Segment::Wait => text.push_str("{wait}"),
                    Segment::Break => text.push_str("{br}"),
                    Segment::Print => text.push_str("{print}"),
                    Segment::FontSize { sized: true } => text.push_str("{size}"),
                    Segment::FontSize { sized: false } => text.push_str("{/size}"),
                }
            }
            if let Some(koe) = line.koe {
                let _ = write!(text, " <{koe}>");
            }
            text
        }
        Some(Item::Choice(choice)) => format!("CHOICE {}", choice.options.join(" / ")),
        None => String::new(),
    }
}

fn dump_script(dir: &Path, id: u32, script: &Script, entries: &[Entry], steam: &Steam) {
    let mut out = String::new();
    for entry in entries {
        let vita = script.message_at(entry.at).map_or_else(
            || format!("{:?}", entry.kind),
            |message| {
                format!(
                    "【{}】{} <{}>",
                    message.speaker,
                    message.text,
                    message.voice.unwrap_or_default()
                )
            },
        );
        let steam_side = match &entry.target {
            Target::Steam { lines, evidence } => {
                let texts: Vec<_> = lines
                    .iter()
                    .map(|&at| format!("{}:{} {}", at.scene, at.item, steam_text(steam.item(at))))
                    .collect();
                format!("{evidence:?}\t{}", texts.join(" ‖ "))
            }
            Target::Unmatched(why) => format!("{why:?}\t"),
        };
        let _ = writeln!(out, "{}\t{vita}\t{steam_side}", entry.id);
    }
    fs::write(dir.join(format!("{id:07x}.tsv")), out).expect("writable dump");
}

/// The game data every golden test reads.
struct Inputs {
    scripts: Vec<(u32, Script)>,
    steam: Steam,
    /// `Gameexe.ini`'s (Japanese, English) speaker names.
    names: Vec<(String, String)>,
}

/// The Vita scripts and the Steam release, when the game folders are set.
fn inputs() -> Option<Inputs> {
    let (Some(vita_dir), Some(steam_dir)) = (env::var_os(VITA), env::var_os(STEAM)) else {
        eprintln!("skipped: set {VITA} and {STEAM} to run this golden test");
        return None;
    };
    let scripts = read_scripts(Path::new(&vita_dir)).expect("Vita scripts");
    assert_eq!(scripts.len(), SCRIPT_COUNT);
    let english = Translation::english().expect("the shipped translation");
    let (steam, names) =
        read_steam(Path::new(&steam_dir), &english, &mut Vec::new()).expect("Steam scenes");
    Some(Inputs {
        scripts,
        steam,
        names,
    })
}

#[test]
fn every_script_aligns() {
    let Some(Inputs { scripts, steam, .. }) = inputs() else {
        return;
    };
    let aligned = align_all(&scripts, &steam);

    let mut total = Tally::default();
    let mut per_script = BTreeMap::new();
    for (id, entries) in &aligned {
        let mut tally = Tally::default();
        for entry in entries {
            tally.add(entry);
        }
        total.sum(&tally);
        per_script.insert(*id, tally);
    }
    eprintln!("{}\n{}", Tally::HEADER, total.row());

    if let Some(dir) = env::var_os(DUMP).map(PathBuf::from) {
        fs::create_dir_all(&dir).expect("dump directory");
        let mut summary = format!("script\t{}\n", Tally::HEADER);
        for ((id, script), (_, entries)) in scripts.iter().zip(&aligned) {
            dump_script(&dir, *id, script, entries, &steam);
            let _ = writeln!(summary, "{id:07x}\t{}", per_script[id].row());
        }
        let _ = writeln!(summary, "total\t{}", total.row());
        fs::write(dir.join("summary.tsv"), summary).expect("writable summary");
    }

    let taken: HashSet<SteamRef> = aligned
        .iter()
        .flat_map(|(_, entries)| entries)
        .filter_map(|entry| match &entry.target {
            Target::Steam { lines, .. } => Some(lines.iter().copied()),
            Target::Unmatched(_) => None,
        })
        .flatten()
        .collect();
    let mut left_over = String::new();
    let mut steam_tally = String::from("scene\tlines\ttaken\n");
    let (mut lines, mut lines_taken) = (0, 0);
    for (scene, items) in steam.scenes() {
        let (mut scene_lines, mut scene_taken) = (0, 0);
        for (item, line) in items.iter().enumerate() {
            let Item::Line(line) = line else {
                continue;
            };
            assert!(
                !line.segments.is_empty(),
                "Steam {scene}:{item} has no text"
            );
            scene_lines += 1;
            let at = SteamRef { scene, item };
            if taken.contains(&at) {
                scene_taken += 1;
            } else {
                let _ = writeln!(left_over, "{scene}:{item}\t{}", steam_text(steam.item(at)));
            }
        }
        lines += scene_lines;
        lines_taken += scene_taken;
        let _ = writeln!(steam_tally, "{scene}\t{scene_lines}\t{scene_taken}");
    }
    eprintln!("Steam lines taken: {lines_taken} of {lines}");
    if let Some(dir) = env::var_os(DUMP).map(PathBuf::from) {
        fs::write(dir.join("steam-scenes.tsv"), steam_tally).expect("writable dump");
        fs::write(dir.join("steam-left-over.tsv"), left_over).expect("writable dump");
    }

    let matched = total.by_voice + total.by_order + total.variants + total.repeats;
    assert!(
        matched * 1000 >= total.messages * 995,
        "{matched} of {} messages",
        total.messages
    );
    assert!(
        total.vita_only + total.unpaired <= 100,
        "{} story messages without English",
        total.vita_only + total.unpaired
    );
}

/// Every second voiced message loses its voice, so order and cues must place it. It counts as
/// placed right when it lands on the Steam line with the voice it had.
#[test]
fn hidden_voices_land_on_their_lines() {
    let Some(Inputs {
        mut scripts, steam, ..
    }) = inputs()
    else {
        return;
    };
    let mut hidden = Vec::new();
    for (index, (_, script)) in scripts.iter_mut().enumerate() {
        let voiced: Vec<_> = script
            .messages()
            .into_iter()
            .filter_map(|message| Some((message.at, voice_koe(message.voice.as_deref()?)?)))
            .collect();
        for &(at, koe) in voiced.iter().skip(1).step_by(HIDE_EVERY) {
            script.instructions[at - VOICE_STRING_BEFORE] =
                Instruction::Str(SjisString::encode("hidden").expect("ASCII"));
            hidden.push((index, at, koe));
        }
    }
    let aligned = align_all(&scripts, &steam);
    let (mut right, mut wrong, mut unmatched) = (0, 0, 0);
    for (index, at, koe) in hidden {
        let entry = aligned[index]
            .1
            .iter()
            .find(|entry| entry.at == at)
            .expect("hidden message is aligned");
        match &entry.target {
            Target::Steam { lines, .. } => {
                let lands = lines.iter().any(|&line| {
                    matches!(steam.item(line), Some(Item::Line(line)) if line.koe == Some(koe))
                });
                if lands {
                    right += 1;
                } else {
                    wrong += 1;
                }
            }
            Target::Unmatched(_) => unmatched += 1,
        }
    }
    eprintln!("hidden voices: {right} right, {wrong} wrong, {unmatched} unmatched");
    assert!(
        right * 1000 >= (right + wrong + unmatched) * 985,
        "{right} right of {}",
        right + wrong + unmatched
    );
}

/// When set, the insertion test writes the rePatch folder's `PCSG00415` here.
const TEXT_OUT: &str = "CLANNADVITA_TEXT_OUT";
/// When set, the insertion test writes `overrides.md` here, with the Japanese next to the
/// English, and `missing.tsv` when messages lack English.
const REVIEW: &str = "CLANNADVITA_REVIEW_DIR";
/// The game's 32 px gothic font. Its code list says which characters the game can draw.
const FONT: &str = "gothp32.fnt";
/// `u16` width, `u16` height, `u32` glyph count and 8 zero bytes, then the little-endian codes.
const FONT_CODES_AT: usize = 16;
const STORY_CHOICES: usize = 302;
const OVERRIDDEN: usize = 170;
const FROM_STEAM: usize = 102_661;
const MAPPED_REVEALS: usize = 197;
const WHOLE_REVEALS: usize = 45;

fn font_codes(vita: &Path) -> HashSet<u16> {
    let font = fs::read(vita.join(FONT)).expect("font");
    let count = u32::from_le_bytes(font[4..8].try_into().expect("4 bytes")) as usize;
    font[FONT_CODES_AT..FONT_CODES_AT + count * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&code| u16::from_le_bytes(code))
        .collect()
}

/// The Shift-JIS codes of a string: single bytes, or lead byte and trail byte.
fn sjis_codes(bytes: &[u8]) -> Vec<u16> {
    let mut codes = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let lead = bytes[at];
        if matches!(lead, 0x81..=0x9F | 0xE0..=0xFC) && at + 1 < bytes.len() {
            codes.push(u16::from_be_bytes([lead, bytes[at + 1]]));
            at += 2;
        } else {
            codes.push(u16::from(lead));
            at += 1;
        }
    }
    codes
}

/// Kana and kanji. The placeholders' full-width letters and marks are not Japanese text.
fn is_japanese(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}')
}

fn write_review(dir: &Path, report: &Report) {
    let mut out = String::from(
        "# Vita-only messages: Japanese and their English\n\n\
         Story spoilers. Generated by the builder's insertion golden test.\n",
    );
    for overridden in &report.overridden {
        let (script, message) = overridden.at;
        let _ = write!(
            out,
            "\n## {script:07x} {message}\n\n- Speaker: {}\n- JP: {}\n- EN: {}\n",
            if overridden.speaker.is_empty() {
                "(narration)"
            } else {
                &overridden.speaker
            },
            overridden.japanese,
            overridden.english
        );
    }
    fs::create_dir_all(dir).expect("review directory");
    fs::write(dir.join("overrides.md"), out).expect("writable review");
}

fn write_missing(dir: &Path, missing: &[Missing]) {
    let mut out = String::new();
    for item in missing {
        let _ = writeln!(
            out,
            "{:07x}\t{}\t{}\t{}",
            item.at.0, item.at.1, item.speaker, item.japanese
        );
    }
    fs::create_dir_all(dir).expect("review directory");
    fs::write(dir.join("missing.tsv"), out).expect("writable missing list");
}

/// Checks that every script re-encodes, that the game's font draws every string, and that no
/// story message is left in Japanese or empty. Returns how often each non-ASCII character
/// appears in the English messages.
fn check_scripts(
    scripts: &[(u32, Script)],
    aligned: &[(u32, Vec<Entry>)],
    font: &HashSet<u16>,
) -> BTreeMap<char, usize> {
    let system: HashSet<(u32, u32)> = aligned
        .iter()
        .flat_map(|(id, entries)| entries.iter().map(move |entry| (*id, entry)))
        .filter(|(_, entry)| entry.target == Target::Unmatched(Unmatched::System))
        .map(|(id, entry)| (id, entry.id))
        .collect();
    let mut symbols: BTreeMap<char, usize> = BTreeMap::new();
    for (id, script) in scripts {
        let bytes = script.to_bytes().expect("encodable script");
        let reparsed = Script::parse(&bytes).expect("reparsable script");
        assert_eq!(reparsed.messages(), script.messages(), "{id:#x}");
        for instruction in &script.instructions {
            let Instruction::Str(string) = instruction else {
                continue;
            };
            // Control characters such as the tab in a route label are never drawn.
            for code in sjis_codes(string.as_bytes()) {
                assert!(
                    code < 0x20 || font.contains(&code),
                    "{id:#x}: {code:#x} has no glyph in {:?}",
                    string.decode()
                );
            }
        }
        for pair in script.instructions.windows(2) {
            if let [Instruction::Str(label), Instruction::Op(SET_LABEL)] = pair {
                assert!(
                    !label.decode().chars().any(is_japanese),
                    "{id:#x}: the save label {:?} is still Japanese",
                    label.decode()
                );
            }
        }
        if TEST_SCRIPTS.contains(id) {
            continue;
        }
        for message in script.messages() {
            if system.contains(&(*id, message.id)) {
                continue;
            }
            assert!(
                !message.text.chars().any(is_japanese),
                "{id:#x} message {} is still Japanese",
                message.id
            );
            assert!(
                !message.text.trim().is_empty(),
                "{id:#x} message {} has no English",
                message.id
            );
            check_reveals(*id, script, &message);
            if message.text.chars().any(|ch| ch.is_ascii_alphabetic()) {
                for ch in message.text.chars().filter(|ch| !ch.is_ascii()) {
                    *symbols.entry(ch).or_default() += 1;
                }
            }
        }
    }
    symbols
}

/// A partial reveal names one segment per `\f`-delimited part of the English, or shows the
/// whole text with a single `#-1`, so no part of the text is left unshown.
fn check_reveals(id: u32, script: &Script, message: &psb::Message) {
    let reveals = reveals(script, message.at);
    if reveals.is_empty() {
        return;
    }
    let segments: Vec<i32> = reveals
        .iter()
        .map(|&at| match script.instructions[at - 2] {
            Instruction::Int(segment) => segment,
            _ => unreachable!("reveals only returns literal segments"),
        })
        .collect();
    let parts = message.text.matches(r"\f").count() + 1;
    let expected: Vec<i32> = (0..).take(parts).collect();
    assert!(
        segments == [-1] || segments == expected,
        "{id:#x} message {}: segments {segments:?} for {parts} parts",
        message.id
    );
}

/// Catches a [`TITLES`] entry that points at the wrong `title()` call: a label that starts with
/// a character's Japanese name must name them in English as `Gameexe.ini` does.
fn check_label_titles(titles: &Titles, speakers: &Speakers, translation: &Translation) {
    let mut checked = 0;
    for (_, japanese, ..) in TITLES {
        let english = labels::label(japanese, titles, translation)
            .expect("the translation has every weekday")
            .unwrap_or_else(|| panic!("no Steam title for the save label {japanese:?}"))
            .text;
        let name = japanese
            .char_indices()
            .skip(1)
            .map(|(end, _)| &japanese[..end])
            .chain([japanese])
            .find_map(|prefix| speakers.english(prefix));
        if let Some(name) = name {
            assert!(
                english.contains(&name),
                "{japanese}: {english:?} lacks {name:?}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, NAMED_LABELS);
}

/// Every term naming an entry is marked in its message and names an entry of the player's
/// `dangopedia.dbs`.
fn check_terms(scripts: &[(u32, Script)], report: &Report) {
    let steam = PathBuf::from(env::var_os(STEAM).expect("checked by inputs"));
    let dbs = fs::read(steam.join("dat/dangopedia.dbs")).expect("dangopedia.dbs");
    let entries: BTreeSet<i32> = reallive::dangopedia(&dbs)
        .expect("reads dangopedia.dbs")
        .iter()
        .map(|entry| entry.id)
        .collect();
    let mut marks_by_message: BTreeMap<MessageRef, usize> = BTreeMap::new();
    for ((script, message), entry) in &report.terms {
        let Some(entry) = entry else {
            continue;
        };
        assert!(
            entries.contains(entry),
            "entry {entry} is not in the database"
        );
        *marks_by_message.entry((*script, *message)).or_default() += 1;
    }
    let texts: BTreeMap<MessageRef, String> = scripts
        .iter()
        .flat_map(|(id, script)| {
            script
                .messages()
                .into_iter()
                .map(move |message| ((*id, message.id), message.text))
        })
        .collect();
    for (at, count) in &marks_by_message {
        let closes = format!("{TERM_MARK}{TERM_MARK_END}");
        assert_eq!(texts[at].matches(&closes).count(), *count, "{at:x?}");
    }
    let unmarked = report.terms.len() - marks_by_message.values().sum::<usize>();
    let read_flags: usize = report.unlocks.values().map(BTreeSet::len).sum();
    eprintln!(
        "{} terms ({unmarked} without an entry) in {} messages, {} entries unlockable through \
         {read_flags} read flags",
        report.terms.len(),
        marks_by_message.len(),
        report.unlocks.len(),
    );
    assert_eq!(report.terms.len(), TERMS);
}

/// The speaker section lists every name Steam shows, apart from joined speakers, names without a
/// letter and the protagonist's own, which stays a placeholder.
fn check_speaker_names(names: &[(String, String)], translation: &Translation) {
    let listed: BTreeSet<&str> = translation.speakers.ids().collect();
    let shown: BTreeSet<&str> = names
        .iter()
        .flat_map(|(_, english)| {
            if listed.contains(english.as_str()) {
                vec![english.as_str()]
            } else {
                english.split(" & ").collect()
            }
        })
        .filter(|name| *name != "Tomoya" && name.contains(|ch: char| ch.is_ascii_alphabetic()))
        .collect();
    assert_eq!(listed, shown);
}

#[test]
fn english_goes_into_every_story_script() {
    let Some(Inputs {
        scripts,
        steam,
        names,
    }) = inputs()
    else {
        return;
    };
    let review = env::var_os(REVIEW).map(PathBuf::from);
    let aligned = align_all(&scripts, &steam);
    let translation = Translation::english().expect("the shipped translation");
    let joiner = translation.system.get(SPEAKER_JOINER).expect("a joiner");
    let speakers = Speakers::new(&names, &translation.speakers, joiner);
    let vita = PathBuf::from(env::var_os(VITA).expect("checked by inputs"));
    let steam_dir = PathBuf::from(env::var_os(STEAM).expect("checked by inputs"));
    let (scripts, report) = match write_text(&vita, &steam_dir, &translation) {
        Ok(written) => (written.text.scripts, written.text.report),
        Err(BuildError::Text(TextError::Insert(InsertError::MissingOverrides(missing)))) => {
            if let Some(dir) = &review {
                write_missing(dir, &missing);
            }
            panic!("{} messages have no English", missing.len());
        }
        Err(error) => panic!("{error}"),
    };
    eprintln!(
        "{} from Steam, {} overridden, {} choices, {} speaker mismatches, {} terms",
        report.from_steam,
        report.overridden.len(),
        report.choices,
        report.speaker_mismatches,
        report.terms.len()
    );
    eprintln!("skipped choices: {:x?}", report.skipped_choices);
    eprintln!("unmapped speakers: {:?}", report.unmapped_speakers);
    eprintln!("print sizes: {:?}", report.sizings);
    eprintln!(
        "partial reveals: {} mapped, {} whole",
        report.mapped_reveals, report.whole_reveals
    );

    let symbols = check_scripts(&scripts, &aligned, &font_codes(&vita));
    eprintln!("non-ASCII characters in English messages: {symbols:?}");

    assert_eq!(report.choices, STORY_CHOICES);
    assert_eq!(report.skipped_choices, []);
    assert_eq!(report.overridden.len(), OVERRIDDEN);
    assert_eq!(report.from_steam, FROM_STEAM);
    assert_eq!(report.mapped_reveals, MAPPED_REVEALS);
    assert_eq!(report.whole_reveals, WHOLE_REVEALS);
    assert_eq!(report.save_labels.len(), SAVE_LABELS);
    assert!(report.unmapped_speakers.is_empty());
    check_terms(&scripts, &report);
    check_label_titles(steam.titles(), &speakers, &translation);
    check_speaker_names(&names, &translation);

    if let Some(dir) = &review {
        write_review(dir, &report);
    }
    if let Some(out) = env::var_os(TEXT_OUT).map(PathBuf::from) {
        let changed = encode(&scripts).expect("encoded scripts");
        repack(&vita, SCRIPTS, &changed, &out).expect("repacked imgscr");
    }
}
