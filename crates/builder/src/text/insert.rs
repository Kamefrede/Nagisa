//! Writing the English into the Vita scripts: message text, speaker plates and choice options.
//!
//! Each aligned message takes its Steam lines, and each matched choice its Steam options. A
//! message without a Steam line takes its override, and so does every extra part
//! of a message several characters say at once: `F1[id] 'text' 'speaker' #id #1 10` followed by
//! `'text' 'speaker' #id2 #2 10` and so on, which Steam folds into narration or one speaker's
//! line. The developer test scripts and the debug menus stay as they are.
//!
//! The alignment and the checks read Steam's own English. The text comes from the translated
//! `Seen.txt` when there is one ([`Steam::shown`]).

use std::collections::{BTreeMap, BTreeSet};

use psb::{EditError, Instruction, Message, Script, SjisString};
use reallive::{Item, Line};
use translation::{File, Place, Problem, StoryLine, line_name};

use super::align::{Entry, Kind, Steam, SteamRef, TEST_SCRIPTS, Target, Unmatched};
use super::english::{self, Honorifics, Sizing};
use super::overrides::{MessageRef, Override};
use super::speakers::Speakers;
use crate::charset::Charset;

/// Shows the message pushed before it.
const SHOW: u8 = 0x10;
/// A message's text and speaker strings: `'text' 'speaker' #id #n 10`.
const PART_LEN: usize = 5;
/// From a message's `F1` to its first extra part: `F1 'text' 'speaker' #id #1 10`.
const FIRST_PART_AFTER: usize = 6;

/// A Vita message that has no English yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub at: MessageRef,
    pub speaker: String,
    pub japanese: String,
}

/// A message that took its English from an override ([`super::overrides`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overridden {
    pub at: MessageRef,
    pub speaker: String,
    pub japanese: String,
    pub english: String,
}

/// What the insertion did.
#[derive(Debug, Default)]
pub struct Report {
    /// Messages with Steam's English.
    pub from_steam: usize,
    pub overridden: Vec<Overridden>,
    pub choices: usize,
    /// Choices left in Japanese because their option count differs from the Steam choice they
    /// align with: debug menus inside story scripts.
    pub skipped_choices: Vec<MessageRef>,
    /// Messages whose Vita speaker differs from their Steam line's speaker. The Vita plate is
    /// kept.
    pub speaker_mismatches: usize,
    /// Dangopedia terms, with the entry each unlocks, when Steam names one.
    pub terms: Vec<(MessageRef, Option<i32>)>,
    /// The read flags of the messages that carry each Dangopedia entry's term, by entry. An
    /// entry counts as unlocked once one of them is set (`docs/technical.md#dangopedia`).
    pub unlocks: BTreeMap<i32, BTreeSet<u32>>,
    /// Vita speakers the name table has no English for, kept in Japanese, with their counts.
    pub unmapped_speakers: BTreeMap<String, usize>,
    /// How many messages with Steam's English carry the Vita's print size, by outcome.
    pub sizings: BTreeMap<Sizing, usize>,
    /// Partial-reveal messages whose English pauses moved to the Japanese's segments
    /// ([`super::reveal`]).
    pub mapped_reveals: usize,
    /// Partial-reveal messages that show their whole text at once, because their English has no
    /// pauses that fit the Japanese's segments ([`super::reveal`]).
    pub whole_reveals: usize,
    /// The new save labels ([`super::labels`]), each with its place.
    pub save_labels: Vec<(SjisString, Place)>,
    /// Where each message and choice took its text from.
    pub places: BTreeMap<MessageRef, Place>,
    /// Every message and option, script by script in the order of the story, with the text a
    /// translated `Seen.txt` gives it.
    pub story: Vec<StoryLine>,
    /// Entries of `lines` that name no story message.
    pub problems: Vec<Problem>,
}

#[derive(Debug, thiserror::Error)]
pub enum InsertError {
    #[error("{} messages have neither a Steam line nor an override", .0.len())]
    MissingOverrides(Vec<Missing>),
    #[error("overrides.tsv names messages no story script has: {0:x?}")]
    UnusedOverrides(Vec<MessageRef>),
    #[error("script {:#x} message {}: Steam {}:{} is not a line", .at.0, .at.1, .line.scene, .line.item)]
    NotALine { at: MessageRef, line: SteamRef },
    #[error("script {:#x} message {}: {source}", .at.0, .at.1)]
    Edit { at: MessageRef, source: EditError },
}

