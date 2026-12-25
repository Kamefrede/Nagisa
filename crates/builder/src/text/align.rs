//! Lining up each Vita script's messages and choices with the Steam release's lines.
//!
//! Most Vita scripts cover one Steam scene, but After Story's long scenes are split over several
//! scripts, and a few scripts take lines from more than one scene. So each script is aligned
//! against every scene its voices point into, as one sequence alignment that may jump between
//! scenes:
//!
//! - Voices are the anchors. A Vita voice `<char><R><sss><kkkk>[A]` plays the same recording as
//!   Steam's koe `(R − 'A')·10⁸ + sss·10⁵ + kkkk·10`, plus 1 for the `A` suffix.
//! - Between anchors, lines pair up in order, scored on speaker agreement, on whether both
//!   sides are voiced, and on cues the translation keeps (`cues`).
//! - One Vita message may show several Steam lines in a row, which the Vita marks with `\f`
//!   (wait for a click inside the message) or `\N`.
//! - Scripts without a single Steam voice take the scene whose speakers and alignment fit best.
//!
//! Afterwards, unmatched messages take a neighbour's or a twin's line where Steam folds them
//! together, and the rest are sorted into the [`Unmatched`] categories, using which Steam lines
//! no script took. `docs/technical.md#alignment` has the method.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;

use psb::{Instruction, Script};
use reallive::{Item, Segment};
use translation::{Place, Problem};

use super::cues::{self, Cues};
use super::seen::{SeenText, Titles};
use super::translated;

/// Ends a choice: `F1[id] 'option' #n ... #count #1 #var 1F`.
const CHOICE_END: u8 = 0x1F;
/// Where a Vita message joins Steam lines: a click inside the message (`\f`), or a hard line
/// break (`\N`), which the gamebook uses between its lines.
const VITA_JOINS: [&str; 2] = [r"\f", r"\N"];
/// The Steam scene whose entry points print names and terms inside a line.
const NAME_SCENE: i32 = 9820;

/// Score of two lines sharing a voice.
const SAME_VOICE: i32 = 40;
/// Score of two lines whose speakers agree, or that are both narration.
const SAME_SPEAKER: i32 = 6;
const OTHER_SPEAKER: i32 = -8;
/// Penalty when only one of two lines is voiced.
const VOICING_DIFFERS: i32 = -4;
const SAME_CHOICE: i32 = 20;
const SAME_OPTION_COUNT: i32 = 10;
/// Penalty for each extra Steam line a Vita message takes.
const MERGE: i32 = 10;
/// Bonus for each extra Steam line that a Vita `\f` or `\N` accounts for.
const MERGE_WAIT: i32 = 8;
/// The most Steam lines one Vita message takes.
const MAX_MERGE: usize = 8;
const SKIP_VITA: i32 = 8;
const SKIP_STEAM: i32 = 8;
/// Penalty for continuing anywhere else in the Steam scenes, such as another scene.
const JUMP: i32 = 25;
const FORBIDDEN: i32 = i32::MIN / 4;
/// Votes a repeat needs: a voice match counts 2, an order match 1.
const REPEAT_VOTES: usize = 2;
/// Archive IDs of developer test scripts: font size and effect tests, a store error, choice
/// menus around lines lifted from many scenes, and an effect-test menu. Every line in them is
/// system text.
pub const TEST_SCRIPTS: [u32; 4] = [0x01D8_6882, 0x0686_2C99, 0x0AE7_0818, 0x0B39_D18C];
/// Scenes tried for a script without voices, ranked by how alike their speakers are.
const UNVOICED_CANDIDATES: usize = 3;
/// The average score per line an unvoiced script needs to take a scene: most speakers agree.
const UNVOICED_MIN_SCORE: i32 = SAME_SPEAKER / 2;

/// A line or choice of a Steam scene: index `item` of [`reallive::Scene::items`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SteamRef {
    pub scene: u16,
    pub item: usize,
}

impl fmt::Display for SteamRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "scene {}, line {}", self.scene, self.item)
    }
}

/// The Steam release's script, with its lines and choices indexed by voice.
///
/// Everything is matched on Steam's own English, which the cues are tuned to. The text to show
/// may come from a translated copy of the script, where it sits in the same place.
#[derive(Debug)]
pub struct Steam {
    original: SeenText,
    translated: Option<SeenText>,
    voices: HashMap<u32, Vec<SteamRef>>,
    /// Speaker names as (Japanese, English), without one-character Japanese names, which occur
    /// inside other words.
    names: Vec<(String, String)>,
}

