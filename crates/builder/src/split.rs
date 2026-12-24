//! Split messages: a story message too long for the message window's 3 lines shows over several
//! boxes.
//!
//! The builder cuts the English text, and every box after the first becomes a message of its
//! own, inserted right after the message with the same speaker:
//!
//! ```text
//! F1[id] 'box 1' 'speaker' #id #1 10 11 12 #0 14
//! F1[id1] A4 'box 2' 'speaker' #id1 #1 10 11 12 #0 14
//! ```
//!
//! A later box's marker is an [`Instruction::Continuation`], which the payload's end-of-box hook
//! looks for to keep the first box's voice playing (`payload/split.c`). The voice stays before
//! the first box. A partial reveal stays on the first box too, which shows its text whole.
//!
//! # Fitting every name
//!
//! Every player sees the same boxes, so a message is split when it doesn't fit one box with some
//! names, and each box has to fit with all of them: every pair of name lengths from 1 to
//! [`NAME_MAX`] letters, of the widest letter, and every value of `％Ａ` to `％Ｄ`. The build
//! fails otherwise.
//!
//! # Where to cut
//!
//! A cut drops the spaces, clicks and line breaks between two boxes. Each candidate set of cuts
//! whose boxes fit with two [`NAME_MAX`]-letter names of the widest letter is scored, and the
//! fewest boxes win, then the lowest cost: the cost of each cut's [`Kind`], and penalties for a
//! quotation or a dangling word cut in two and for boxes that look empty or lopsided. Fill is
//! measured with 1-letter names of the narrowest letter ("short names"), where boxes look
//! emptiest, and lopsidedness with long names too.
//!
//! # Read flags
//!
//! Each new box needs a read flag of its own. The headers place each script's range on a 128-bit
//! boundary, so most scripts have spare bits after their message count, and no vanilla message
//! ever sets one. A script without enough of them takes IDs inside its count that no message or
//! choice uses.

use std::collections::{BTreeSet, HashMap};

use font::Pro;
use psb::{Instruction, Script, SjisString};
use translation::shorten;

use crate::NAME_MAX;
use crate::text::align::TEST_SCRIPTS;
use crate::text::reveal;
use crate::wrap::{self, BOX_BYTES, BOX_LINES, BOX_WIDTH, FixedNames, Misfit, Names, Placeholder};

/// The most boxes a message splits into.
pub const BOXES_MAX: usize = 4;

/// Cuts chosen by hand for Steam's English, by script, message, the length of the English and where
/// the next box starts. A translation of the message has another length, and is scored.
///
/// `0xFF97995` 247 reveals its Japanese in 3 parts at points in its voice, and its box 2 starts
/// at the last part. The scoring would cut earlier, leaving a near-empty box 1 on screen through
/// the voice's waits.
pub const CHOSEN: [(u32, u32, usize, usize); 1] = [(0x0FF9_7995, 247, 46, 23)];

/// The read-flag ranges start on these boundaries.
const READ_FLAG_ALIGN: u32 = 128;
const SHOW: u8 = 0x10;
const SHOW_TEXT: u8 = 0x11;
const CLICK_WAIT: u8 = 0x12;
const END: u8 = 0x14;
const WHOLE_TEXT: i32 = -1;

/// A box ending on one of these leaves it dangling.
const FUNCTION_WORDS: [&str; 23] = [
    "the", "a", "an", "of", "to", "in", "on", "at", "by", "for", "with", "from", "into", "my",
    "your", "his", "her", "their", "our", "its", "and", "or", "but",
];
/// A box starting on one of these starts on a clause.
const CONJUNCTIONS: [&str; 17] = [
    "and", "or", "but", "while", "who", "which", "that", "because", "as", "so", "when", "if",
    "since", "though", "although", "whether", "where",
];
/// A full stop after one of these ends no sentence.
pub(crate) const ABBREVIATIONS: [&[u8]; 5] = [b"Mr", b"Mrs", b"Ms", b"Dr", b"St"];

const DANGLING_COST: f64 = 5.0;
const QUOTED_COST: f64 = 15.0;
/// A cut that isn't at a pause, when short names fit the whole message in one box: the boxes
/// look half-empty for no visible reason. "Fits one box" is told by fill, at most this many
/// lines of text.
const NEEDLESS_COST: f64 = 8.0;
const ONE_BOX_FILL: f64 = 2.6;
/// A box with less text than this many lines, and its cost beside a cut and next to a cut the
/// text already pauses at.
const STUB_FILL: f64 = 0.35;
const STUB_COST: (f64, f64) = (25.0, 8.0);
/// A box of 1 line beside a box of 3.
const LONELY_COST: (f64, f64) = (15.0, 5.0);
const HALF_EMPTY_FILL: f64 = 0.75;
const HALF_EMPTY_COST: (f64, f64) = (5.0, 2.0);
/// Weighs the spread of the boxes' fills, at short and at long names.
const IMBALANCE_COST: f64 = 2.5;

/// Kinds of place to cut a message, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A click point, `\f`.
    Click,
    /// An explicit line break, `\N`.
    Line,
    /// After `.`, `!` or `?` and any closing quotes, before a capital.
    Sentence,
    /// After `;`, `:` or `--`, or after a full stop that ends no sentence.
    Clause,
    /// After `,`.
    Comma,
    /// Any other space, before a conjunction or relative pronoun.
    Phrase,
    /// Any other space.
    Word,
}

impl Kind {
    const fn cost(self) -> f64 {
        match self {
            Self::Click | Self::Line => 0.0,
            Self::Sentence => 10.0,
            Self::Clause => 20.0,
            Self::Comma => 23.0,
            Self::Phrase => 35.0,
            Self::Word => 40.0,
        }
    }

    /// A place the text already pauses at.
    const fn authored(self) -> bool {
        matches!(self, Self::Click | Self::Line)
    }
}