/// The inputs every script's insertion reads.
pub struct Sources<'a> {
    pub steam: &'a Steam,
    pub speakers: &'a Speakers,
    pub overrides: &'a BTreeMap<MessageRef, Override>,
    pub honorifics: Honorifics<'a>,
}

/// The entry of `translation.json` that names a story message.
pub(crate) fn line_entry(at: MessageRef) -> String {
    format!("lines.{}", line_name(at))
}

/// Writes the new text into every story script, given each script's alignment from
/// [`super::align::align_all`], in the same order.
///
/// # Errors
///
/// Fails when a story message has no text, or `overrides.tsv` names no message.
pub fn insert(
    scripts: &mut [(u32, Script)],
    aligned: &[(u32, Vec<Entry>)],
    sources: &Sources<'_>,
    charset: &mut Charset,
) -> Result<Report, InsertError> {
    let mut report = Report::default();
    let mut missing = Vec::new();
    let mut used = BTreeSet::new();
    let mut in_story = BTreeMap::new();
    for ((id, script), (_, entries)) in scripts.iter_mut().zip(aligned) {
        if TEST_SCRIPTS.contains(id) {
            continue;
        }
        in_story.insert(*id, place_in_story(entries));
        let mut writer = ScriptWriter {
            id: *id,
            script,
            sources,
            charset: &mut *charset,
            report: &mut report,
            missing: &mut missing,
            used: &mut used,
        };
        for entry in entries {
            match entry.kind {
                Kind::Message => writer.message(entry)?,
                Kind::Choice => writer.choice(entry)?,
                Kind::Menu => {}
            }
        }
    }
    report.story.sort_by_key(|line| {
        let script = line.id.0;
        let middle = in_story.get(&script).copied().flatten();
        (middle.is_none(), middle, script)
    });
    if !missing.is_empty() {
        return Err(InsertError::MissingOverrides(missing));
    }
    let (own, steams): (Vec<_>, Vec<_>) = sources
        .overrides
        .iter()
        .filter(|(at, _)| !used.contains(*at))
        .partition(|(_, row)| matches!(row, Override::Own(_)));
    if !steams.is_empty() {
        let messages = steams.into_iter().map(|(&at, _)| at).collect();
        return Err(InsertError::UnusedOverrides(messages));
    }
    report.problems.extend(own.into_iter().map(|(at, _)| {
        Problem::new(
            Place::json(line_entry(*at)),
            "names no story message or option. Check the script and message IDs.",
        )
    }));
    Ok(report)
}

/// Where a script plays in the story, by Steam's scenes: the middle one of its lines there, since a
/// few of its lines may be shared with scenes far away.
fn place_in_story(entries: &[Entry]) -> Option<SteamRef> {
    let mut lines: Vec<SteamRef> = entries
        .iter()
        .filter_map(|entry| match &entry.target {
            Target::Steam { lines, .. } => lines.first().copied(),
            Target::Unmatched(_) => None,
        })
        .collect();
    lines.sort_unstable();
    lines.get(lines.len() / 2).copied()
}

struct ScriptWriter<'a> {
    id: u32,
    script: &'a mut Script,
    sources: &'a Sources<'a>,
    charset: &'a mut Charset,
    report: &'a mut Report,
    missing: &'a mut Vec<Missing>,
    used: &'a mut BTreeSet<MessageRef>,
}

impl<'a> ScriptWriter<'a> {
    fn message(&mut self, entry: &Entry) -> Result<(), InsertError> {
        let Some(message) = self.script.message_at(entry.at) else {
            return Ok(());
        };
        if entry.target == Target::Unmatched(Unmatched::System) {
            return Ok(());
        }
        let at = (self.id, entry.id);
        let parts = extra_parts(self.script, entry.at);
        if let Some((english, place)) = self.english(at, entry, &message, !parts.is_empty())? {
            self.tell(at, &english, &place);
            let text = self.charset.encode(&english, &place);
            self.report.places.insert(at, place);
            let speaker = self.speaker(&message.speaker);
            let edit = |source| InsertError::Edit { at, source };
            self.script.set_text(entry.at, text).map_err(edit)?;
            self.script.set_speaker(entry.at, speaker).map_err(edit)?;
        }
        for (index, part) in parts {
            self.part(index, part)?;
        }
        Ok(())
    }