impl Steam {
    /// Indexes the scenes of Steam's `Seen.txt`. `names` holds `Gameexe.ini`'s (Japanese, English)
    /// speaker names, from [`reallive::names`].
    #[must_use]
    pub fn new(original: SeenText, mut names: Vec<(String, String)>) -> Self {
        names.retain(|(japanese, _)| japanese.chars().nth(1).is_some());
        let mut voices: HashMap<u32, Vec<SteamRef>> = HashMap::new();
        for (&scene, items) in &original.scenes {
            for (item, line) in items.iter().enumerate() {
                if let Item::Line(reallive::Line { koe: Some(koe), .. }) = line {
                    let at = SteamRef { scene, item };
                    voices.entry(*koe).or_default().push(at);
                }
            }
        }
        Self {
            original,
            translated: None,
            voices,
            names,
        }
    }

    /// Shows the text of a translated copy of the script. Scenes whose lines differ from those of
    /// Steam's script stay English, and are the problems returned.
    pub fn translate(&mut self, mut translated: SeenText) -> Vec<Problem> {
        let differing = translated::check(&self.original, &translated);
        for &scene in differing.keys() {
            translated.take_scene(&self.original, scene);
        }
        self.translated = Some(translated);
        differing.into_values().collect()
    }

    /// Where a text of the script shown sits, given its place there and the entry of
    /// `translation.json` that can replace it.
    #[must_use]
    pub fn place(&self, place: &str, own: &str) -> Place {
        if self.translated.is_some() {
            Place::seen(format!("{place} ({own})"))
        } else {
            Place::json(format!("{own} (Steam's {place})"))
        }
    }

    /// The script whose text shows: the translated one when there is one.
    fn shown_script(&self) -> &SeenText {
        self.translated.as_ref().unwrap_or(&self.original)
    }

    #[must_use]
    pub fn titles(&self) -> &Titles {
        &self.shown_script().titles
    }

    /// The name a scene's `SetLocalName` call at `index` sets.
    #[must_use]
    pub fn local_name(&self, scene: u16, index: usize) -> Option<&str> {
        let names = self.shown_script().local_names.get(&scene)?;
        names.get(index).map(String::as_str)
    }

    /// The translated script's term and description of the Dangopedia entry that Steam calls
    /// `term`: those in the place where Steam's own script defines `term`. `None` when they are
    /// still Steam's, since the database that Steam's page reads has a corrected English.
    #[must_use]
    pub fn translated_entry(&self, term: &str) -> Option<&(String, String)> {
        let translated = self.translated.as_ref()?;
        self.original
            .definitions
            .iter()
            .find_map(|(scene, definitions)| {
                let at = definitions.iter().position(|(steams, _)| steams == term)?;
                let entry = translated.definitions.get(scene)?.get(at)?;
                (entry != &definitions[at]).then_some(entry)
            })
    }

    /// The item a reference points at, in Steam's own English.
    #[must_use]
    pub fn item(&self, at: SteamRef) -> Option<&Item> {
        self.original.scenes.get(&at.scene)?.get(at.item)
    }

    /// The item to show for a reference: the translated one when there is one.
    #[must_use]
    pub fn shown(&self, at: SteamRef) -> Option<&Item> {
        self.shown_script().scenes.get(&at.scene)?.get(at.item)
    }

    pub fn scenes(&self) -> impl Iterator<Item = (u16, &[Item])> {
        self.original
            .scenes
            .iter()
            .map(|(&number, items)| (number, items.as_slice()))
    }
}

/// What a Vita `F1` marker starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Message,
    Choice,
    /// Any other `F1` shape: the debug and chapter menus.
    Menu,
}

/// Where a Vita message or choice takes its English from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// One Steam choice, or one or more consecutive Steam lines.
    Steam {
        lines: Vec<SteamRef>,
        evidence: Evidence,
    },
    Unmatched(Unmatched),
}

/// Why a match holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Evidence {
    /// Both play the same voice.
    Voice,
    /// Placed by order between other matches, with agreeing speakers.
    Order,
    /// A second take of the Vita message next to it, voiced with the other form of address.
    /// Steam keeps one line and prints the form through a name call.
    Variant,
    /// The same speaker says the same text in matched messages: the Vita unrolls repeats that
    /// Steam plays from a loop, and short lines recur.
    Repeat,
}

/// Why a Vita message or choice has no Steam counterpart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unmatched {
    /// No Steam line carries its text: the Vita added it, or Steam folded it into a neighbour.
    VitaOnly,
    /// A choice the Steam scenes do not have at that point.
    Choice,
    /// A menu, or a script with no Steam scene at all.
    System,
    /// Steam lines around it are left over, but none pairs up with it.
    Unpaired,
}