/// A place to cut a message's English text, in its Shift-JIS bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    /// Where the box before it ends.
    pub end: usize,
    /// Where the next box starts, right after the gap. Escapes after it, such as a size or a
    /// term mark, stay with the next box.
    pub start: usize,
    pub kind: Kind,
    /// Inside a quotation.
    quoted: bool,
    /// The box before it ends on an article, preposition, possessive or conjunction.
    dangling: bool,
    /// The `\s` size in force at the cut, as a percentage, which the next box repeats.
    size: Option<u32>,
}

/// A story message that shows over `cuts.len() + 1` boxes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    /// The script's archive ID.
    pub script: u32,
    /// The message ID.
    pub message: u32,
    pub cuts: Vec<Cut>,
}

#[derive(Debug, thiserror::Error)]
pub enum SplitError {
    #[error("script {script:#x} message {message}: needs a split, but shows in {reveals} parts")]
    PartialReveal {
        script: u32,
        message: u32,
        reveals: usize,
    },
    #[error("script {script:#x} message {message}: no end to its sequence")]
    NoEnd { script: u32, message: u32 },
    #[error("script {script:#x} message {message}: {source}")]
    Text {
        script: u32,
        message: u32,
        source: psb::StringError,
    },
}

/// Splits every story message of `scripts` that doesn't fit one box with some names, measured
/// with the metrics `pro` and the values `names` of `％Ａ` to `％Ｄ`.
///
/// Returns the split messages, and those that can't be split: too long for [`BOXES_MAX`] boxes, or
/// in a script without enough read flags for its boxes.
///
/// The developer test scripts keep their Japanese and are left alone.
///
/// # Errors
///
/// Fails when a message that needs a split shows in partial reveals or has no end.
pub fn split(
    scripts: &mut [(u32, Script)],
    pro: &Pro,
    names: &FixedNames,
) -> Result<(Vec<Split>, Vec<Misfit>), SplitError> {
    let fit = Fit::new(pro, names);
    let bases: BTreeSet<u32> = scripts
        .iter()
        .map(|(_, script)| script.read_flag_base)
        .collect();
    let mut splits = Vec::new();
    let mut misfits = Vec::new();
    for (id, script) in scripts.iter_mut() {
        if TEST_SCRIPTS.contains(id) {
            continue;
        }
        let mut found = Vec::new();
        for message in script.messages() {
            let Some(text) = script.text_at(message.at) else {
                continue;
            };
            let text = text.as_bytes();
            if fit.fits_every_name(text) {
                continue;
            }
            let cuts = match choose(*id, message.id, text, &fit) {
                Ok(cuts) => cuts,
                Err(what) => {
                    misfits.push(Misfit {
                        at: (*id, message.id),
                        text: text.to_vec(),
                        what,
                    });
                    continue;
                }
            };
            let boxes = box_texts(text, &cuts);
            found.push((message, boxes, cuts));
        }
        if found.is_empty() {
            continue;
        }
        let needed: usize = found.iter().map(|(_, boxes, _)| boxes.len() - 1).sum();
        let mut flags = free_read_flags(script, &bases).into_iter();
        let free = flags.len();
        if free < needed {
            let what = format!(
                "needs another message box. The {} texts of its script that do take {needed}, but \
                 the script has room for {free}. Shorten them to fit one box, until {} are left.",
                found.len(),
                free.min(found.len()),
            );
            misfits.extend(found.iter().map(|(message, boxes, _)| Misfit {
                at: (*id, message.id),
                text: boxes.join(&b' '),
                what: what.clone(),
            }));
            continue;
        }
        let ids: Vec<Vec<u32>> = found
            .iter()
            .map(|(_, boxes, _)| flags.by_ref().take(boxes.len() - 1).collect())
            .collect();
        for ((message, boxes, _), ids) in found.iter().zip(&ids).rev() {
            insert(script, message, boxes, ids).map_err(|error| error.at(*id, message.id))?;
        }
        let highest = ids.iter().flatten().max().map_or(0, |id| id + 1);
        script.message_count = script.message_count.max(highest);
        splits.extend(found.into_iter().map(|(message, _, cuts)| Split {
            script: *id,
            message: message.id,
            cuts,
        }));
    }
    Ok((splits, misfits))
}

/// The cuts that split `text`, the text of `message` in `script`, into boxes that fit with every
/// name, or why there are none.
fn choose(script: u32, message: u32, text: &[u8], fit: &Fit) -> Result<Vec<Cut>, String> {
    let chosen = CHOSEN
        .iter()
        .find(|chosen| (chosen.0, chosen.1, chosen.2) == (script, message, text.len()))
        .and_then(|chosen| cuts(text).into_iter().find(|cut| cut.start == chosen.3));
    let cuts = if let Some(cut) = chosen {
        vec![cut]
    } else {
        let lines = fit.long(text).lines;
        let room = BOXES_MAX * BOX_LINES;
        if lines > room {
            return Err(format!(
                "takes {lines} lines{}. A message has room for {room}, in {BOXES_MAX} boxes. {}",
                wrap::with_names(text),
                shorten(wrap::letters(text), lines, room)
            ));
        }
        plan(text, fit).ok_or_else(|| {
            format!(
                "doesn't break into {BOXES_MAX} message boxes of {BOX_LINES} lines and {BOX_BYTES} \
                 bytes{}. Shorten it, or give it more spaces to break at.",
                wrap::with_names(text)
            )
        })?
    };
    if box_texts(text, &cuts)
        .iter()
        .all(|text| fit.fits_every_name(text))
    {
        Ok(cuts)
    } else {
        Err(
            "overflows its message boxes with some lengths of the player's name. Shorten it by a \
             few letters."
                .to_owned(),
        )
    }
}

/// The names a text is measured with, for the metrics `pro`.
pub struct Fit<'a> {
    pro: &'a Pro,
    names: &'a FixedNames,
    widest: u8,
    narrowest: u8,
}

/// A text's lines and fill with one set of names, over every value of `％Ａ` to `％Ｄ`.
#[derive(Debug, Clone, Copy)]
struct Measure {
    lines: usize,
    /// The text's width in lines, at its narrowest and at its widest.
    fill_min: f64,
    fill_max: f64,
}

