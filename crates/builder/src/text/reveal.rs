//! Partial reveals: messages that show their text one `\f` segment at a time.
//!
//! After its `10`, such a message names each segment with `#k #id 1C`, k = 0, 1, …, with waits
//! between them: `12` for a click, `0F` for a timer, `3B` for a point in the voice. `1C` shows the
//! glyphs between the text's k-th and (k+1)-th `\f`, and `#-1` shows the whole text. A segment
//! past the text's last one leaves only the first glyph on screen, and a segment the script never
//! names never shows (`docs/technical.md#partial-reveals`).
//!
//! The Japanese always has one `\f` fewer than its message has segments. When the English has as
//! many, its pauses take the Japanese's reveals in order. Otherwise the English's pauses move to
//! where the Japanese segments end (`plan`). Each segment end takes a place the English already
//! pauses at, close to the same share of the text. A Japanese segment that shows nothing, such as
//! a lone space or bracket, loses its `1C` and keeps its waits.
//!
//! A message shows its whole text at once when no such places fit, when it splits into boxes
//! (`crate::split`), or when `WHOLE` names it. The first `1C` then takes `#-1`, and the other
//! `1C` go, with the click wait before each. Timed and voice waits and effects stay in place.

use psb::{Instruction, Script, SjisString, StringError};

use crate::split::{ABBREVIATIONS, Glyph, Unit, units};

const REVEAL: u8 = 0x1C;
const CLICK_WAIT: u8 = 0x12;
/// Ends a message's sequence: `#0 14`.
const END: u8 = 0x14;
const WHOLE_TEXT: i32 = -1;
const CLICK: &str = r"\f";
/// Closes a Dangopedia term. It stays with the text before a cut.
const TERM_END: &[u8] = br"\D;";

/// Messages that show their whole text, by script and message ID, judged by hand. Each Japanese
/// segment is one sound, and the English narrates them in sentences that are not those sounds.
const WHOLE: [(u32, u32); 2] = [(0x04F6_59A2, 114), (0x04F6_59A2, 127)];

// Shift-JIS codes of the marks the Japanese and the English pause at.
const IDEOGRAPHIC_SPACE: u16 = 0x8140;
/// `、` and `，`.
const COMMAS: [u16; 2] = [0x8141, 0x8143];
/// `。` and `．`.
const STOPS: [u16; 2] = [0x8142, 0x8144];
/// `？` and `！`.
const EXCLAMATIONS: [u16; 2] = [0x8148, 0x8149];
/// `…` and `‥`.
const ELLIPSES: [u16; 2] = [0x8163, 0x8164];
/// `―` and `─`.
const DASHES: [u16; 2] = [0x815C, 0x849F];
/// `「」『』`.
const BRACKETS: [u16; 4] = [0x8175, 0x8176, 0x8177, 0x8178];
/// `・`, `～`, and the marks above: full-width punctuation that is no word.
const OTHER_MARKS: [u16; 2] = [0x8145, 0x8160];

/// The cost of a cut sitting a whole text away from where its Japanese segment ends, in shares
/// of the text.
const SHIFT_COST: f64 = 2.0;
/// The most a cut may cost: its pause, its mismatch with the Japanese mark and its shift.
const MAX_CUT_COST: f64 = 1.6;
/// The cost of a cut at one of Steam's clicks: below any other, since Steam pauses there.
const CLICK_COST: f64 = -0.5;
/// The mismatch of a cut at a click with no mark before it.
const UNMARKED: f64 = 0.3;

/// How the partial reveals of a script were fitted to its English.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Fitted {
    /// Messages whose English pauses moved to the Japanese's segments.
    pub mapped: usize,
    /// Messages that show their whole text at once.
    pub whole: usize,
}