    /// The English of a message and its source, or `None` when it has none yet. A message with
    /// extra parts keeps Steam's line only when the speakers agree: otherwise Steam narrates what
    /// the Vita has the characters say.
    fn english(
        &mut self,
        at: MessageRef,
        entry: &Entry,
        message: &Message,
        has_parts: bool,
    ) -> Result<Option<(String, Place)>, InsertError> {
        if let Some(overridden) = self.overridden(at, &message.speaker, &message.text)? {
            if matches!(self.sources.overrides.get(&at), Some(Override::Own(_))) {
                self.keep_unlocks(at, entry, &message.text);
            }
            return Ok(Some(overridden));
        }
        let Target::Steam { lines, .. } = &entry.target else {
            self.miss(at, &message.speaker, &message.text);
            return Ok(None);
        };
        let Some(&first) = lines.first() else {
            self.miss(at, &message.speaker, &message.text);
            return Ok(None);
        };
        let steam_speaker = match self.sources.steam.item(first) {
            Some(Item::Line(line)) => line.speaker.as_deref().unwrap_or_default(),
            _ => "",
        };
        if steam_speaker != message.speaker {
            if has_parts {
                self.miss(at, &message.speaker, &message.text);
                return Ok(None);
            }
            self.report.speaker_mismatches += 1;
        }
        let lines = self.shown_lines(lines);
        let english = self.steam_english(at, &lines, &message.text);
        self.report.from_steam += 1;
        Ok(Some((english, self.steam_place(first, at))))
    }

    /// Adds a message or option to [`Report::story`].
    fn tell(&mut self, id: MessageRef, text: &str, place: &Place) {
        let text = (place.file == File::Seen).then(|| text.to_owned());
        self.report.story.push(StoryLine { id, text });
    }