impl<'a> Fit<'a> {
    #[must_use]
    pub fn new(pro: &'a Pro, names: &'a FixedNames) -> Self {
        Self {
            pro,
            names,
            widest: wrap::widest_letter(pro),
            narrowest: wrap::narrowest_letter(pro),
        }
    }

    /// Whether `text` fits a box for every pair of name lengths of the widest letter, and every
    /// value of `％Ａ` to `％Ｄ`.
    #[must_use]
    pub fn fits_every_name(&self, text: &[u8]) -> bool {
        let placeholders = wrap::placeholders(text);
        let lengths = |placeholder| {
            if placeholders.contains(&placeholder) {
                1..=NAME_MAX
            } else {
                NAME_MAX..=NAME_MAX
            }
        };
        let name = [self.widest; NAME_MAX];
        lengths(Placeholder::Surname).all(|surname| {
            lengths(Placeholder::Given).all(|given| {
                fixed_names(self.names, &placeholders)
                    .into_iter()
                    .all(|fixed| {
                        let names = Names {
                            surname: &name[..surname],
                            given: &name[..given],
                            fixed,
                        };
                        wrap::fits_box(&wrap::expand(text, names), self.pro)
                    })
            })
        })
    }

    /// Whether `text` fits a box with the longest names of the widest letter.
    fn fits_longest(&self, text: &[u8]) -> bool {
        let name = [self.widest; NAME_MAX];
        fixed_names(self.names, &wrap::placeholders(text))
            .into_iter()
            .all(|fixed| {
                let names = Names {
                    surname: &name,
                    given: &name,
                    fixed,
                };
                wrap::fits_box(&wrap::expand(text, names), self.pro)
            })
    }

    /// `text` measured with both names `name`.
    fn measure(&self, text: &[u8], name: &[u8]) -> Measure {
        let mut measure = Measure {
            lines: 0,
            fill_min: f64::MAX,
            fill_max: 0.0,
        };
        for fixed in fixed_names(self.names, &wrap::placeholders(text)) {
            let names = Names {
                surname: name,
                given: name,
                fixed,
            };
            let lines = wrap::layout(&wrap::expand(text, names), self.pro);
            let width: i32 = lines.iter().map(|line| line.width).sum();
            let fill = f64::from(width) / f64::from(BOX_WIDTH);
            measure.lines = measure.lines.max(lines.len());
            measure.fill_min = measure.fill_min.min(fill);
            measure.fill_max = measure.fill_max.max(fill);
        }
        measure
    }

    fn short(&self, text: &[u8]) -> Measure {
        self.measure(text, &[self.narrowest])
    }

    fn long(&self, text: &[u8]) -> Measure {
        self.measure(text, &[self.widest; NAME_MAX])
    }
}

/// Every choice of `names` for the `％Ａ` to `％Ｄ` among `placeholders`. A placeholder that
/// appears twice reads the same variable, so it takes the same value.
fn fixed_names<'a>(names: &'a FixedNames, placeholders: &[Placeholder]) -> Vec<[&'a [u8]; 4]> {
    let mut choices = vec![[&b""[..]; 4]];
    for (token, values) in names.iter().enumerate() {
        if !placeholders.contains(&Placeholder::Fixed(token)) {
            continue;
        }
        choices = choices
            .into_iter()
            .flat_map(|choice| {
                values.iter().map(move |value| {
                    let mut choice = choice;
                    choice[token] = value;
                    choice
                })
            })
            .collect();
    }
    choices
}

/// The set of cuts that splits `text` into the fewest boxes that fit with the longest names, at
/// the lowest cost, or `None` when no set of fewer than [`BOXES_MAX`] cuts does.
fn plan(text: &[u8], fit: &Fit) -> Option<Vec<Cut>> {
    let mut boxes = Boxes {
        text,
        cuts: cuts(text),
        fit,
        measured: HashMap::new(),
    };
    let fits_one_box = fit.short(text).fill_min <= ONE_BOX_FILL;
    let best = (1..BOXES_MAX).find_map(|count| {
        let mut best: Option<(f64, Vec<usize>)> = None;
        for chosen in boxes.combinations(None, count) {
            let Some(cost) = boxes.cost(&chosen, fits_one_box) else {
                continue;
            };
            if best.as_ref().is_none_or(|(lowest, _)| cost < *lowest) {
                best = Some((cost, chosen));
            }
        }
        best.map(|(_, chosen)| chosen)
    })?;
    Some(best.into_iter().map(|cut| boxes.cuts[cut]).collect())
}

/// The boxes a text may be cut into, each measured once.
struct Boxes<'a> {
    text: &'a [u8],
    cuts: Vec<Cut>,
    fit: &'a Fit<'a>,
    /// By the cuts before and after the box. `None` when it doesn't fit with the longest names.
    measured: HashMap<(Option<usize>, Option<usize>), Option<Measures>>,
}

/// A box measured with short and with long names.
#[derive(Debug, Clone, Copy)]
struct Measures {
    short: Measure,
    long: Measure,
}

impl Boxes<'_> {
    fn measure(&mut self, before: Option<usize>, after: Option<usize>) -> Option<Measures> {
        *self.measured.entry((before, after)).or_insert_with(|| {
            let cut = |index: Option<usize>| index.map(|index| &self.cuts[index]);
            let text = box_text(self.text, cut(before), cut(after));
            self.fit.fits_longest(&text).then(|| Measures {
                short: self.fit.short(&text),
                long: self.fit.long(&text),
            })
        })
    }

    /// Every way to choose `count` of the cuts after the cut `before`, in order, whose boxes fit
    /// with the longest names.
    fn combinations(&mut self, before: Option<usize>, count: usize) -> Vec<Vec<usize>> {
        if count == 0 {
            let last = self.measure(before, None);
            return last.map(|_| Vec::new()).into_iter().collect();
        }
        let mut found = Vec::new();
        for next in before.map_or(0, |cut| cut + 1)..self.cuts.len() {
            // A box that ends later only holds more.
            if self.measure(before, Some(next)).is_none() {
                break;
            }
            let rest = self.combinations(Some(next), count - 1);
            found.extend(rest.into_iter().map(|rest| [vec![next], rest].concat()));
        }
        found
    }

    /// The cost of cutting the text at `chosen`, or `None` when a box doesn't fit with the longest
    /// names.
    fn cost(&mut self, chosen: &[usize], fits_one_box: bool) -> Option<f64> {
        let ends = || chosen.iter().copied().map(Some);
        let boxes: Vec<Measures> = std::iter::once(None)
            .chain(ends())
            .zip(ends().chain([None]))
            .map(|(before, after)| self.measure(before, after))
            .collect::<Option<_>>()?;
        let short: Vec<Measure> = boxes.iter().map(|measures| measures.short).collect();
        let long: Vec<Measure> = boxes.iter().map(|measures| measures.long).collect();
        let cuts: Vec<Cut> = chosen.iter().map(|&cut| self.cuts[cut]).collect();
        Some(cost(&cuts, &short, &long, fits_one_box))
    }
}