/// Makes every partial reveal of script `id` show all of its text. `japanese` is the script
/// before its English went in, and `one_box` tells whether a text fits one message box.
///
/// # Errors
///
/// Fails when a message's text with its new pauses is too long for a string literal.
pub fn fit(
    id: u32,
    script: &mut Script,
    japanese: &Script,
    one_box: impl Fn(&[u8]) -> bool,
) -> Result<Fitted, StringError> {
    let mut fitted = Fitted::default();
    for message in script.messages().into_iter().rev() {
        let reveals = reveals(script, message.at);
        let segments = message.text.matches(CLICK).count() + 1;
        let one_box = script
            .text_at(message.at)
            .is_some_and(|english| one_box(english.as_bytes()));
        // Several segments would span the boxes of a message that splits.
        let follows = reveals.len() == segments && (segments == 1 || one_box);
        if reveals.is_empty() || follows {
            continue;
        }
        let plan = script
            .text_at(message.at)
            .map(SjisString::as_bytes)
            .filter(|_| !WHOLE.contains(&(id, message.id)) && one_box)
            .zip(japanese.text_at(message.at))
            .and_then(|(english, original)| plan(original.as_bytes(), english, reveals.len()));
        if let Some(plan) = plan {
            follow(script, message.at, &reveals, plan)?;
            fitted.mapped += 1;
        } else {
            show_whole(script, &reveals);
            fitted.whole += 1;
        }
    }
    Ok(fitted)
}

/// Where each `1C` of the message whose `F1` is at `at` sits, in code order.
#[must_use]
pub fn reveals(script: &Script, at: usize) -> Vec<usize> {
    let sequence = script.instructions[at + 1..]
        .iter()
        .take_while(|instruction| {
            !matches!(instruction, Instruction::Message(_) | Instruction::Op(END))
        })
        .count();
    (at + 1..at + 1 + sequence)
        .filter(|&index| {
            matches!(
                script.instructions[index.saturating_sub(2)..=index],
                [
                    Instruction::Int(_),
                    Instruction::Int(_),
                    Instruction::Op(REVEAL)
                ]
            )
        })
        .collect()
}

fn show_whole(script: &mut Script, reveals: &[usize]) {
    let Some((&first, later)) = reveals.split_first() else {
        return;
    };
    for &reveal in later.iter().rev() {
        let pushes = reveal - 2;
        let start = if script.instructions[pushes - 1] == Instruction::Op(CLICK_WAIT) {
            pushes - 1
        } else {
            pushes
        };
        script.instructions.drain(start..=reveal);
    }
    script.instructions[first - 2] = Instruction::Int(WHOLE_TEXT);
}

/// Gives the message at `at` the text of `plan`, and removes the `1C` of each Japanese segment
/// that shows nothing. Its waits stay, clicks too: the Japanese waits there with nothing new on
/// screen.
fn follow(
    script: &mut Script,
    at: usize,
    reveals: &[usize],
    plan: Plan,
) -> Result<(), StringError> {
    script.instructions[at + 1] = Instruction::Str(SjisString::from_bytes(plan.text)?);
    let shown = plan.kept.iter().filter(|&&kept| kept).count();
    let kept = reveals.iter().zip(&plan.kept).filter(|&(_, &kept)| kept);
    for (segment, (&reveal, _)) in (0..).zip(kept) {
        let segment = if shown == 1 { WHOLE_TEXT } else { segment };
        script.instructions[reveal - 2] = Instruction::Int(segment);
    }
    for (&reveal, _) in reveals
        .iter()
        .zip(&plan.kept)
        .rev()
        .filter(|&(_, &kept)| !kept)
    {
        script.instructions.drain(reveal - 2..=reveal);
    }
    Ok(())
}

/// Where the English pauses, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pause {
    /// A line break, `\N`.
    Line,
    /// `...` or `…`, maybe followed by `!` or `?`.
    Ellipsis,
    /// `.`, `!` or `?` at the end of a sentence.
    Stop,
    /// The end of a sound, `*Bam*`.
    Sound,
    /// `─`, `―` or `--`.
    Dash,
    /// `;` or `:`.
    Clause,
    Comma,
}

impl Pause {
    const fn cost(self) -> f64 {
        match self {
            Self::Line | Self::Ellipsis | Self::Stop | Self::Sound => 0.0,
            Self::Dash => 0.2,
            Self::Clause => 0.4,
            Self::Comma => 0.6,
        }
    }

    /// The cost of ending the English segment for a Japanese one that ends on `japanese`. The
    /// English often ends a sentence where the Japanese has a comma, but seldom the other way.
    const fn mismatch(self, japanese: Option<Self>) -> f64 {
        match (japanese, self) {
            (Some(Self::Ellipsis), Self::Ellipsis)
            | (Some(Self::Stop), Self::Stop | Self::Sound)
            | (Some(Self::Comma), Self::Comma)
            | (Some(Self::Dash), Self::Dash) => 0.0,
            (Some(Self::Ellipsis | Self::Stop | Self::Dash), Self::Comma | Self::Clause) => 0.6,
            _ => 0.3,
        }
    }