/// One Vita message or choice and its English source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Index of the `F1` instruction in [`Script::instructions`].
    pub at: usize,
    pub id: u32,
    pub kind: Kind,
    pub target: Target,
}

/// The Steam koe of a Vita voice ID (without `v/`).
#[must_use]
pub fn voice_koe(voice: &str) -> Option<u32> {
    let (voice, suffix) = match voice.strip_suffix('A') {
        Some(stem) if stem.len() == 9 => (stem, 1),
        _ => (voice, 0),
    };
    let bytes = voice.as_bytes();
    let [character, route, digits @ ..] = bytes else {
        return None;
    };
    if digits.len() != 7
        || !character.is_ascii_uppercase()
        || !route.is_ascii_uppercase()
        || !digits.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> u32 {
        digits[range]
            .iter()
            .fold(0, |sum, digit| sum * 10 + u32::from(digit - b'0'))
    };
    let route = u32::from(route - b'A');
    Some(route * 100_000_000 + number(0..3) * 100_000 + number(3..7) * 10 + suffix)
}

/// What the alignment compares of a line or choice, on either side.
#[derive(Debug, Clone)]
enum Unit {
    Line {
        /// A voice the other side may share. On the Vita side, only voices Steam has.
        koe: Option<u32>,
        voiced: bool,
        speaker: String,
        /// Clicks inside the line: `\f` and `\N` on the Vita, `spause` on Steam.
        waits: usize,
        cues: Cues,
    },
    Choice {
        options: usize,
    },
    Menu,
}

/// The Vita side of one script.
struct Vita {
    entries: Vec<(usize, u32, Kind)>,
    units: Vec<Unit>,
}

fn vita_units(script: &Script, steam: &Steam) -> Vita {
    let mut entries = Vec::new();
    let mut units = Vec::new();
    for (at, instruction) in script.instructions.iter().enumerate() {
        let Instruction::Message(id) = *instruction else {
            continue;
        };
        let (kind, unit) = if let Some(message) = script.message_at(at) {
            let koe = message
                .voice
                .as_deref()
                .and_then(voice_koe)
                .filter(|koe| steam.voices.contains_key(koe));
            let unit = Unit::Line {
                koe,
                voiced: message.voice.is_some(),
                waits: VITA_JOINS
                    .iter()
                    .map(|join| message.text.matches(join).count())
                    .sum(),
                cues: Cues::vita(&message.text, &steam.names),
                speaker: message.speaker,
            };
            (Kind::Message, unit)
        } else if let Some(options) = choice_options(&script.instructions[at + 1..]) {
            (Kind::Choice, Unit::Choice { options })
        } else {
            (Kind::Menu, Unit::Menu)
        };
        entries.push((at, id, kind));
        units.push(unit);
    }
    Vita { entries, units }
}

/// The option count of `'option' #n ... #count #1 #var 1F`, given the instructions after `F1`.
fn choice_options(after: &[Instruction]) -> Option<usize> {
    let mut options = 0;
    for instruction in after {
        match instruction {
            Instruction::Str(_) => options += 1,
            Instruction::Int(_) | Instruction::Ref(_) => {}
            Instruction::Op(CHOICE_END) => return (options > 0).then_some(options),
            _ => return None,
        }
    }
    None
}

fn steam_unit(item: &Item, names: &[(String, String)]) -> Unit {
    match item {
        Item::Line(line) => Unit::Line {
            koe: line.koe,
            voiced: line.koe.is_some(),
            speaker: line.speaker.clone().unwrap_or_default(),
            waits: line
                .segments
                .iter()
                .filter(|segment| matches!(segment, Segment::Wait))
                .count(),
            cues: Cues::steam(&line.plain_text(), names),
        },
        Item::Choice(choice) => Unit::Choice {
            options: choice.options.len(),
        },
    }
}

/// Aligns every script. `scripts` holds each script's archive ID and parsed script.
#[must_use]
pub fn align_all(scripts: &[(u32, Script)], steam: &Steam) -> Vec<(u32, Vec<Entry>)> {
    let mut aligned: Vec<_> = scripts
        .iter()
        .map(|(id, script)| (*id, align_matches(*id, script, steam)))
        .collect();
    attach_repeats(&mut aligned, scripts);
    let taken: HashSet<SteamRef> = aligned
        .iter()
        .flat_map(|(_, entries)| entries)
        .filter_map(|entry| match &entry.target {
            Target::Steam { lines, .. } => Some(lines.iter().copied()),
            Target::Unmatched(_) => None,
        })
        .flatten()
        .collect();
    for (_, entries) in &mut aligned {
        classify_unmatched(entries, steam, &taken);
    }
    aligned
}

/// Steam line runs with their votes.
type Ballot = Vec<(Vec<SteamRef>, usize)>;