    fn shown_lines(&self, lines: &[SteamRef]) -> Vec<&'a Line> {
        lines
            .iter()
            .filter_map(|&line| match self.sources.steam.shown(line) {
                Some(Item::Line(line)) => Some(line),
                _ => None,
            })
            .collect()
    }

    /// Text of our own may leave out the Dangopedia terms of the Steam lines it replaces. Reading it
    /// still unlocks their entries, which may have no other line.
    fn keep_unlocks(&mut self, at: MessageRef, entry: &Entry, japanese: &str) {
        let Target::Steam { lines, .. } = &entry.target else {
            return;
        };
        let lines = self.shown_lines(lines);
        for term in english::message(&lines, japanese, self.sources.honorifics).terms {
            self.unlock(at, term.entry);
        }
    }

    /// Lets reading the message `at` unlock a Dangopedia entry.
    fn unlock(&mut self, at: MessageRef, entry: Option<i32>) {
        if let Some(entry) = entry {
            let read_flag = self.script.read_flag_base + at.1;
            let flags = self.report.unlocks.entry(entry).or_default();
            flags.insert(read_flag);
        }
    }

    /// An extra part of a message: its text and speaker strings start at `index`.
    fn part(&mut self, index: usize, part: u32) -> Result<(), InsertError> {
        let at = (self.id, part);
        let [Instruction::Str(text), Instruction::Str(speaker), ..] =
            &self.script.instructions[index..]
        else {
            unreachable!("extra_parts only returns string pairs");
        };
        let (text, speaker) = (text.decode(), speaker.decode());
        let Some((english, place)) = self.overridden(at, &speaker, &text)? else {
            self.miss(at, &speaker, &text);
            return Ok(());
        };
        self.tell(at, &english, &place);
        let speaker = self.speaker(&speaker);
        let text = self.charset.encode(&english, &place);
        self.report.places.insert(at, place);
        self.script.instructions[index] = Instruction::Str(text);
        self.script.instructions[index + 1] = Instruction::Str(speaker);
        Ok(())
    }

    /// Writes each option of a choice. Every option has an ID of its own, so `translation.json`
    /// may replace one and leave the others to Steam.
    fn choice(&mut self, entry: &Entry) -> Result<(), InsertError> {
        let options = choice_options(self.script, entry.at);
        let steam = match &entry.target {
            Target::Steam { lines, .. } => lines.first().copied(),
            Target::Unmatched(_) => None,
        };
        let shown = steam.and_then(|line| match self.sources.steam.shown(line) {
            Some(Item::Choice(choice)) => Some((line, &choice.options)),
            _ => None,
        });
        if let Some((_, shown)) = shown {
            if shown.len() == options.len() {
                self.report.choices += 1;
            } else {
                self.report.skipped_choices.push((self.id, entry.id));
            }
        }
        let count = options.len();
        for (position, (index, option)) in options.into_iter().rev().enumerate() {
            let at = (self.id, option);
            let Instruction::Str(japanese) = &self.script.instructions[index] else {
                unreachable!("choice_options only returns strings");
            };
            let japanese = japanese.decode();
            let text = match (self.overridden(at, "", &japanese)?, shown) {
                (Some(own), _) => Some(own),
                (None, Some((line, shown))) if shown.len() == count => {
                    Some((shown[position].clone(), self.steam_place(line, at)))
                }
                _ => None,
            };
            let Some((text, place)) = text else {
                continue;
            };
            self.tell(at, &text, &place);
            if text.contains('\\') {
                self.report.problems.push(Problem::new(
                    place,
                    "is an option of a choice, which takes no tokens but {surname} and {given_name}.",
                ));
                continue;
            }
            let text = self.charset.encode(&text, &place);
            self.report.places.insert(at, place);
            self.script.instructions[index] = Instruction::Str(text);
        }
        Ok(())
    }

    /// The place of the text that the message `at` takes from Steam's `line`.
    fn steam_place(&self, line: SteamRef, at: MessageRef) -> Place {
        self.sources.steam.place(&line.to_string(), &line_entry(at))
    }

    fn overridden(
        &mut self,
        at: MessageRef,
        speaker: &str,
        japanese: &str,
    ) -> Result<Option<(String, Place)>, InsertError> {
        let Some(row) = self.sources.overrides.get(&at) else {
            return Ok(None);
        };
        self.used.insert(at);
        let (english, place) = match row {
            Override::Own(own) => {
                for entry in english::marked_entries(own) {
                    self.unlock(at, Some(entry));
                    self.report.terms.push((at, Some(entry)));
                }
                (own.clone(), Place::json(line_entry(at)))
            }
            &Override::Steam(line) => {
                let Some(Item::Line(shown)) = self.sources.steam.shown(line) else {
                    return Err(InsertError::NotALine { at, line });
                };
                let english = self.steam_english(at, &[shown], japanese);
                (english, self.steam_place(line, at))
            }
        };
        self.report.overridden.push(Overridden {
            at,
            speaker: speaker.to_owned(),
            japanese: japanese.to_owned(),
            english: english.clone(),
        });
        Ok(Some((english, place)))
    }

    /// The English of Steam lines, keeping their Dangopedia terms.
    fn steam_english(&mut self, at: MessageRef, lines: &[&Line], japanese: &str) -> String {
        let english = english::message(lines, japanese, self.sources.honorifics);
        if english.sizing != Sizing::Unsized {
            *self.report.sizings.entry(english.sizing).or_default() += 1;
        }
        for term in english.terms {
            self.unlock(at, term.entry);
            self.report.terms.push((at, term.entry));
        }
        english.text
    }

    fn miss(&mut self, at: MessageRef, speaker: &str, japanese: &str) {
        self.missing.push(Missing {
            at,
            speaker: speaker.to_owned(),
            japanese: japanese.to_owned(),
        });
    }

    /// The new plate of `speaker`, encoded.
    fn speaker(&mut self, speaker: &str) -> SjisString {
        let speakers = self.sources.speakers;
        let plate = speakers.english(speaker).unwrap_or_else(|| {
            *self
                .report
                .unmapped_speakers
                .entry(speaker.to_owned())
                .or_default() += 1;
            speaker.to_owned()
        });
        self.charset.encode(&plate, &speakers.place(&plate))
    }
}

/// The options of the choice whose `F1` is at `at`: where each one's string is, and its ID. The
/// script pushes them last to first, `F1[id] 'option' #n ... #count #1 #var 1F`.
fn choice_options(script: &Script, at: usize) -> Vec<(usize, u32)> {
    let mut options = Vec::new();
    let mut index = at + 1;
    while let Some([Instruction::Str(_), Instruction::Int(id)]) =
        script.instructions.get(index..index + 2)
    {
        options.push((index, id.unsigned_abs()));
        index += 2;
    }
    options
}

/// The extra parts after the message whose `F1` is at `at`: where each part's strings start,
/// and its message ID.
pub(crate) fn extra_parts(script: &Script, at: usize) -> Vec<(usize, u32)> {
    let mut parts = Vec::new();
    let mut index = at + FIRST_PART_AFTER;
    while let Some(
        [
            Instruction::Str(_),
            Instruction::Str(_),
            Instruction::Int(id),
            Instruction::Int(_),
            Instruction::Op(SHOW),
        ],
    ) = script.instructions.get(index..index + PART_LEN)
    {
        parts.push((index, id.unsigned_abs()));
        index += PART_LEN;
    }
    parts
}