/// The cost of cutting a text at `cuts` into boxes that measure `short` with short names and
/// `long` with long ones.
fn cost(cuts: &[Cut], short: &[Measure], long: &[Measure], fits_one_box: bool) -> f64 {
    let mut cost = 0.0;
    for cut in cuts {
        cost += cut.kind.cost();
        if cut.dangling {
            cost += DANGLING_COST;
        }
        if cut.quoted {
            cost += QUOTED_COST;
        }
        if fits_one_box && cut.kind >= Kind::Clause {
            cost += NEEDLESS_COST;
        }
    }
    for (index, measure) in short.iter().enumerate() {
        let beside = index.checked_sub(1).into_iter().chain([index]);
        let authored = beside
            .filter_map(|at| cuts.get(at))
            .all(|cut| cut.kind.authored());
        let pick = |(plain, authored_cost): (f64, f64)| {
            if authored { authored_cost } else { plain }
        };
        let lonely = [short, long].into_iter().any(|boxes| {
            boxes[index].lines == 1 && boxes.iter().any(|other| other.lines == BOX_LINES)
        });
        if measure.fill_min < STUB_FILL {
            cost += pick(STUB_COST);
        } else if lonely {
            cost += pick(LONELY_COST);
        } else if measure.fill_min < HALF_EMPTY_FILL {
            cost += pick(HALF_EMPTY_COST);
        }
    }
    let short_fills: Vec<f64> = short.iter().map(|measure| measure.fill_min).collect();
    let long_fills: Vec<f64> = long.iter().map(|measure| measure.fill_max).collect();
    let spread = imbalance(&short_fills) + imbalance(&long_fills);
    IMBALANCE_COST.mul_add(spread, cost)
}

/// The spread of `fills`, from 0 when they are equal to 1.
fn imbalance(fills: &[f64]) -> f64 {
    let most = fills.iter().copied().fold(0.0, f64::max);
    let least = fills.iter().copied().fold(f64::MAX, f64::min);
    (most - least) / fills.iter().sum::<f64>()
}

/// The text of each box when `text` is cut at `cuts`.
fn box_texts(text: &[u8], cuts: &[Cut]) -> Vec<Vec<u8>> {
    let ends = || cuts.iter().map(Some);
    std::iter::once(None)
        .chain(ends())
        .zip(ends().chain([None]))
        .map(|(before, after)| box_text(text, before, after))
        .collect()
}

/// The text of the box between two cuts of `text`, or from its start or to its end.
fn box_text(text: &[u8], before: Option<&Cut>, after: Option<&Cut>) -> Vec<u8> {
    let (start, size) = before.map_or((0, None), |cut| (cut.start, cut.size));
    let end = after.map_or(text.len(), |cut| cut.end);
    let mut part = size.map_or_else(Vec::new, |size| format!(r"\s{size}").into_bytes());
    part.extend_from_slice(&text[start..end]);
    part
}

/// What a piece of text shows as, for finding cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Glyph {
    Char(u8),
    Name,
    /// A double-byte character, by its Shift-JIS code.
    Wide(u16),
    Click,
    Line,
}

impl Glyph {
    pub(crate) const fn gap(self) -> bool {
        matches!(self, Self::Char(b' ') | Self::Click | Self::Line)
    }

    pub(crate) const fn letter(self) -> Option<u8> {
        match self {
            Self::Char(byte) if byte.is_ascii_alphabetic() => Some(byte),
            _ => None,
        }
    }
}

/// A glyph of a text, the bytes it takes, and what is in force there.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Unit {
    pub(crate) at: usize,
    pub(crate) end: usize,
    pub(crate) glyph: Glyph,
    /// Inside a Dangopedia term mark, `\D<entry>;` to `\D;`.
    pub(crate) term: bool,
    pub(crate) quoted: bool,
    size: Option<u32>,
}

/// The glyphs of `text`. Escapes other than clicks and line breaks show as nothing.
pub(crate) fn units(text: &[u8]) -> Vec<Unit> {
    let mut units = Vec::new();
    let (mut term, mut quoted, mut size) = (false, false, None);
    let mut i = 0;
    while i < text.len() {
        let at = i;
        let byte = text[i];
        let glyph = if byte == b'\\' {
            let letter = text.get(i + 1).copied().unwrap_or(0);
            i += 2;
            match letter {
                b'f' => Glyph::Click,
                b'N' | b'n' | b'r' => Glyph::Line,
                b'D' | b's' | b'S' => {
                    let digits = text[i..]
                        .iter()
                        .take_while(|byte| byte.is_ascii_digit())
                        .count();
                    let value = text[i..i + digits]
                        .iter()
                        .fold(0, |value, digit| value * 10 + u32::from(digit - b'0'));
                    i += digits;
                    if letter == b'D' {
                        term = digits > 0;
                        i += usize::from(text.get(i) == Some(&b';'));
                    } else {
                        size = (value != 0 && value != 100).then_some(value);
                    }
                    continue;
                }
                _ => continue,
            }
        } else if wrap::placeholder_at(text, i).is_some() {
            i += 4;
            Glyph::Name
        } else if wrap::is_lead_byte(byte) {
            let trail = text.get(i + 1).copied().unwrap_or(0);
            i += 2;
            Glyph::Wide(u16::from_be_bytes([byte, trail]))
        } else {
            i += 1;
            if byte == b'"' {
                quoted = !quoted;
            }
            Glyph::Char(byte)
        };
        units.push(Unit {
            at,
            end: i,
            glyph,
            term,
            quoted,
            size,
        });
    }
    units
}