/// Gives each unmatched message the Steam lines most often matched to messages with the same
/// speaker and text, the earliest of them on a tie. A voice match counts twice, and a single
/// order match is not enough.
fn attach_repeats(aligned: &mut [(u32, Vec<Entry>)], scripts: &[(u32, Script)]) {
    let said = |script: &Script, entry: &Entry| {
        script
            .message_at(entry.at)
            .map(|message| (message.speaker, message.text))
    };
    let mut votes: HashMap<(String, String), Ballot> = HashMap::new();
    for ((_, script), (_, entries)) in scripts.iter().zip(aligned.iter()) {
        for entry in entries {
            let (Target::Steam { lines, evidence }, Some(key)) =
                (&entry.target, said(script, entry))
            else {
                continue;
            };
            let weight = if *evidence == Evidence::Voice { 2 } else { 1 };
            let tally = votes.entry(key).or_default();
            match tally.iter_mut().find(|(other, _)| other == lines) {
                Some((_, count)) => *count += weight,
                None => tally.push((lines.clone(), weight)),
            }
        }
    }
    for ((_, script), (_, entries)) in scripts.iter().zip(aligned.iter_mut()) {
        for entry in entries.iter_mut() {
            if entry.target != Target::Unmatched(Unmatched::Unpaired) {
                continue;
            }
            let Some(tally) = said(script, entry).and_then(|key| votes.get(&key)) else {
                continue;
            };
            let Some((lines, _)) = tally
                .iter()
                .rev()
                .max_by_key(|(_, count)| *count)
                .filter(|(_, count)| *count >= REPEAT_VOTES)
            else {
                continue;
            };
            entry.target = Target::Steam {
                lines: lines.clone(),
                evidence: Evidence::Repeat,
            };
        }
    }
}

/// Matches one script, leaving every unmatched message as [`Unmatched::Unpaired`] and every
/// unmatched choice as [`Unmatched::Choice`] until [`classify_unmatched`] sorts them.
fn align_matches(id: u32, script: &Script, steam: &Steam) -> Vec<Entry> {
    let vita = vita_units(script, steam);
    let candidates = if TEST_SCRIPTS.contains(&id) {
        Vec::new()
    } else {
        let voiced = candidate_scenes(&vita, steam);
        if voiced.is_empty() {
            unvoiced_scene(&vita.units, steam).into_iter().collect()
        } else {
            voiced
        }
    };
    let (steam_refs, steam_units) = steam_side(&candidates, steam);
    let (_, matches) = Aligner {
        vita: &vita.units,
        steam: &steam_units,
    }
    .run();
    let no_scene = candidates.is_empty();
    let mut entries: Vec<Entry> = vita
        .entries
        .iter()
        .zip(matches)
        .zip(&vita.units)
        .map(|((&(at, id, kind), matched), unit)| {
            let unmatched = || {
                Target::Unmatched(match kind {
                    Kind::Menu => Unmatched::System,
                    _ if no_scene => Unmatched::System,
                    Kind::Choice => Unmatched::Choice,
                    Kind::Message => Unmatched::Unpaired,
                })
            };
            let target = matched.map_or_else(unmatched, |range| {
                let lines = steam_refs[range.clone()].to_vec();
                let evidence = if shares_voice(unit, &steam_units[range]) {
                    Evidence::Voice
                } else {
                    Evidence::Order
                };
                Target::Steam { lines, evidence }
            });
            Entry {
                at,
                id,
                kind,
                target,
            }
        })
        .collect();
    attach_variants(&mut entries, &vita.units, steam);
    move_folded_voices(&mut entries, &vita.units, steam);
    entries
}

/// Steam sometimes drops a short spoken line and plays its voice on the next line, narration
/// or another speaker's. The voice then pairs the spoken Vita message with that line, and the
/// next Vita message, which has the Steam line's speaker, is left over: it takes the Steam line
/// instead, and the spoken line has no English.
fn move_folded_voices(entries: &mut [Entry], units: &[Unit], steam: &Steam) {
    for index in 1..entries.len() {
        let Target::Steam {
            lines,
            evidence: Evidence::Voice,
        } = &entries[index - 1].target
        else {
            continue;
        };
        let [at] = lines.as_slice() else {
            continue;
        };
        let Some(Item::Line(line)) = steam.item(*at) else {
            continue;
        };
        let steam_speaker = line.speaker.as_deref().unwrap_or_default();
        let speaker_of = |unit: &Unit| match unit {
            Unit::Line { speaker, .. } => Some(speaker.clone()),
            _ => None,
        };
        let folded = speaker_of(&units[index - 1]).is_some_and(|speaker| speaker != steam_speaker)
            && entries[index].target == Target::Unmatched(Unmatched::Unpaired)
            && speaker_of(&units[index]).is_some_and(|speaker| speaker == steam_speaker);
        if folded {
            entries[index].target = Target::Steam {
                lines: lines.clone(),
                evidence: Evidence::Order,
            };
            entries[index - 1].target = Target::Unmatched(Unmatched::Unpaired);
        }
    }
}

