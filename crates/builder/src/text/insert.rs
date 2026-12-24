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
use std::fmt;

use psb::{EditError, Instruction, Message, Script};
use reallive::{Item, Line};

use super::align::{Entry, Kind, Steam, SteamRef, TEST_SCRIPTS, Target, Unmatched};
use super::english::{self, Honorifics, Sizing};
use super::overrides::{MessageRef, Override};
use super::speakers::Speakers;
use crate::charset::{Charset, CharsetError};

/// Shows the message pushed before it.
const SHOW: u8 = 0x10;
/// Ends a choice: `F1[id] 'option' #n ... #count #1 #var 1F`.
const CHOICE_END: u8 = 0x1F;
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
    /// Save labels put into English ([`super::labels`]).
    pub save_labels: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum InsertError {
    #[error("{} messages have neither a Steam line nor an override", .0.len())]
    MissingOverrides(Vec<Missing>),
    #[error("translation.json or overrides.tsv names messages no story script has: {0:x?}")]
    UnusedOverrides(Vec<MessageRef>),
    #[error("script {:#x} message {}: Steam {}:{} is not a line", .at.0, .at.1, .line.scene, .line.item)]
    NotALine { at: MessageRef, line: SteamRef },
    #[error(transparent)]
    Charset(#[from] CharsetError),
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

/// Where a message's text comes from, for error messages.
enum Place {
    /// The `lines` section of `translation.json`.
    Own(MessageRef),
    Steam(SteamRef),
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Own((script, message)) => write!(f, "lines.{script:07x}:{message}"),
            Self::Steam(SteamRef { scene, item }) => write!(f, "Seen.txt {scene}:{item}"),
        }
    }
}

/// Writes the new text into every story script, given each script's alignment from
/// [`super::align::align_all`], in the same order.
///
/// # Errors
///
/// Fails when a story message has no text, an override names no message, or `charset` cannot
/// hold a text.
pub fn insert(
    scripts: &mut [(u32, Script)],
    aligned: &[(u32, Vec<Entry>)],
    sources: &Sources<'_>,
    charset: &mut Charset,
) -> Result<Report, InsertError> {
    let mut report = Report::default();
    let mut missing = Vec::new();
    let mut used = BTreeSet::new();
    for ((id, script), (_, entries)) in scripts.iter_mut().zip(aligned) {
        if TEST_SCRIPTS.contains(id) {
            continue;
        }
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
    if !missing.is_empty() {
        return Err(InsertError::MissingOverrides(missing));
    }
    let unused: Vec<MessageRef> = sources
        .overrides
        .keys()
        .filter(|at| !used.contains(*at))
        .copied()
        .collect();
    if !unused.is_empty() {
        return Err(InsertError::UnusedOverrides(unused));
    }
    Ok(report)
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

impl ScriptWriter<'_> {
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
            let text = self.charset.encode(&english, &place)?;
            let speaker = self.speaker(&message.speaker);
            let speaker = self
                .charset
                .encode(&speaker, &format!("speaker {speaker}"))?;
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
        let lines: Vec<&Line> = lines
            .iter()
            .filter_map(|&line| match self.sources.steam.shown(line) {
                Some(Item::Line(line)) => Some(line),
                _ => None,
            })
            .collect();
        let english = self.steam_english(at, &lines, &message.text);
        self.report.from_steam += 1;
        Ok(Some((english, Place::Steam(first))))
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
        let speaker = self.speaker(&speaker);
        let text = self.charset.encode(&english, &place)?;
        let speaker = self
            .charset
            .encode(&speaker, &format!("speaker {speaker}"))?;
        self.script.instructions[index] = Instruction::Str(text);
        self.script.instructions[index + 1] = Instruction::Str(speaker);
        Ok(())
    }

    fn choice(&mut self, entry: &Entry) -> Result<(), InsertError> {
        let Target::Steam { lines, .. } = &entry.target else {
            return Ok(());
        };
        let Some(&line) = lines.first() else {
            return Ok(());
        };
        let Some(Item::Choice(choice)) = self.sources.steam.shown(line) else {
            return Ok(());
        };
        let at = (self.id, entry.id);
        let options: Vec<usize> = self.script.instructions[entry.at + 1..]
            .iter()
            .take_while(|instruction| **instruction != Instruction::Op(CHOICE_END))
            .enumerate()
            .filter(|(_, instruction)| matches!(instruction, Instruction::Str(_)))
            .map(|(offset, _)| entry.at + 1 + offset)
            .collect();
        if options.len() != choice.options.len() {
            self.report.skipped_choices.push(at);
            return Ok(());
        }
        for (index, option) in options.into_iter().zip(&choice.options) {
            let option = self.charset.encode(option, &Place::Steam(line))?;
            self.script.instructions[index] = Instruction::Str(option);
        }
        self.report.choices += 1;
        Ok(())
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
            Override::Own(own) => (own.clone(), Place::Own(at)),
            &Override::Steam(line) => {
                let Some(Item::Line(shown)) = self.sources.steam.shown(line) else {
                    return Err(InsertError::NotALine { at, line });
                };
                let english = self.steam_english(at, &[shown], japanese);
                (english, Place::Steam(line))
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
        let read_flag = self.script.read_flag_base + at.1;
        for term in english.terms {
            if let Some(entry) = term.entry {
                self.report
                    .unlocks
                    .entry(entry)
                    .or_default()
                    .insert(read_flag);
            }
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

    fn speaker(&mut self, speaker: &str) -> String {
        self.sources.speakers.english(speaker).unwrap_or_else(|| {
            *self
                .report
                .unmapped_speakers
                .entry(speaker.to_owned())
                .or_default() += 1;
            speaker.to_owned()
        })
    }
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