/// Every place `text` may be cut: each run of spaces, clicks and line breaks between two glyphs,
/// outside a Dangopedia term.
fn cuts(text: &[u8]) -> Vec<Cut> {
    let units = units(text);
    let mut cuts = Vec::new();
    let mut gap = 1;
    while gap < units.len() {
        if !units[gap].glyph.gap() {
            gap += 1;
            continue;
        }
        let next = gap
            + units[gap..]
                .iter()
                .take_while(|unit| unit.glyph.gap())
                .count();
        let Some(&first) = units.get(next) else {
            break;
        };
        let (before, run) = (&units[..gap], &units[gap..next]);
        let last = before[before.len() - 1];
        if units[gap].term && last.term {
            gap = next;
            continue;
        }
        let kind = if run.iter().any(|unit| unit.glyph == Glyph::Click) {
            Kind::Click
        } else if run.iter().any(|unit| unit.glyph == Glyph::Line) {
            Kind::Line
        } else {
            kind_before(before, first.glyph)
        };
        let following = word(units[next..].iter());
        let kind = if kind == Kind::Word && CONJUNCTIONS.contains(&following.as_str()) {
            Kind::Phrase
        } else {
            kind
        };
        let mut preceding = word(before.iter().rev());
        preceding = preceding.chars().rev().collect();
        cuts.push(Cut {
            end: units[gap].at,
            start: run[run.len() - 1].end,
            kind,
            quoted: last.quoted && last.glyph != Glyph::Char(b'"'),
            dangling: kind >= Kind::Phrase && FUNCTION_WORDS.contains(&preceding.as_str()),
            size: last.size,
        });
        gap = next;
    }
    cuts
}

/// The letters `units` start with, in lower case.
fn word<'a>(units: impl Iterator<Item = &'a Unit>) -> String {
    units
        .map_while(|unit| unit.glyph.letter())
        .map(|letter| char::from(letter.to_ascii_lowercase()))
        .collect()
}

const fn is_closing(byte: u8) -> bool {
    matches!(byte, b'"' | b'\'' | b')' | b'*')
}

/// The kind of cut after `before`, looking past up to 2 closing quotes, when `next` follows it.
fn kind_before(before: &[Unit], next: Glyph) -> Kind {
    let closers = before
        .iter()
        .rev()
        .take(2)
        .take_while(|unit| matches!(unit.glyph, Glyph::Char(byte) if is_closing(byte)))
        .count();
    let before = &before[..before.len() - closers];
    let Some((last, rest)) = before.split_last() else {
        return Kind::Word;
    };
    let mut word: Vec<u8> = rest
        .iter()
        .rev()
        .map_while(|unit| unit.glyph.letter())
        .collect();
    word.reverse();
    let capital = match next {
        Glyph::Char(byte) => {
            // A byte past ASCII is a letter or mark such as `É` or `¿`, or rarely a small letter.
            byte.is_ascii_uppercase()
                || !byte.is_ascii()
                || matches!(byte, b'"' | b'*' | b'(' | b'\'')
        }
        _ => true,
    };
    match last.glyph {
        Glyph::Char(b'.' | b'!' | b'?') => {
            if ABBREVIATIONS.contains(&word.as_slice()) || !capital {
                Kind::Clause
            } else {
                Kind::Sentence
            }
        }
        Glyph::Char(b';' | b':') => Kind::Clause,
        Glyph::Char(b',') => Kind::Comma,
        Glyph::Char(b'-')
            if rest
                .last()
                .is_some_and(|unit| unit.glyph == Glyph::Char(b'-')) =>
        {
            Kind::Clause
        }
        _ => Kind::Word,
    }
}

/// Read flags for new messages, as IDs past the script's base: first the spare bits after its
/// message count, then IDs inside the count that no message or choice uses.
fn free_read_flags(script: &Script, bases: &BTreeSet<u32>) -> Vec<u32> {
    let base = script.read_flag_base;
    let aligned_end = (base + script.message_count).next_multiple_of(READ_FLAG_ALIGN);
    let next_base = bases
        .range(base + 1..)
        .next()
        .copied()
        .unwrap_or(aligned_end);
    let mut used = BTreeSet::new();
    for (at, instruction) in script.instructions.iter().enumerate() {
        match (instruction, script.instructions.get(at + 2)) {
            (Instruction::Message(id), _) => {
                used.insert(*id);
            }
            (Instruction::Int(id), Some(Instruction::Op(SHOW))) => {
                used.extend(u32::try_from(*id));
            }
            _ => {}
        }
    }
    let spare = script.message_count..aligned_end.min(next_base) - base;
    let unused = (0..script.message_count).filter(|id| !used.contains(id));
    spare.chain(unused).collect()
}

/// Why one message couldn't take its boxes.
enum InsertError {
    PartialReveal(usize),
    NoEnd,
    Text(psb::StringError),
}

impl InsertError {
    fn at(self, script: u32, message: u32) -> SplitError {
        match self {
            Self::PartialReveal(reveals) => SplitError::PartialReveal {
                script,
                message,
                reveals,
            },
            Self::NoEnd => SplitError::NoEnd { script, message },
            Self::Text(source) => SplitError::Text {
                script,
                message,
                source,
            },
        }
    }
}