/// Gives an unmatched voiced message its neighbour's Steam line when both have the same
/// speaker and that line prints a name through a call: the Vita voices both forms of address
/// (`＊Ａさん`, `＊Ｂくん`) as separate messages behind a branch.
fn attach_variants(entries: &mut [Entry], units: &[Unit], steam: &Steam) {
    let calls_name = |lines: &[SteamRef]| {
        lines.iter().any(|&at| {
            matches!(steam.item(at), Some(Item::Line(line)) if line.segments.iter().any(
                |segment| matches!(segment, Segment::Call { scene: NAME_SCENE, .. })
            ))
        })
    };
    for index in 0..entries.len() {
        if entries[index].target != Target::Unmatched(Unmatched::Unpaired) {
            continue;
        }
        let Unit::Line {
            voiced: true,
            speaker,
            ..
        } = &units[index]
        else {
            continue;
        };
        let sibling = [index.checked_sub(1), Some(index + 1)]
            .into_iter()
            .flatten()
            .find_map(|other| {
                let Unit::Line {
                    speaker: other_speaker,
                    ..
                } = units.get(other)?
                else {
                    return None;
                };
                let Target::Steam { lines, .. } = &entries.get(other)?.target else {
                    return None;
                };
                (other_speaker == speaker && calls_name(lines)).then(|| lines.clone())
            });
        if let Some(lines) = sibling {
            entries[index].target = Target::Steam {
                lines,
                evidence: Evidence::Variant,
            };
        }
    }
}

/// The Steam items of these scene ranges, back to back.
fn steam_side(candidates: &[(u16, Range<usize>)], steam: &Steam) -> (Vec<SteamRef>, Vec<Unit>) {
    let refs: Vec<SteamRef> = candidates
        .iter()
        .flat_map(|&(scene, ref range)| range.clone().map(move |item| SteamRef { scene, item }))
        .collect();
    let units = refs
        .iter()
        .filter_map(|&at| steam.item(at).map(|item| steam_unit(item, &steam.names)))
        .collect();
    (refs, units)
}

/// For a script without a single Steam voice: the scene whose speakers are most alike and that
/// then aligns best, when it aligns well enough.
fn unvoiced_scene(vita: &[Unit], steam: &Steam) -> Option<(u16, Range<usize>)> {
    let lines = vita
        .iter()
        .filter(|unit| matches!(unit, Unit::Line { .. }))
        .count();
    if lines == 0 {
        return None;
    }
    let profile = speaker_profile(vita.iter());
    let mut ranked: Vec<(f64, u16, usize)> = steam
        .scenes()
        .map(|(scene, items)| {
            let units: Vec<Unit> = items
                .iter()
                .map(|item| steam_unit(item, &steam.names))
                .collect();
            (
                cosine(&profile, &speaker_profile(units.iter())),
                scene,
                items.len(),
            )
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranked
        .into_iter()
        .take(UNVOICED_CANDIDATES)
        .map(|(_, scene, len)| {
            let candidate = (scene, 0..len);
            let (_, units) = steam_side(std::slice::from_ref(&candidate), steam);
            let (score, _) = Aligner {
                vita,
                steam: &units,
            }
            .run();
            (score, candidate)
        })
        .max_by_key(|&(score, _)| score)
        .filter(|&(score, _)| {
            score >= UNVOICED_MIN_SCORE * i32::try_from(lines).unwrap_or(i32::MAX)
        })
        .map(|(_, candidate)| candidate)
}

/// How many lines each speaker has, narration included.
fn speaker_profile<'a>(units: impl Iterator<Item = &'a Unit>) -> HashMap<&'a str, f64> {
    let mut profile = HashMap::new();
    for unit in units {
        if let Unit::Line { speaker, .. } = unit {
            *profile.entry(speaker.as_str()).or_default() += 1.0;
        }
    }
    profile
}

fn cosine(a: &HashMap<&str, f64>, b: &HashMap<&str, f64>) -> f64 {
    let dot: f64 = a
        .iter()
        .filter_map(|(speaker, count)| Some(count * b.get(speaker)?))
        .sum();
    let norm = |profile: &HashMap<&str, f64>| {
        profile
            .values()
            .map(|count| count * count)
            .sum::<f64>()
            .sqrt()
    };
    dot / (norm(a) * norm(b)).max(f64::MIN_POSITIVE)
}