    /// A one-word segment beside this pause would be a fragment of its phrase: the English goes
    /// on past a comma or colon here, and the Japanese does not pause the same way.
    const fn tears(self, japanese: Option<Self>) -> bool {
        matches!(self, Self::Comma | Self::Clause) && !matches!(japanese, Some(Self::Comma))
    }
}

/// A Japanese segment.
struct Beat {
    weight: u32,
    /// Shows a word, not only marks.
    words: bool,
    end: Option<Pause>,
}

/// The English text and segments that follow a message's Japanese segments.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    /// Whether each Japanese segment keeps its `1C`.
    kept: Vec<bool>,
    /// The English with a `\f` where each kept segment but the first starts.
    text: Vec<u8>,
}

/// The lowest cost of ending a Japanese segment at a cut, and the cut before it.
type Step = Option<(f64, Option<usize>)>;

/// A place to cut the English.
#[derive(Debug, Clone, Copy)]
struct Cut {
    /// The glyph the next segment starts with.
    before: usize,
    /// Where the `\f` goes.
    at: usize,
    /// The mark before it. Only one of Steam's clicks may have none.
    pause: Option<Pause>,
    /// Steam pauses here.
    click: bool,
    /// How much of the text comes before it.
    share: f64,
}

impl Cut {
    /// The cost of ending the English segment here for a Japanese one that ends on `japanese`.
    fn cost(&self, japanese: Option<Pause>) -> f64 {
        let mismatch = self
            .pause
            .map_or(UNMARKED, |pause| pause.mismatch(japanese));
        let pause = if self.click {
            CLICK_COST
        } else {
            self.pause.map_or(0.0, Pause::cost)
        };
        pause + mismatch
    }

    /// A one-word segment beside it would be a fragment. Steam's own clicks never tear.
    fn tears(&self, japanese: Option<Pause>) -> bool {
        !self.click && self.pause.is_some_and(|pause| pause.tears(japanese))
    }
}