/// Gives `message` the first of `boxes`, and follows it with a message per later box, with the
/// read flags `ids`.
fn insert(
    script: &mut Script,
    message: &psb::Message,
    boxes: &[Vec<u8>],
    ids: &[u32],
) -> Result<(), InsertError> {
    let reveals = reveal::reveals(script, message.at);
    if reveals.len() > 1 {
        return Err(InsertError::PartialReveal(reveals.len()));
    }
    let end = script.instructions[message.at + 1..]
        .iter()
        .position(|instruction| *instruction == Instruction::Op(END))
        .map(|offset| message.at + 1 + offset)
        .ok_or(InsertError::NoEnd)?;
    // A segment would count the click points of the first box alone.
    if let Some(&reveal) = reveals.first() {
        script.instructions[reveal - 2] = Instruction::Int(WHOLE_TEXT);
    }
    let string = |text: &[u8]| {
        SjisString::from_bytes(text.to_vec())
            .map(Instruction::Str)
            .map_err(InsertError::Text)
    };
    script.instructions[message.at + 1] = string(&boxes[0])?;
    let speaker = script.instructions[message.at + 2].clone();

    let mut later = Vec::new();
    for (text, &id) in boxes[1..].iter().zip(ids) {
        let read_id = i32::try_from(id).expect("read flags fit an i32");
        later.extend([
            Instruction::Continuation(id),
            string(text)?,
            speaker.clone(),
            Instruction::Int(read_id),
            Instruction::Int(1),
            Instruction::Op(SHOW),
            Instruction::Op(SHOW_TEXT),
            Instruction::Op(CLICK_WAIT),
            Instruction::Int(0),
            Instruction::Op(END),
        ]);
    }
    script.instructions.splice((end + 1)..=end, later);
    Ok(())
}

#[cfg(test)]
mod tests {
    use font::{Metrics, Pro};
    use psb::{ENTRY_POINTS, Instruction, Script, SjisString};

    use super::*;

    const REVEAL: u8 = 0x1C;
    const SLOTS: u32 = 8064;

    /// A font whose every ASCII glyph is 16 px, except `W` at 32: 53 glyphs fill a line, 51 the
    /// last line.
    fn pro() -> Pro {
        let mut bytes = SLOTS.to_le_bytes().to_vec();
        bytes.resize(16 + SLOTS as usize * 3, 0);
        let mut pro = Pro::parse(&bytes).expect("parses");
        for code in (0x20..0x7F).chain([0x8140]) {
            let advance = if code == u16::from(b'W') { 32 } else { 16 };
            pro.set(
                code,
                Metrics {
                    left: 0,
                    top: 0,
                    advance,
                },
            )
            .expect("has a slot");
        }
        pro
    }

    /// Every value of `％Ａ` to `％Ｄ` that the tests' messages use.
    fn names() -> FixedNames {
        [
            vec![b"Girl".to_vec(), b"Furukawa".to_vec()],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ]
    }

    fn string(text: &str) -> Instruction {
        Instruction::Str(SjisString::encode(text).expect("encodes"))
    }

    fn message(id: u32, text: &str) -> Vec<Instruction> {
        let id_operand = i32::try_from(id).expect("small");
        vec![
            Instruction::Message(id),
            string(text),
            string("Speaker"),
            Instruction::Int(id_operand),
            Instruction::Int(1),
            Instruction::Op(SHOW),
            Instruction::Op(SHOW_TEXT),
            Instruction::Op(CLICK_WAIT),
            Instruction::Int(0),
            Instruction::Op(END),
        ]
    }

    fn script(base: u32, count: u32, messages: &[Vec<Instruction>]) -> Script {
        Script {
            hash: 0,
            read_flag_base: base,
            message_count: count,
            entry_points: [None; ENTRY_POINTS],
            timestamp: [0; 8],
            instructions: messages.concat(),
        }
    }

    /// Four-letter words: 10 to a line, so 30 fill a box.
    fn words(count: usize) -> String {
        vec!["abcd"; count].join(" ")
    }

    /// The boxes the message `text` shows in, as texts.
    fn boxes_of(text: &str) -> Vec<String> {
        let mut scripts = vec![(0x10, script(0, 1, &[message(0, text)]))];
        split(&mut scripts, &pro(), &names()).expect("splits");
        scripts[0]
            .1
            .messages()
            .into_iter()
            .map(|message| message.text)
            .collect()
    }

    #[test]
    fn a_long_message_continues_in_messages_of_its_own() {
        let first = format!("{}.", words(20));
        let second = format!("Abcd {}", words(14));
        let long = format!("{first} {second}");
        let mut scripts = vec![
            (
                0x10,
                script(
                    0,
                    3,
                    &[
                        message(0, "Short."),
                        message(1, &long),
                        message(2, "After."),
                    ],
                ),
            ),
            (0x20, script(128, 1, &[message(0, "Other script.")])),
        ];
        let (splits, _) = split(&mut scripts, &pro(), &names()).expect("splits");
        assert_eq!(splits.len(), 1);
        assert_eq!((splits[0].script, splits[0].message), (0x10, 1));
        assert_eq!(splits[0].cuts[0].kind, Kind::Sentence);

        let script = &scripts[0].1;
        assert_eq!(script.message_count, 4);
        let messages = script.messages();
        let texts: Vec<_> = messages.iter().map(|m| (m.id, m.text.as_str())).collect();
        assert_eq!(
            texts,
            [
                (0, "Short."),
                (1, first.as_str()),
                (3, second.as_str()),
                (2, "After.")
            ]
        );
        assert_eq!(messages[2].speaker, "Speaker");
        assert_eq!(
            script.instructions[messages[2].at],
            Instruction::Continuation(3)
        );
        assert_eq!(script.instructions[messages[2].at + 3], Instruction::Int(3));
        assert_eq!(
            script.instructions[messages[2].at - 2..messages[2].at],
            [Instruction::Int(0), Instruction::Op(END)]
        );
        let bytes = script.to_bytes().expect("encodes");
        assert_eq!(Script::parse(&bytes).expect("parses"), *script);
        assert_eq!(scripts[1].1.messages()[0].text, "Other script.");
    }