fn shares_voice(vita: &Unit, steam: &[Unit]) -> bool {
    let Unit::Line { koe: Some(koe), .. } = vita else {
        return false;
    };
    steam
        .iter()
        .any(|unit| matches!(unit, Unit::Line { koe: Some(other), .. } if other == koe))
}

/// The scenes the script's voices point into, whole, in order of first use.
fn candidate_scenes(vita: &Vita, steam: &Steam) -> Vec<(u16, Range<usize>)> {
    let mut order: Vec<u16> = Vec::new();
    for unit in &vita.units {
        let Unit::Line { koe: Some(koe), .. } = unit else {
            continue;
        };
        for at in &steam.voices[koe] {
            if !order.contains(&at.scene) {
                order.push(at.scene);
            }
        }
    }
    order
        .into_iter()
        .map(|scene| (scene, 0..steam.original.scenes[&scene].len()))
        .collect()
}

/// After every script is matched, sorts unmatched messages: a run of unmatched Vita messages
/// is [`Unmatched::Unpaired`] when a Steam line that no script took sits next to the matches
/// around it, and [`Unmatched::VitaOnly`] otherwise.
fn classify_unmatched(entries: &mut [Entry], steam: &Steam, taken: &HashSet<SteamRef>) {
    let matched_at = |entry: &Entry| match &entry.target {
        Target::Steam { lines, .. } => Some((*lines.first()?, *lines.last()?)),
        Target::Unmatched(_) => None,
    };
    let left_over = |at: SteamRef| {
        !taken.contains(&at)
            && matches!(steam.item(at), Some(Item::Line(line)) if !line.segments.is_empty())
    };
    let mut start = 0;
    while start < entries.len() {
        if !matches!(
            entries[start].target,
            Target::Unmatched(Unmatched::Unpaired)
        ) {
            start += 1;
            continue;
        }
        let end = (start..entries.len())
            .find(|&index| matched_at(&entries[index]).is_some())
            .unwrap_or(entries.len());
        let before = entries[..start]
            .iter()
            .rev()
            .find_map(matched_at)
            .map(|(_, last)| last);
        let after = entries[end..]
            .iter()
            .find_map(matched_at)
            .map(|(first, _)| first);
        let gap_has_left_over = before.is_some_and(|last| {
            left_over(SteamRef {
                scene: last.scene,
                item: last.item + 1,
            })
        }) || after.is_some_and(|first| {
            first.item > 0
                && left_over(SteamRef {
                    scene: first.scene,
                    item: first.item - 1,
                })
        });
        let category = if gap_has_left_over {
            Unmatched::Unpaired
        } else {
            Unmatched::VitaOnly
        };
        for entry in &mut entries[start..end] {
            if entry.target == Target::Unmatched(Unmatched::Unpaired) {
                entry.target = Target::Unmatched(category);
            }
        }
        start = end;
    }
}

/// How the best alignment reached a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Start,
    SkipVita,
    SkipSteam,
    /// The Vita item took this many Steam items, ending here.
    Match(u8),
    /// The Vita item took this Steam item after a jump from the best cell of the row before.
    Jump,
}

struct Aligner<'a> {
    vita: &'a [Unit],
    steam: &'a [Unit],
}

impl Aligner<'_> {
    /// The best alignment's score, and the Steam items each Vita item takes there, as a range
    /// of indices into `steam`.
    fn run(&self) -> (i32, Vec<Option<Range<usize>>>) {
        let (rows, width) = (self.vita.len() + 1, self.steam.len() + 1);
        let mut steps = vec![Step::Start; rows * width];
        let mut best_in_row = vec![0; rows];
        let mut previous = vec![0; width];
        let mut current = vec![FORBIDDEN; width];
        for i in 1..rows {
            let vita = &self.vita[i - 1];
            let (best_before, best_column) = row_best(&previous);
            best_in_row[i - 1] = best_column;
            current[0] = previous[0] - SKIP_VITA;
            steps[i * width] = Step::SkipVita;
            for j in 1..width {
                let mut best = (previous[j] - SKIP_VITA, Step::SkipVita);
                let mut consider = |score: i32, step: Step| {
                    if score > best.0 {
                        best = (score, step);
                    }
                };
                consider(current[j - 1] - SKIP_STEAM, Step::SkipSteam);
                for (taken, step) in (1..=MAX_MERGE.min(j)).zip(1u8..) {
                    let score = span_score(vita, &self.steam[j - taken..j]);
                    if score == FORBIDDEN {
                        break;
                    }
                    consider(previous[j - taken] + score, Step::Match(step));
                }
                let single = span_score(vita, &self.steam[j - 1..j]);
                if single != FORBIDDEN {
                    consider(best_before - JUMP + single, Step::Jump);
                }
                current[j] = best.0;
                steps[i * width + j] = best.1;
            }
            std::mem::swap(&mut previous, &mut current);
        }
        let mut matches = vec![None; self.vita.len()];
        let (score, last) = row_best(&previous);
        let (mut i, mut j) = (rows - 1, last);
        while i > 0 {
            match steps[i * width + j] {
                Step::Start => break,
                Step::SkipVita => i -= 1,
                Step::SkipSteam => j -= 1,
                Step::Match(taken) => {
                    let taken = usize::from(taken);
                    matches[i - 1] = Some(j - taken..j);
                    i -= 1;
                    j -= taken;
                }
                Step::Jump => {
                    matches[i - 1] = Some(j - 1..j);
                    i -= 1;
                    j = best_in_row[i];
                }
            }
        }
        (score, matches)
    }
}