#[cfg(test)]
mod tests {
    use psb::{ENTRY_POINTS, SjisString};
    use reallive::{Arg, Segment};
    use translation::Translation;

    use super::super::align::Evidence;
    use super::super::seen::SeenText;
    use super::*;

    const SCRIPT: u32 = 0xA;

    /// A script with messages 1 and 2, which show Steam's lines 1:0 and 1:1.
    fn script() -> (Script, Vec<Entry>) {
        let string = |text: &str| Instruction::Str(SjisString::encode(text).expect("encodes"));
        let message = |id: i32| {
            vec![
                Instruction::Message(id.unsigned_abs()),
                string("あ"),
                string(""),
                Instruction::Int(id),
                Instruction::Int(1),
                Instruction::Op(SHOW),
            ]
        };
        let script = Script {
            hash: 0,
            read_flag_base: 128,
            message_count: 3,
            entry_points: [None; ENTRY_POINTS],
            timestamp: [0; 8],
            instructions: [message(1), message(2)].concat(),
        };
        let entry = |id: u32, item: usize| Entry {
            at: item * FIRST_PART_AFTER,
            id,
            kind: Kind::Message,
            target: Target::Steam {
                lines: vec![SteamRef { scene: 1, item }],
                evidence: Evidence::Voice,
            },
        };
        (script, vec![entry(1, 0), entry(2, 1)])
    }

    /// Steam's scene 1: a line, then one with the term of Dangopedia entry 3.
    fn scene(line: &str, term: &str) -> SeenText {
        let call = |entry: i32, arg: Arg| Segment::Call {
            scene: 9820,
            entry,
            args: vec![arg],
        };
        let item = |segments: Vec<Segment>| {
            Item::Line(Line {
                segments,
                ..Line::default()
            })
        };
        SeenText {
            scenes: BTreeMap::from([(
                1,
                vec![
                    item(vec![Segment::Text(line.to_owned())]),
                    item(vec![
                        call(3, Arg::Str(term.to_owned())),
                        call(4, Arg::Int(3)),
                    ]),
                ],
            )]),
            ..SeenText::default()
        }
    }

    /// The text of messages 1 and 2 with `lines` in `translation.json`, and the report.
    fn insert_with(lines: &[(MessageRef, &str)]) -> Result<([String; 2], Report), InsertError> {
        let (script, entries) = script();
        let mut scripts = [(SCRIPT, script)];
        let mut steam = Steam::new(scene("Hello.", "tea"), Vec::new());
        steam.translate(scene("Hola.", "té"));
        let translation = Translation::english().expect("the shipped translation");
        let overrides = lines
            .iter()
            .map(|&(at, text)| (at, Override::Own(text.to_owned())))
            .collect();
        let sources = Sources {
            steam: &steam,
            speakers: &Speakers::new(&[], &translation.speakers, " & "),
            overrides: &overrides,
            honorifics: Honorifics { san: "", kun: "" },
        };
        let mut charset = Charset::default();
        let report = insert(&mut scripts, &[(SCRIPT, entries)], &sources, &mut charset)?;
        let texts = [0, FIRST_PART_AFTER].map(|at| {
            let text = scripts[0].1.text_at(at).expect("a message");
            charset.decode(text.as_bytes())
        });
        Ok((texts, report))
    }

    #[test]
    fn a_line_of_the_file_wins_over_the_translated_script_and_keeps_its_unlock() {
        let (texts, report) = insert_with(&[]).expect("inserts");
        assert_eq!(texts, ["Hola.", r"\D3;té\D;"]);
        let unlocks = BTreeMap::from([(3, BTreeSet::from([130]))]);
        assert_eq!(report.unlocks, unlocks);
        let line = |message, text: Option<&str>| StoryLine {
            id: (SCRIPT, message),
            text: text.map(str::to_owned),
        };
        assert_eq!(
            report.story,
            [line(1, Some("Hola.")), line(2, Some(r"\D3;té\D;"))]
        );

        let (texts, report) = insert_with(&[((SCRIPT, 2), "Un té.")]).expect("inserts");
        assert_eq!(texts, ["Hola.", "Un té."]);
        assert_eq!(report.unlocks, unlocks);
        assert_eq!(report.overridden.len(), 1);
        assert_eq!(report.story, [line(1, Some("Hola.")), line(2, None)]);
    }