    #[test]
    fn a_message_that_overflows_only_with_long_names_splits_for_everyone() {
        // 85 glyphs fit 2 lines with 1-letter names, and need a 4th line with two 16-letter W
        // names.
        let text = format!("＊Ａ {}, ＊Ｂ {}", words(14), words(16));
        let boxes = boxes_of(&text);
        assert_eq!(boxes.len(), 2);
        assert!(boxes[0].ends_with(','));
        assert_eq!(boxes_of(&words(30)), [words(30)]);
    }

    #[test]
    fn a_fixed_name_is_measured_with_its_real_values() {
        // The 3rd line holds 8 words and the longest ％Ａ, "Furukawa", within its 816 px. Sixteen
        // W would take it past.
        let text = format!("{} ％Ａ", words(28));
        assert_eq!(boxes_of(&text), [text]);
    }

    #[test]
    fn cuts_follow_the_texts_pauses() {
        let text = r#"One "Two." Three, four -- five; Mr. Six and the seven\f eight\Nnine"#;
        let kinds: Vec<_> = cuts(text.as_bytes())
            .iter()
            .map(|cut| (&text[cut.start..cut.start + 2], cut.kind, cut.dangling))
            .collect();
        assert_eq!(
            kinds,
            [
                ("\"T", Kind::Word, false),
                ("Th", Kind::Sentence, false),
                ("fo", Kind::Comma, false),
                ("--", Kind::Word, false),
                ("fi", Kind::Clause, false),
                ("Mr", Kind::Clause, false),
                ("Si", Kind::Clause, false),
                ("an", Kind::Phrase, false),
                ("th", Kind::Word, true),
                ("se", Kind::Word, true),
                ("ei", Kind::Click, false),
                ("ni", Kind::Line, false),
            ]
        );
        let quoted: Vec<_> = cuts(br#""Go on" and"#)
            .iter()
            .map(|cut| cut.quoted)
            .collect();
        assert_eq!(quoted, [true, false]);
    }

    #[test]
    fn a_pause_beats_a_better_balance() {
        // A sentence end after 12 words beats a comma after 18.
        let text = format!("{}. Abcd {}, {}", words(12), words(5), words(17));
        let boxes = boxes_of(&text);
        assert_eq!(boxes[0], format!("{}.", words(12)));
        // A click point beats a sentence end.
        let text = format!(r"{}\f {}. Abcd {}", words(12), words(5), words(17));
        assert_eq!(boxes_of(&text)[0], words(12));
    }

    #[test]
    fn a_term_is_never_cut() {
        let text = format!(r"{} \D3;{}\D; {}", words(15), words(20), words(3));
        let open = text.find(r"\D3;").expect("opens a term");
        let close = text.find(r"\D;").expect("closes a term");
        let cuts = cuts(text.as_bytes());
        assert!(cuts.iter().all(|cut| cut.end < open || cut.end > close));
        let boxes = boxes_of(&text);
        assert_eq!(boxes.len(), 2);
        assert!(
            boxes
                .iter()
                .any(|text| text.contains(r"\D3;") && text.contains(r"\D;"))
        );
    }

    #[test]
    fn a_later_box_keeps_the_print_size() {
        let text = format!(r"\s50{}", words(70));
        let boxes = boxes_of(&text);
        assert_eq!(boxes.len(), 2);
        assert!(boxes[1].starts_with(r"\s50abcd"));
    }

    #[test]
    fn spare_bits_run_out_into_unused_ids() {
        let long = words(40);
        // Base 0, count 126: two spare bits before 128, then the unused IDs 2 and 3.
        let mut messages = vec![message(0, &long), message(1, &long), message(4, &long)];
        messages.extend((5..126).map(|id| message(id, "x")));
        let mut scripts = vec![(0x10, script(0, 126, &messages))];
        let (splits, _) = split(&mut scripts, &pro(), &names()).expect("splits");
        assert_eq!(splits.len(), 3);
        let ids: Vec<u32> = scripts[0]
            .1
            .messages()
            .iter()
            .take(6)
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, [0, 126, 1, 127, 4, 2]);
        assert_eq!(scripts[0].1.message_count, 128);

        let crowded: Vec<_> = (0..128).map(|id| message(id, &long)).collect();
        let mut scripts = vec![(0x10, script(0, 128, &crowded))];
        let (splits, misfits) = split(&mut scripts, &pro(), &names()).expect("splits");
        assert_eq!((splits.len(), misfits.len()), (0, 128));
        assert_eq!(
            misfits[0].what,
            "needs another message box. The 128 texts of its script that do take 128, but the \
             script has room for 0. Shorten them to fit one box, until 0 are left."
        );
    }

    #[test]
    fn a_partial_reveal_stays_on_the_first_box_whole() {
        let long = words(40);
        let mut revealed = message(0, &long);
        revealed.splice(
            6..7,
            [
                Instruction::Int(0),
                Instruction::Int(1),
                Instruction::Op(REVEAL),
            ],
        );
        let mut scripts = vec![(0x10, script(0, 1, &[revealed.clone()]))];
        split(&mut scripts, &pro(), &names()).expect("splits");
        let split_script = &scripts[0].1;
        assert_eq!(split_script.instructions[6], Instruction::Int(WHOLE_TEXT));
        let second = split_script.messages()[1].at;
        assert_eq!(
            split_script.instructions[second + 6],
            Instruction::Op(SHOW_TEXT)
        );

        revealed.splice(
            9..9,
            [
                Instruction::Int(1),
                Instruction::Int(2),
                Instruction::Op(REVEAL),
            ],
        );
        let mut scripts = vec![(0x10, script(0, 1, &[revealed]))];
        assert!(matches!(
            split(&mut scripts, &pro(), &names()),
            Err(SplitError::PartialReveal { reveals: 2, .. })
        ));
    }