/// The score of a Vita item taking these consecutive Steam items, or [`FORBIDDEN`].
fn span_score(vita: &Unit, steam: &[Unit]) -> i32 {
    let [first, rest @ ..] = steam else {
        return FORBIDDEN;
    };
    let mut score = pair_score(vita, first);
    if score == FORBIDDEN {
        return FORBIDDEN;
    }
    let Unit::Line {
        speaker,
        waits,
        cues: vita_cues,
        ..
    } = vita
    else {
        return if rest.is_empty() { score } else { FORBIDDEN };
    };
    for (extra, unit) in rest.iter().enumerate() {
        let Unit::Line {
            voiced: false,
            speaker: other,
            ..
        } = unit
        else {
            return FORBIDDEN;
        };
        if other != speaker {
            return FORBIDDEN;
        }
        score += SAME_SPEAKER - MERGE;
        if extra < *waits {
            score += MERGE_WAIT;
        }
    }
    let steam_cues: Vec<&Cues> = steam
        .iter()
        .filter_map(|unit| match unit {
            Unit::Line { cues, .. } => Some(cues),
            _ => None,
        })
        .collect();
    score + cues::score(vita_cues, &steam_cues)
}

/// The best score in a row and its column.
fn row_best(row: &[i32]) -> (i32, usize) {
    row.iter()
        .enumerate()
        .fold((FORBIDDEN, 0), |best, (column, &score)| {
            if score > best.0 {
                (score, column)
            } else {
                best
            }
        })
}