    #[test]
    fn a_line_of_the_file_can_mark_a_term_which_reading_it_unlocks() {
        let (texts, report) = insert_with(&[((SCRIPT, 1), r"Un \D7;café\D;.")]).expect("inserts");
        assert_eq!(texts[0], r"Un \D7;café\D;.");
        assert_eq!(report.unlocks[&7], BTreeSet::from([129]));
        assert_eq!(
            report.terms,
            [((SCRIPT, 1), Some(7)), ((SCRIPT, 2), Some(3))]
        );
    }

    /// Inserts Steam's choice of "First" and "Second", with `lines` in the translation, and
    /// returns the options in the order the script pushes them.
    fn insert_choice(lines: &[(MessageRef, &str)]) -> ([Instruction; 2], Report) {
        let string = |text: &str| Instruction::Str(SjisString::encode(text).expect("encodes"));
        let (mut script, _) = script();
        script.instructions = vec![
            Instruction::Message(1),
            string("い"),
            Instruction::Int(2),
            string("あ"),
            Instruction::Int(1),
            Instruction::Int(2),
            Instruction::Int(1),
            Instruction::Int(1089),
            Instruction::Op(0x1F),
        ];
        let entry = Entry {
            at: 0,
            id: 1,
            kind: Kind::Choice,
            target: Target::Steam {
                lines: vec![SteamRef { scene: 1, item: 0 }],
                evidence: Evidence::Order,
            },
        };
        let choice = Item::Choice(reallive::Choice {
            options: vec!["First".to_owned(), "Second".to_owned()],
        });
        let seen = SeenText {
            scenes: BTreeMap::from([(1, vec![choice])]),
            ..SeenText::default()
        };
        let translation = Translation::english().expect("the shipped translation");
        let overrides = lines
            .iter()
            .map(|&(at, text)| (at, Override::Own(text.to_owned())))
            .collect();
        let sources = Sources {
            steam: &Steam::new(seen, Vec::new()),
            speakers: &Speakers::new(&[], &translation.speakers, " & "),
            overrides: &overrides,
            honorifics: Honorifics { san: "", kun: "" },
        };
        let mut scripts = [(SCRIPT, script)];
        let report = insert(
            &mut scripts,
            &[(SCRIPT, vec![entry])],
            &sources,
            &mut Charset::default(),
        )
        .expect("inserts");
        let instructions = &scripts[0].1.instructions;
        ([instructions[1].clone(), instructions[3].clone()], report)
    }

    fn option(text: &str) -> Instruction {
        Instruction::Str(SjisString::encode(text).expect("encodes"))
    }

    #[test]
    fn the_first_option_goes_to_the_one_pushed_last() {
        let (options, _) = insert_choice(&[]);
        assert_eq!(options, [option("Second"), option("First")]);
    }

    #[test]
    fn a_line_replaces_one_option_of_a_choice() {
        let (options, report) = insert_choice(&[((SCRIPT, 2), "Ours")]);
        assert_eq!(options, [option("Ours"), option("First")]);
        assert_eq!(report.problems, []);
        assert_eq!(report.places[&(SCRIPT, 2)], Place::json("lines.000000a:2"));
    }

    #[test]
    fn an_option_takes_no_message_tokens() {
        let (_, report) = insert_choice(&[((SCRIPT, 1), r"Wait\f here")]);
        let problems: Vec<String> = report.problems.iter().map(ToString::to_string).collect();
        assert_eq!(
            problems,
            [
                "lines.000000a:1: is an option of a choice, which takes no tokens but {surname} and {given_name}."
            ]
        );
    }

    #[test]
    fn each_line_that_names_no_message_is_a_problem() {
        let lines = [((SCRIPT, 1), "x"), ((SCRIPT, 3), "x"), ((0xB, 1), "x")];
        let (texts, report) = insert_with(&lines).expect("inserts");
        assert_eq!(texts[0], "x");
        let problems: Vec<String> = report.problems.iter().map(ToString::to_string).collect();
        assert_eq!(
            problems,
            [
                "lines.000000a:3: names no story message or option. Check the script and message IDs.",
                "lines.000000b:1: names no story message or option. Check the script and message IDs.",
            ]
        );
        assert_eq!(report.places[&(SCRIPT, 1)], Place::json("lines.000000a:1"));
        assert_eq!(
            report.places[&(SCRIPT, 2)],
            Place::seen("scene 1, line 1 (lines.000000a:2)")
        );
    }
}