    #[test]
    fn texts_too_long_to_split_are_told_together() {
        let messages = [
            message(0, &"a".repeat(170)),
            message(1, "Short."),
            message(2, &format!("＊Ｂ {}", words(130))),
        ];
        let mut scripts = vec![(0x10, script(0, 3, &messages))];
        let (splits, misfits) = split(&mut scripts, &pro(), &names()).expect("splits");
        assert_eq!(splits, []);
        let what: Vec<_> = misfits
            .iter()
            .map(|misfit| (misfit.at, misfit.what.as_str()))
            .collect();
        assert_eq!(
            what,
            [
                (
                    (0x10, 0),
                    "doesn't break into 4 message boxes of 3 lines and 255 bytes. Shorten it, or \
                     give it more spaces to break at."
                ),
                (
                    (0x10, 2),
                    "takes 14 lines with the longest names. A message has room for 12, in 4 \
                     boxes. Shorten it by about 93 letters."
                ),
            ]
        );
    }

    /// The cut chosen for the English of `0xFF97995` 247 is no place to cut most translations.
    #[test]
    fn a_translation_of_a_message_with_a_chosen_cut_is_scored() {
        let (id, at, ..) = CHOSEN[0];
        let text = format!("{}. Abcd {}", words(18), words(19));
        let mut scripts = vec![(id, script(0, at + 1, &[message(at, &text)]))];
        let (splits, misfits) = split(&mut scripts, &pro(), &names()).expect("splits");
        assert_eq!(misfits, []);
        assert_eq!(splits[0].cuts[0].kind, Kind::Sentence);
    }

    #[test]
    fn test_scripts_are_left_alone() {
        let long = words(70);
        let mut scripts = vec![(TEST_SCRIPTS[0], script(0, 1, &[message(0, &long)]))];
        let (splits, misfits) = split(&mut scripts, &pro(), &names()).expect("splits");
        assert_eq!((splits, misfits), (Vec::new(), Vec::new()));
    }
}

/// Splits the real English scripts with the English font's `merged.pro`. Needs
/// `CLANNADVITA_VITA_DIR` and `CLANNADVITA_STEAM_DIR`, otherwise it skips.
/// `CLANNADVITA_REVIEW_DIR` makes it write `splits.tsv`, IDs and offsets only.
#[cfg(test)]
mod golden {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::path::PathBuf;
    use std::{env, fs};

    use psb::Instruction;
    use translation::Translation;

    use super::{CHOSEN, Kind, split};
    use crate::text::align::TEST_SCRIPTS;
    use crate::wrap::{self, Names};
    use crate::{NAME_MAX, write_text};

    #[test]
    fn story_messages_split_into_boxes_that_fit() {
        let (Some(vita), Some(steam)) = (
            env::var_os("CLANNADVITA_VITA_DIR").map(PathBuf::from),
            env::var_os("CLANNADVITA_STEAM_DIR").map(PathBuf::from),
        ) else {
            eprintln!("skipped: set CLANNADVITA_VITA_DIR and CLANNADVITA_STEAM_DIR");
            return;
        };
        let translation = Translation::english().expect("the shipped translation");
        let written = write_text(&vita, &steam, &translation).expect("English text");
        let (mut scripts, metrics) = (written.text.scripts, written.fonts.merged);
        let (splits, misfits) =
            split(&mut scripts, &metrics, &written.payload.names).expect("splits");
        assert_eq!(misfits, []);

        // 37 messages need a 4th line with two 16-letter names, and 2 large-print ones are too
        // tall (docs/technical.md#split-messages). None needs a 3rd box.
        assert_eq!(splits.len(), 39);
        assert!(splits.iter().all(|split| split.cuts.len() == 1));
        let mut kinds = BTreeMap::new();
        for split in &splits {
            *kinds.entry(split.cuts[0].kind).or_insert(0) += 1;
        }
        assert_eq!(
            kinds,
            BTreeMap::from([
                (Kind::Click, 3),
                (Kind::Line, 2),
                (Kind::Sentence, 20),
                (Kind::Clause, 2),
                (Kind::Comma, 11),
                (Kind::Phrase, 1),
            ])
        );
        for (script, message, _, start) in CHOSEN {
            let chosen = splits
                .iter()
                .find(|split| (split.script, split.message) == (script, message));
            assert_eq!(chosen.map(|split| split.cuts[0].start), Some(start));
        }

        let continuations = scripts
            .iter()
            .flat_map(|(_, script)| &script.instructions)
            .filter(|instruction| matches!(instruction, Instruction::Continuation(_)))
            .count();
        assert_eq!(continuations, splits.len());

        // No box, with the longest names, outgrows the 256-byte buffers that expand them.
        let name = [b'W'; NAME_MAX];
        let longest = written.payload.names.each_ref().map(|values| {
            values
                .iter()
                .max_by_key(|value| value.len())
                .map_or(&b""[..], Vec::as_slice)
        });
        let names = Names {
            surname: &name,
            given: &name,
            fixed: longest,
        };
        let (bytes, script, message) = scripts
            .iter()
            .filter(|(id, _)| !TEST_SCRIPTS.contains(id))
            .flat_map(|(id, script)| {
                script.messages().into_iter().filter_map(move |message| {
                    let text = script.text_at(message.at)?;
                    let bytes = wrap::expand(text.as_bytes(), names).len();
                    Some((bytes, *id, message.id))
                })
            })
            .max()
            .expect("has messages");
        eprintln!(
            "{} messages split, longest box {bytes} bytes with the longest names ({script:#x} \
             {message})",
            splits.len()
        );
        assert!(bytes <= wrap::BOX_BYTES);

        let mut tsv = String::from("script\tmessage\tboxes\tstarts\tkinds\n");
        for split in &splits {
            let starts: Vec<_> = split.cuts.iter().map(|cut| cut.start.to_string()).collect();
            let kinds: Vec<_> = split
                .cuts
                .iter()
                .map(|cut| format!("{:?}", cut.kind))
                .collect();
            let _ = writeln!(
                tsv,
                "{:#x}\t{}\t{}\t{}\t{}",
                split.script,
                split.message,
                split.cuts.len() + 1,
                starts.join(","),
                kinds.join(",")
            );
        }
        if let Some(dir) = env::var_os("CLANNADVITA_REVIEW_DIR").map(PathBuf::from) {
            fs::create_dir_all(&dir).expect("review directory");
            fs::write(dir.join("splits.tsv"), tsv).expect("writes splits.tsv");
        }
    }
}