/// The score of a Vita item taking one Steam item.
fn pair_score(vita: &Unit, steam: &Unit) -> i32 {
    match (vita, steam) {
        (Unit::Choice { options }, Unit::Choice { options: other }) => {
            SAME_CHOICE
                + if options == other {
                    SAME_OPTION_COUNT
                } else {
                    0
                }
        }
        (
            Unit::Line {
                koe,
                voiced,
                speaker,
                ..
            },
            Unit::Line {
                koe: other_koe,
                voiced: other_voiced,
                speaker: other_speaker,
                ..
            },
        ) => {
            if let (Some(koe), Some(other)) = (koe, other_koe) {
                return if koe == other { SAME_VOICE } else { FORBIDDEN };
            }
            let speakers = if speaker == other_speaker {
                SAME_SPEAKER
            } else {
                OTHER_SPEAKER
            };
            speakers
                + if voiced == other_voiced {
                    0
                } else {
                    VOICING_DIFFERS
                }
        }
        _ => FORBIDDEN,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn maps_vita_voices_to_steam_koe() {
        assert_eq!(voice_koe("DC4210000"), Some(200_000_000 + 421 * 100_000));
        assert_eq!(voice_koe("AH0001234"), Some(700_000_000 + 12_340));
        assert_eq!(voice_koe("EB4260512A"), Some(142_605_121));
        assert_eq!(voice_koe("EB426051"), None);
        assert_eq!(voice_koe("eB4260512"), None);
    }

    fn line(koe: Option<u32>, speaker: &str) -> Unit {
        Unit::Line {
            koe,
            voiced: koe.is_some(),
            speaker: speaker.to_owned(),
            waits: 0,
            cues: Cues::default(),
        }
    }

    #[test]
    fn fills_gaps_between_voices_and_skips_extra_lines() {
        let vita = [
            line(Some(1), "A"),
            line(None, "B"),
            line(None, ""),
            line(None, "C"),
            line(Some(2), "A"),
        ];
        let steam = [
            line(Some(1), "A"),
            line(None, "B"),
            line(None, "Z"),
            line(None, ""),
            line(None, "C"),
            line(Some(2), "A"),
        ];
        let (_, matches) = Aligner {
            vita: &vita,
            steam: &steam,
        }
        .run();
        assert_eq!(
            matches,
            [Some(0..1), Some(1..2), Some(3..4), Some(4..5), Some(5..6)]
        );
    }

    #[test]
    fn merges_steam_lines_a_vita_wait_joins() {
        let mut joined = line(None, "B");
        if let Unit::Line { waits, .. } = &mut joined {
            *waits = 1;
        }
        let vita = [line(Some(1), "A"), joined, line(Some(2), "A")];
        let steam = [
            line(Some(1), "A"),
            line(None, "B"),
            line(None, "B"),
            line(Some(2), "A"),
        ];
        let (_, matches) = Aligner {
            vita: &vita,
            steam: &steam,
        }
        .run();
        assert_eq!(matches, [Some(0..1), Some(1..3), Some(3..4)]);
    }

    /// Two unvoiced Vita messages between voiced ones, over three Steam lines: only Steam's
    /// English tells which line has no Vita message. The translation's punctuation points at the
    /// wrong one.
    #[test]
    fn a_translation_is_taken_from_where_steams_english_aligns() {
        let sjis = |text: &str| Instruction::Str(psb::SjisString::encode(text).expect("encodes"));
        let message = |id: u32, voice: Option<&str>, text| {
            let mut instructions = Vec::new();
            if let Some(voice) = voice {
                instructions.extend([
                    Instruction::Int(0),
                    sjis(voice),
                    Instruction::Int(0),
                    Instruction::Op(0x38),
                ]);
            }
            let id_value = i32::try_from(id).expect("small");
            instructions.extend([
                Instruction::Message(id),
                sjis(text),
                sjis(""),
                Instruction::Int(id_value),
                Instruction::Int(1),
                Instruction::Op(0x10),
            ]);
            instructions
        };
        let script = Script {
            hash: 0,
            read_flag_base: 0,
            message_count: 4,
            entry_points: [None; psb::ENTRY_POINTS],
            timestamp: [0; 8],
            instructions: [
                message(0, Some("v/DA0010001"), "はじまり。"),
                message(1, None, "…ほんとうに、そうなのか？"),
                message(2, None, "いや、ちがう！"),
                message(3, Some("v/DA0010002"), "おわり。"),
            ]
            .concat(),
        };
        let seen = |scenes: &BTreeMap<u16, Vec<Item>>| SeenText {
            scenes: scenes.clone(),
            ..SeenText::default()
        };
        let scene = |texts: [&str; 5]| -> BTreeMap<u16, Vec<Item>> {
            let voices = [Some(100_010), None, None, None, Some(100_020)];
            let items = texts.into_iter().zip(voices).map(|(text, koe)| {
                Item::Line(reallive::Line {
                    koe,
                    speaker: None,
                    segments: vec![Segment::Text(text.to_owned())],
                })
            });
            BTreeMap::from([(1, items.collect())])
        };
        let english = scene([
            "The start.",
            "He looks at me.",
            "...Is that really how it is?",
            "No, it's not!",
            "The end.",
        ]);
        let spanish = scene([
            "El inicio.",
            "...¿Me está mirando ahora?",
            "¡No me digas que es así!",
            "Pues no.",
            "El final.",
        ]);
        let shown = |steam: &Steam| -> Vec<String> {
            align_all(&[(1, script.clone())], steam)[0]
                .1
                .iter()
                .map(|entry| match &entry.target {
                    Target::Steam { lines, .. } => match steam.shown(lines[0]) {
                        Some(Item::Line(line)) => line.plain_text(),
                        _ => String::new(),
                    },
                    Target::Unmatched(_) => String::new(),
                })
                .collect()
        };
        let mut steam = Steam::new(seen(&english), Vec::new());
        assert_eq!(steam.translate(seen(&spanish)), []);
        let right = [
            "El inicio.",
            "¡No me digas que es así!",
            "Pues no.",
            "El final.",
        ];
        assert_eq!(shown(&steam), right);
        assert_ne!(
            shown(&Steam::new(seen(&spanish), Vec::new())),
            right,
            "the translation alone would align the same, so this test proves nothing"
        );
    }

    #[test]
    fn jumps_between_scenes() {
        let vita = [line(Some(5), "A"), line(Some(1), "A"), line(None, "B")];
        let steam = [
            line(Some(1), "A"),
            line(None, "B"),
            line(Some(9), "C"),
            line(Some(5), "A"),
        ];
        let (_, matches) = Aligner {
            vita: &vita,
            steam: &steam,
        }
        .run();
        assert_eq!(matches, [Some(3..4), Some(0..1), Some(1..2)]);
    }
}