/// The English text `english` cut where the `segments` segments of `japanese` end, or `None`
/// when the English has no fitting places to pause. Steam's own clicks go.
fn plan(japanese: &[u8], english: &[u8], segments: usize) -> Option<Plan> {
    let japanese = units(japanese);
    let parts: Vec<&[Unit]> = japanese.split(|unit| unit.glyph == Glyph::Click).collect();
    if parts.len() != segments {
        return None;
    }
    let kept: Vec<bool> = parts.iter().map(|part| weight(part) > 0).collect();
    let beats: Vec<Beat> = parts
        .iter()
        .filter(|part| weight(part) > 0)
        .map(|part| Beat {
            weight: weight(part),
            words: part.iter().any(|unit| is_word(unit.glyph)),
            end: mark(part),
        })
        .collect();
    let (last_beat, ends) = beats.split_last()?;
    if ends.is_empty() {
        return kept.contains(&false).then(|| Plan {
            kept,
            text: english.to_vec(),
        });
    }
    let total = f64::from(beats.iter().map(|beat| beat.weight).sum::<u32>());
    let targets: Vec<f64> = ends
        .iter()
        .scan(0, |done, beat| {
            *done += beat.weight;
            Some(f64::from(*done) / total)
        })
        .collect();

    let units = units(english);
    let shown = shown(&units);
    let cuts = cuts(english, &shown);
    // A segment of one word is no fragment when its pauses are strong, or match the Japanese.
    let fits =
        |beat: &Beat, from: Option<(&Cut, Option<Pause>)>, to: Option<(&Cut, Option<Pause>)>| {
            let tears = |cut: Option<(&Cut, Option<Pause>)>| {
                cut.is_some_and(|(cut, japanese)| cut.tears(japanese))
            };
            let part = &shown[from.map_or(0, |(cut, _)| cut.before)
                ..to.map_or(shown.len(), |(cut, _)| cut.before)];
            let words = words(part);
            (words > 0 || !beat.words) && (words != 1 || !(tears(from) || tears(to)))
        };
    // best[i][c]: the lowest cost of ending Japanese segment i at cut c, and the cut before.
    let mut best: Vec<Vec<Step>> = vec![vec![None; cuts.len()]; ends.len()];
    for (i, (beat, &target)) in ends.iter().zip(&targets).enumerate() {
        for (c, cut) in cuts.iter().enumerate() {
            let shift = (cut.share - target).abs();
            let cost = SHIFT_COST.mul_add(shift, cut.cost(beat.end));
            if cost > MAX_CUT_COST {
                continue;
            }
            let here = Some((cut, beat.end));
            let before = if i == 0 {
                fits(beat, None, here).then_some((0.0, None))
            } else {
                (0..c)
                    .filter_map(|p| {
                        let (total, _) = best[i - 1][p]?;
                        let previous = Some((&cuts[p], ends[i - 1].end));
                        fits(beat, previous, here).then_some((total, Some(p)))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
            };
            best[i][c] = before.map(|(total, p)| (total + cost, p));
        }
    }
    let (_, mut chosen) = best[ends.len() - 1]
        .iter()
        .enumerate()
        .filter_map(|(c, entry)| {
            let (total, _) = (*entry)?;
            let previous = Some((&cuts[c], ends[ends.len() - 1].end));
            fits(last_beat, previous, None).then_some((total, c))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let mut at = vec![cuts[chosen].at];
    for row in best[1..].iter().rev() {
        chosen = row[chosen].and_then(|(_, p)| p)?;
        at.push(cuts[chosen].at);
    }
    at.reverse();
    Some(Plan {
        kept,
        text: rewrite(english, &units, &at),
    })
}

/// A glyph of the English, and whether one of Steam's clicks comes right before it.
#[derive(Debug, Clone, Copy)]
struct Shown {
    unit: Unit,
    click: bool,
}

/// The glyphs of the English without Steam's clicks, each marked when a click comes before it
/// or before the spaces that lead to it.
fn shown(units: &[Unit]) -> Vec<Shown> {
    let mut shown = Vec::with_capacity(units.len());
    let mut click = false;
    for &unit in units {
        if unit.glyph == Glyph::Click {
            click = true;
            continue;
        }
        let gap = is_gap(unit.glyph);
        shown.push(Shown {
            unit,
            click: click && !gap,
        });
        click &= gap;
    }
    shown
}

/// Every place to cut `english`, whose glyphs are `shown`. A quotation is never cut, unless it
/// spans the whole text.
fn cuts(english: &[u8], shown: &[Shown]) -> Vec<Cut> {
    let quotes: Vec<usize> = (0..shown.len())
        .filter(|&i| shown[i].unit.glyph == Glyph::Char(b'"'))
        .collect();
    let visible: Vec<usize> = (0..shown.len())
        .filter(|&i| !is_gap(shown[i].unit.glyph))
        .collect();
    let quoted_whole =
        quotes.len() == 2 && quotes.first() == visible.first() && quotes.last() == visible.last();
    let weights: Vec<u32> = (0..=shown.len())
        .map(|end| weight_of(shown[..end].iter().map(|shown| shown.unit.glyph)))
        .collect();
    let total = f64::from(weights[shown.len()]);
    let mut cuts = Vec::new();
    for next in 1..shown.len() {
        let glyph = shown[next].unit.glyph;
        if is_gap(glyph) {
            continue;
        }
        let Some(last) = (0..next).rev().find(|&i| !is_gap(shown[i].unit.glyph)) else {
            continue;
        };
        let (previous, following) = (shown[last].unit, shown[next].unit);
        let inside = (previous.term && following.term)
            || (previous.quoted && previous.glyph != Glyph::Char(b'"') && !quoted_whole);
        let pause = if shown[last + 1..next]
            .iter()
            .any(|shown| shown.unit.glyph == Glyph::Line)
        {
            Some(Pause::Line)
        } else if inside {
            None
        } else {
            let before: Vec<Glyph> = shown[..=last]
                .iter()
                .map(|shown| shown.unit.glyph)
                .collect();
            pause_after(&before, glyph, last + 1 < next)
        };
        let click = shown[next].click;
        if pause.is_none() && !click {
            continue;
        }
        let mut at = shown[next - 1].unit.end;
        if english[at..].starts_with(TERM_END) {
            at += TERM_END.len();
        }
        cuts.push(Cut {
            before: next,
            at,
            pause,
            click,
            share: f64::from(weights[next]) / total,
        });
    }
    cuts
}

/// How the English pauses after `before` when `next` follows, after spaces when `gap`.
fn pause_after(before: &[Glyph], next: Glyph, gap: bool) -> Option<Pause> {
    let closers = before
        .iter()
        .rev()
        .take(2)
        .take_while(|glyph| matches!(glyph, Glyph::Char(b'"' | b'\'' | b')')))
        .count();
    let body = &before[..before.len() - closers];
    let (&last, rest) = body.split_last()?;
    let starts_word = is_word(next) || matches!(next, Glyph::Char(b'*' | b'-' | b'('));
    if !gap && (closers > 0 || !starts_word) {
        return None;
    }
    let stars = body
        .iter()
        .filter(|&&glyph| glyph == Glyph::Char(b'*'))
        .count();
    match last {
        Glyph::Char(b'*') => (stars % 2 == 0).then_some(Pause::Sound),
        Glyph::Char(b'!' | b'?') => {
            let stem = body
                .iter()
                .rposition(|&glyph| !is_exclamation(glyph))
                .map_or(&body[..0], |end| &body[..=end]);
            if ends_in_ellipsis(stem) {
                Some(Pause::Ellipsis)
            } else {
                gap.then_some(Pause::Stop)
            }
        }
        Glyph::Wide(code) if EXCLAMATIONS.contains(&code) => gap.then_some(Pause::Stop),
        Glyph::Char(b'.') if ends_in_ellipsis(body) => Some(Pause::Ellipsis),
        Glyph::Char(b'.') => {
            let backwards: Vec<u8> = rest
                .iter()
                .rev()
                .map_while(|glyph| glyph.letter())
                .collect();
            let abbreviation = ABBREVIATIONS
                .iter()
                .any(|abbreviation| abbreviation.iter().rev().eq(&backwards));
            (gap && !abbreviation).then_some(Pause::Stop)
        }
        Glyph::Wide(code) if ELLIPSES.contains(&code) => Some(Pause::Ellipsis),
        Glyph::Wide(code) if STOPS.contains(&code) => gap.then_some(Pause::Stop),
        Glyph::Wide(code) if DASHES.contains(&code) => Some(Pause::Dash),
        Glyph::Char(b'-') if rest.last() == Some(&Glyph::Char(b'-')) => Some(Pause::Dash),
        Glyph::Char(b',') => Some(Pause::Comma),
        Glyph::Wide(code) if COMMAS.contains(&code) => Some(Pause::Comma),
        Glyph::Char(b';' | b':') => gap.then_some(Pause::Clause),
        _ => None,
    }
}

/// What a Japanese segment ends on, past its closing brackets.
fn mark(part: &[Unit]) -> Option<Pause> {
    let glyphs: Vec<Glyph> = part
        .iter()
        .map(|unit| unit.glyph)
        .filter(|&glyph| !is_gap(glyph) && !is_bracket(glyph))
        .collect();
    let stem_end = glyphs.iter().rposition(|&glyph| !is_exclamation(glyph));
    let stem = stem_end.map_or(&glyphs[..0], |end| &glyphs[..=end]);
    if ends_in_ellipsis(stem) {
        return Some(Pause::Ellipsis);
    }
    if stem.len() < glyphs.len() {
        return Some(Pause::Stop);
    }
    match stem.last()? {
        Glyph::Wide(code) if STOPS.contains(code) => Some(Pause::Stop),
        Glyph::Wide(code) if COMMAS.contains(code) => Some(Pause::Comma),
        Glyph::Wide(code) if DASHES.contains(code) => Some(Pause::Dash),
        _ => None,
    }
}

fn ends_in_ellipsis(glyphs: &[Glyph]) -> bool {
    match glyphs {
        [.., Glyph::Wide(code)] => ELLIPSES.contains(code),
        [.., Glyph::Char(b'.'), Glyph::Char(b'.')] => true,
        _ => false,
    }
}

fn is_exclamation(glyph: Glyph) -> bool {
    match glyph {
        Glyph::Char(byte) => matches!(byte, b'!' | b'?'),
        Glyph::Wide(code) => EXCLAMATIONS.contains(&code),
        _ => false,
    }
}

fn is_gap(glyph: Glyph) -> bool {
    glyph.gap() || glyph == Glyph::Wide(IDEOGRAPHIC_SPACE)
}

fn is_bracket(glyph: Glyph) -> bool {
    matches!(glyph, Glyph::Wide(code) if BRACKETS.contains(&code))
}

/// A letter, digit, kana, kanji or name.
fn is_word(glyph: Glyph) -> bool {
    match glyph {
        // The single bytes past ASCII are accented letters (`font::charmap`).
        Glyph::Char(byte) => byte.is_ascii_alphanumeric() || !byte.is_ascii(),
        Glyph::Name => true,
        Glyph::Wide(code) => ![
            &COMMAS[..],
            &STOPS,
            &EXCLAMATIONS,
            &ELLIPSES,
            &DASHES,
            &BRACKETS,
            &OTHER_MARKS,
            &[IDEOGRAPHIC_SPACE],
        ]
        .concat()
        .contains(&code),
        Glyph::Click | Glyph::Line => false,
    }
}

/// How long a text reads: its glyphs past spaces and brackets, a run of one glyph counting once.
fn weight(part: &[Unit]) -> u32 {
    weight_of(part.iter().map(|unit| unit.glyph))
}

fn weight_of(glyphs: impl Iterator<Item = Glyph>) -> u32 {
    let mut weight = 0;
    let mut previous = None;
    for glyph in
        glyphs.filter(|&glyph| !is_gap(glyph) && !is_bracket(glyph) && glyph != Glyph::Click)
    {
        if previous != Some(glyph) {
            weight += 1;
        }
        previous = Some(glyph);
    }
    weight
}

/// How many words `part` shows: runs between spaces with a letter in them.
fn words(part: &[Shown]) -> usize {
    part.split(|shown| is_gap(shown.unit.glyph))
        .filter(|run| run.iter().any(|shown| is_word(shown.unit.glyph)))
        .count()
}

/// `english` without its clicks, with one at each of `at`.
fn rewrite(english: &[u8], units: &[Unit], at: &[usize]) -> Vec<u8> {
    let clicks: Vec<std::ops::Range<usize>> = units
        .iter()
        .filter(|unit| unit.glyph == Glyph::Click)
        .map(|unit| unit.at..unit.end)
        .collect();
    let mut text = Vec::with_capacity(english.len() + at.len() * CLICK.len());
    let mut cuts = at.iter().peekable();
    for (index, &byte) in english.iter().enumerate() {
        while cuts.next_if_eq(&&index).is_some() {
            text.extend_from_slice(CLICK.as_bytes());
        }
        if !clicks.iter().any(|click| click.contains(&index)) {
            text.push(byte);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use psb::{ENTRY_POINTS, SjisString};

    use super::*;

    const SHOW: u8 = 0x10;
    const TIMED_WAIT: u8 = 0x0F;
    const VOICE_WAIT: u8 = 0x3B;

    fn int(value: i32) -> Instruction {
        Instruction::Int(value)
    }

    fn op(code: u8) -> Instruction {
        Instruction::Op(code)
    }

    fn string(text: &str) -> Instruction {
        Instruction::Str(SjisString::encode(text).unwrap())
    }

    /// `F1[id] 'text' '' #id #1 10`, then `tail`.
    fn message(id: u32, text: &str, tail: &[Instruction]) -> Vec<Instruction> {
        let head = [
            Instruction::Message(id),
            string(text),
            string(""),
            int(id.try_into().unwrap()),
            int(1),
            op(SHOW),
        ];
        [&head[..], tail].concat()
    }

    fn script(messages: &[Vec<Instruction>]) -> Script {
        Script {
            hash: 0,
            read_flag_base: 0,
            message_count: 16,
            entry_points: [None; ENTRY_POINTS],
            timestamp: [0; 8],
            instructions: messages.concat(),
        }
    }

    /// Fits the English script `english`, which was `japanese` before its English went in, with
    /// every text fitting one box.
    fn fit_english(
        japanese: &[Vec<Instruction>],
        english: &[Vec<Instruction>],
    ) -> (Script, Fitted) {
        let mut fitted = script(english);
        let counts = fit(0, &mut fitted, &script(japanese), |_| true).unwrap();
        (fitted, counts)
    }

    const fn tally(mapped: usize, whole: usize) -> Fitted {
        Fitted { mapped, whole }
    }

    /// The tail of the opening's message 21: two segments, a timer between them.
    fn timed_tail() -> Vec<Instruction> {
        vec![
            int(0),
            int(1),
            op(REVEAL),
            int(1),
            int(800),
            op(TIMED_WAIT),
            int(1),
            int(2),
            op(REVEAL),
            op(CLICK_WAIT),
            int(0),
            op(END),
        ]
    }

    fn timed(text: &str) -> Vec<Instruction> {
        message(0, text, &timed_tail())
    }

    /// Three segments, a click wait and then a voice wait between them.
    fn clicked_tail() -> Vec<Instruction> {
        vec![
            int(0),
            int(4),
            op(REVEAL),
            op(CLICK_WAIT),
            int(1),
            int(5),
            op(REVEAL),
            int(1),
            int(2096),
            int(0),
            op(VOICE_WAIT),
            int(2),
            int(6),
            op(REVEAL),
            op(CLICK_WAIT),
            int(0),
            op(END),
        ]
    }

    fn clicked(text: &str) -> Vec<Instruction> {
        message(3, text, &clicked_tail())
    }

    fn plain(id: u32, text: &str) -> Vec<Instruction> {
        message(id, text, &[op(0x11), op(CLICK_WAIT), int(0), op(END)])
    }

    /// `timed` with its text shown whole: one `#-1` reveal and the timer.
    fn timed_whole(text: &str) -> Vec<Instruction> {
        message(
            0,
            text,
            &[
                int(WHOLE_TEXT),
                int(1),
                op(REVEAL),
                int(1),
                int(800),
                op(TIMED_WAIT),
                op(CLICK_WAIT),
                int(0),
                op(END),
            ],
        )
    }

    #[test]
    fn matching_pauses_keep_their_segments() {
        let japanese = [timed(r"最初、\f次に。"), clicked(r"一、\f二、\f三。")];
        let english = [
            timed(r"First, \fthen second."),
            clicked(r"One \ftwo \fthree."),
        ];
        let (fitted, counts) = fit_english(&japanese, &english);
        assert_eq!(counts, Fitted::default());
        assert_eq!(fitted, script(&english));
    }

    #[test]
    fn a_pause_the_english_has_takes_the_japanese_beat() {
        let (fitted, counts) = fit_english(
            &[timed(r"あいうえお…\fかきくけこさ")],
            &[timed("Some words here...then more words.")],
        );
        assert_eq!(counts, tally(1, 0));
        assert_eq!(
            fitted,
            script(&[timed(r"Some words here...\fthen more words.")])
        );
    }

    #[test]
    fn sentences_take_the_segments_and_steam_pauses_merge() {
        let (fitted, counts) = fit_english(
            &[clicked(r"あいう？\fかきく？\fさしす？")],
            &[clicked(r"Is it red? \fIs it blue? \fOr green, \for not?")],
        );
        assert_eq!(counts, tally(1, 0));
        assert_eq!(
            fitted,
            script(&[clicked(r"Is it red? \fIs it blue? \fOr green, or not?")])
        );

        let (fitted, _) = fit_english(&[clicked(r"一\f二\f三")], &[clicked(r"A \fb \fc \fd.")]);
        assert_eq!(fitted, script(&[clicked(r"A b \fc \fd.")]));

        let (fitted, _) = fit_english(
            &[clicked(r"あいうえお…\fあいうえお…\fあいうえお…")],
            &[clicked("Now? Now?! Now?!!")],
        );
        assert_eq!(fitted, script(&[clicked(r"Now? \fNow?! \fNow?!!")]));
    }

    #[test]
    fn a_segment_that_shows_nothing_loses_its_reveal_and_keeps_its_waits() {
        let (fitted, counts) = fit_english(
            &[clicked(r"あいう！\f　\fあいう！")],
            &[clicked("*Tap* *Tap*")],
        );
        assert_eq!(counts, tally(1, 0));
        let expected = message(
            3,
            r"*Tap* \f*Tap*",
            &[
                int(0),
                int(4),
                op(REVEAL),
                op(CLICK_WAIT),
                int(1),
                int(2096),
                int(0),
                op(VOICE_WAIT),
                int(1),
                int(6),
                op(REVEAL),
                op(CLICK_WAIT),
                int(0),
                op(END),
            ],
        );
        assert_eq!(fitted, script(&[expected]));
    }

    #[test]
    fn one_segment_left_shows_whole_after_the_waits_before_it() {
        let (fitted, counts) = fit_english(&[timed(r"「\fあいうー！」")], &[timed("AAAH!")]);
        assert_eq!(counts, tally(1, 0));
        let expected = message(
            0,
            "AAAH!",
            &[
                int(1),
                int(800),
                op(TIMED_WAIT),
                int(WHOLE_TEXT),
                int(2),
                op(REVEAL),
                op(CLICK_WAIT),
                int(0),
                op(END),
            ],
        );
        assert_eq!(fitted, script(&[expected]));
    }

    #[test]
    fn text_without_a_fitting_pause_shows_whole() {
        let (fitted, counts) = fit_english(
            &[
                plain(7, r"一、\f二。"),
                timed(r"あいう\fかきくけこさしす！"),
                plain(8, "後。"),
            ],
            &[
                plain(7, r"Plain \fmessages are left alone."),
                timed("Nothing here pauses at all!!"),
                plain(8, "After."),
            ],
        );
        assert_eq!(counts, tally(0, 1));
        let expected = script(&[
            plain(7, r"Plain \fmessages are left alone."),
            timed_whole("Nothing here pauses at all!!"),
            plain(8, "After."),
        ]);
        assert_eq!(fitted, expected);
    }

    #[test]
    fn pauses_without_a_fit_show_whole_and_keep_their_waits() {
        for text in [r"Only \fone pause.", "No pause."] {
            let (fitted, counts) = fit_english(&[clicked(r"一\f二\f三")], &[clicked(text)]);
            assert_eq!(counts, tally(0, 1), "{text}");
            let expected = script(&[message(
                3,
                text,
                &[
                    int(WHOLE_TEXT),
                    int(4),
                    op(REVEAL),
                    int(1),
                    int(2096),
                    int(0),
                    op(VOICE_WAIT),
                    op(CLICK_WAIT),
                    int(0),
                    op(END),
                ],
            )]);
            assert_eq!(fitted, expected, "{text}");
        }
    }

    #[test]
    fn a_quotation_is_never_cut_unless_it_is_the_whole_text() {
        let japanese = [timed(r"あいう…\fかきく")];
        let (fitted, _) = fit_english(&japanese, &[timed(r#"She said "Hold... no" today"#)]);
        assert_eq!(
            fitted,
            script(&[timed_whole(r#"She said "Hold... no" today"#)])
        );
        let (fitted, _) = fit_english(&japanese, &[timed(r#""Hold... no.""#)]);
        assert_eq!(fitted, script(&[timed(r#""Hold... \fno.""#)]));
    }

    #[test]
    fn a_lone_word_needs_a_strong_pause_or_the_japanese_comma() {
        let (fitted, _) = fit_english(&[timed(r"あいうえお…\fかきく")], &[timed("Yes, Ken.")]);
        assert_eq!(fitted, script(&[timed_whole("Yes, Ken.")]));
        let (fitted, _) = fit_english(&[timed(r"あいうえお、\fかきく")], &[timed("Yes, Ken.")]);
        assert_eq!(fitted, script(&[timed(r"Yes, \fKen.")]));
        let (fitted, _) = fit_english(
            &[timed(r"あいうえお…\fかきくけこ")],
            &[timed("Hmm... Birds.")],
        );
        assert_eq!(fitted, script(&[timed(r"Hmm... \fBirds.")]));
    }

    #[test]
    fn the_click_goes_after_a_term_that_ends_at_the_cut() {
        let (fitted, _) = fit_english(
            &[timed(r"あいう…\fかきくけ")],
            &[timed(r"\D3;Term...\D;Then the rest.")],
        );
        assert_eq!(fitted, script(&[timed(r"\D3;Term...\D;\fThen the rest.")]));
    }

    #[test]
    fn a_message_that_splits_into_boxes_shows_whole() {
        let mut english = script(&[timed("Some words here... then more words.")]);
        let japanese = script(&[timed(r"あいうえお…\fかきくけこさ")]);
        let counts = fit(0, &mut english, &japanese, |_| false).unwrap();
        assert_eq!(counts, tally(0, 1));
        assert_eq!(
            english,
            script(&[timed_whole("Some words here... then more words.")])
        );
    }

    #[test]
    fn a_single_segment_takes_the_whole_text() {
        let tail = [int(0), int(1), op(REVEAL), op(CLICK_WAIT), int(0), op(END)];
        let (fitted, counts) = fit_english(
            &[message(0, "ここ。", &tail)],
            &[message(0, r"Pause \fhere.", &tail)],
        );
        assert_eq!(counts, tally(0, 1));
        assert_eq!(fitted.instructions[6], int(WHOLE_TEXT));
        assert_eq!(reveals(&fitted, 0), [8]);
    }
}
