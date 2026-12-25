//! Steam lines as Vita message text.
//!
//! A Steam line is text with inline calls. Calls into scene 9820 print the protagonist's names,
//! other characters' names and forms of address, and Dangopedia terms. The Vita substitutes the
//! same names at run time from its own placeholders, so name calls become placeholders again:
//! `＊Ａ` (surname), `＊Ｂ` (given name), `％Ｃ` and `％Ｄ`. A form of address adds one of the
//! [`Honorifics`] to a name. A `％Ａ` in Steam's text is the same
//! placeholder the Vita uses and stays as it is.
//!
//! Clicks inside a line (`spause`, and the `farcall(9050, 0)` Steam plays before an effect)
//! become the Vita's `\f`, and hard breaks become `\N`. Effect calls are left out: the Vita
//! script plays its own effects.
//!
//! Small and large print carry over from the Vita's `\s<pct>` escapes (see [`Sizing`]).
//!
//! A Dangopedia term is wrapped in [`TERM_MARK`] escapes naming its entry, which the payload
//! strips before layout and colours.

use std::ops::Range;

use reallive::{Arg, Line, Segment};

/// The Steam scene whose entry points print names and terms inside a line.
const NAME_SCENE: i32 = 9820;
const SURNAME: i32 = 41;
const GIVEN_NAME: i32 = 42;
/// `farcall_with(9820, 3, "term")` prints a highlighted Dangopedia term.
const TERM: i32 = 3;
/// `farcall_with(9820, 4, entry)` follows a term and unlocks its Dangopedia entry.
const TERM_ENTRY: i32 = 4;
const NAME_C: i32 = 45;
const NAME_D: i32 = 46;
/// How the heroine of the scene addresses the protagonist: `＊Ａさん` or `＊Ｂくん`.
const HEROINE_ADDRESS: i32 = 47;
/// How Sanae addresses the protagonist: `＊Ａさん` or `＊Ｂさん`.
const SANAE_ADDRESS: i32 = 48;
/// `farcall(9050, 0)` waits for a click, mostly before an effect.
const CLICK_SCENE: i32 = 9050;

/// Waits for a click inside a message.
pub const CLICK: &str = r"\f";
/// A hard line break inside a message.
pub const BREAK: &str = r"\N";
/// `\s<pct>` scales the text after it, and `\s0` sets it back to the default size.
const SIZE: &str = r"\s";
const DEFAULT_SIZE: u32 = 0;
/// `\D<entry>;` opens a Dangopedia term and `\D;` closes it.
///
/// The engine has no `\D` escape and Steam's text has no backslashes, so the marks never clash
/// with text. The payload strips them before every layout, so they take no width.
pub const TERM_MARK: &str = r"\D";
pub const TERM_MARK_END: char = ';';
/// The Vita's dialogue quotes. Steam's lines have none, so the English leaves them out.
const DIALOGUE_QUOTES: [char; 2] = ['「', '」'];

/// A Dangopedia term Steam highlights in a line, kept for the Dangopedia feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    /// Where the term's English sits in the message text, in bytes, inside its marks.
    pub range: Range<usize>,
    /// The entry the term unlocks, when Steam names one. Only a term with an entry is marked.
    pub entry: Option<i32>,
}

/// A Vita message's English text and the terms in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct English {
    pub text: String,
    pub terms: Vec<Term>,
    pub sizing: Sizing,
}

/// How a Vita message's small or large print went into its English.
///
/// The Vita sizes text with `\s<pct>`, for a whole message or for part of one. Steam sizes the
/// same spots with `FontSize`, but computes the size at run time, so the Vita gives the size and
/// Steam the place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sizing {
    /// The Vita text has one size throughout.
    #[default]
    Unsized,
    /// The Vita sizes the whole message, so the English starts with the same `\s`.
    Whole,
    /// The Vita sizes part of the message, and the English takes the size at Steam's
    /// `FontSize` switches.
    Steam,
    /// The Vita sizes all of the message in several sizes, and Steam has no matching switches.
    /// The English takes the size most of the Japanese has.
    WholeFallback,
    /// The Vita sizes part of the message, and Steam has no matching switches. The English stays
    /// at the default size.
    Dropped,
}

/// What a form of address adds to the protagonist's name.
#[derive(Debug, Clone, Copy)]
pub struct Honorifics<'a> {
    pub san: &'a str,
    pub kun: &'a str,
}

/// The sizes the English shows at Steam's sized spots, in order, or the size of all of it.
enum Plan {
    Default,
    Whole(u32),
    Spots(Vec<u32>),
}

/// The English of a Vita message shown as one or more consecutive Steam lines.
///
/// `vita` is the message's original text. It decides the form of address where Steam picks one
/// at run time, since the Vita voices each form as its own message, and how the lines join:
/// with `\N` where the Vita breaks lines without clicks, as the gamebook does, and with a click
/// otherwise.
#[must_use]
pub fn message(lines: &[&Line], vita: &str, honorifics: Honorifics<'_>) -> English {
    let join = if vita.contains(BREAK) && !vita.contains(CLICK) {
        BREAK
    } else {
        CLICK
    };
    let (sizing, plan) = plan_sizes(vita, lines);
    let mut english = English {
        sizing,
        ..English::default()
    };
    if let Plan::Whole(percent) = plan {
        push_size(&mut english.text, percent);
    }
    let mut spots = match plan {
        Plan::Spots(spots) => Some(spots.into_iter()),
        Plan::Default | Plan::Whole(_) => None,
    };
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            let separator = if join == CLICK { " " } else { "" };
            english.text.push_str(separator);
            english.text.push_str(join);
        }
        push_line(&mut english, line, vita, honorifics, spots.as_mut());
    }
    mark_terms(&mut english);
    english
}

/// Wraps each term that names an entry in [`TERM_MARK`]s and moves every term's range to match.
fn mark_terms(english: &mut English) {
    let mut text = String::with_capacity(english.text.len());
    let mut at = 0;
    for term in &mut english.terms {
        text.push_str(&english.text[at..term.range.start]);
        if let Some(entry) = term.entry {
            text.push_str(TERM_MARK);
            text.push_str(&entry.to_string());
            text.push(TERM_MARK_END);
        }
        let start = text.len();
        text.push_str(&english.text[term.range.clone()]);
        let end = text.len();
        if term.entry.is_some() {
            text.push_str(TERM_MARK);
            text.push(TERM_MARK_END);
        }
        at = term.range.end;
        term.range = start..end;
    }
    text.push_str(&english.text[at..]);
    english.text = text;
}

/// The Dangopedia entries of the terms that `text` marks.
pub fn marked_entries(text: &str) -> impl Iterator<Item = i32> {
    text.split(TERM_MARK)
        .filter_map(|rest| rest.split_once(TERM_MARK_END)?.0.parse().ok())
}

fn push_size(text: &mut String, percent: u32) {
    text.push_str(SIZE);
    text.push_str(&percent.to_string());
}

fn push_line(
    english: &mut English,
    line: &Line,
    vita: &str,
    honorifics: Honorifics<'_>,
    mut spots: Option<&mut std::vec::IntoIter<u32>>,
) {
    for segment in &line.segments {
        match segment {
            Segment::Text(text) => english.text.push_str(text),
            Segment::Wait => english.text.push_str(CLICK),
            Segment::Break => english.text.push_str(BREAK),
            Segment::Print => {}
            Segment::FontSize { sized } => {
                let Some(spots) = spots.as_mut() else {
                    continue;
                };
                let percent = if *sized {
                    spots.next()
                } else {
                    Some(DEFAULT_SIZE)
                };
                if let Some(percent) = percent {
                    push_size(&mut english.text, percent);
                }
            }
            Segment::Call { scene, entry, args } => {
                push_call(english, (*scene, *entry), args, vita, honorifics);
            }
        }
    }
    while let Some(trimmed) = english.text.strip_suffix(CLICK) {
        english.text.truncate(trimmed.len());
    }
}

/// Decides where the English is sized, from the Vita's sizes and Steam's `FontSize` switches.
///
/// Steam's sized spots take the Vita's sized runs in order. When the counts differ, the runs must
/// share one size, which every spot takes.
fn plan_sizes(vita: &str, lines: &[&Line]) -> (Sizing, Plan) {
    let runs = sized_runs(vita);
    let sized: Vec<u32> = runs.iter().filter_map(|&(percent, _)| percent).collect();
    if sized.is_empty() {
        return (Sizing::Unsized, Plan::Default);
    }
    if let [(Some(percent), _)] = runs[..] {
        return (Sizing::Whole, Plan::Whole(percent));
    }
    let steam_spots = lines
        .iter()
        .flat_map(|line| &line.segments)
        .filter(|segment| **segment == Segment::FontSize { sized: true })
        .count();
    let one_size = sized.iter().all(|&percent| percent == sized[0]);
    if steam_spots > 0 && (steam_spots == sized.len() || one_size) {
        let spots = (0..steam_spots)
            .map(|spot| sized[spot.min(sized.len() - 1)])
            .collect();
        return (Sizing::Steam, Plan::Spots(spots));
    }
    if runs.iter().all(|(percent, _)| percent.is_some()) {
        let most = runs
            .iter()
            .filter_map(|&(percent, chars)| percent.map(|percent| (chars, percent)))
            .max()
            .map_or(DEFAULT_SIZE, |(_, percent)| percent);
        return (Sizing::WholeFallback, Plan::Whole(most));
    }
    (Sizing::Dropped, Plan::Default)
}

/// The Vita text as runs of shown characters at one size: the `\s` percentage, or `None` for
/// the default size, and how many characters. Escapes, spaces and the dialogue quotes the
/// English drops belong to no run.
fn sized_runs(vita: &str) -> Vec<(Option<u32>, usize)> {
    let mut runs: Vec<(Option<u32>, usize)> = Vec::new();
    let mut percent = None;
    let mut chars = vita.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            let letter = chars.next();
            let mut digits = String::new();
            while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                digits.push(digit);
            }
            if matches!(letter, Some('s' | 'S')) {
                percent = digits.parse().ok().filter(|&value| value != DEFAULT_SIZE);
            }
            continue;
        }
        if ch.is_whitespace() || DIALOGUE_QUOTES.contains(&ch) {
            continue;
        }
        match runs.last_mut() {
            Some((last, chars)) if *last == percent => *chars += 1,
            _ => runs.push((percent, 1)),
        }
    }
    runs
}

fn push_call(
    english: &mut English,
    (scene, entry): (i32, i32),
    args: &[Arg],
    vita: &str,
    Honorifics { san, kun }: Honorifics<'_>,
) {
    if scene == CLICK_SCENE && entry == 0 {
        english.text.push_str(CLICK);
        return;
    }
    if scene != NAME_SCENE {
        return;
    }
    match (entry, args) {
        (SURNAME, _) => english.text.push_str("＊Ａ"),
        (GIVEN_NAME, _) => english.text.push_str("＊Ｂ"),
        (NAME_C, _) => english.text.push_str("％Ｃ"),
        (NAME_D, _) => english.text.push_str("％Ｄ"),
        (HEROINE_ADDRESS, _) => {
            let address = if vita.contains("＊Ｂくん") {
                ["＊Ｂ", kun]
            } else {
                ["＊Ａ", san]
            };
            english.text.extend(address);
        }
        (SANAE_ADDRESS, _) => {
            let name = if vita.contains("＊Ｂさん") {
                "＊Ｂ"
            } else {
                "＊Ａ"
            };
            english.text.extend([name, san]);
        }
        (TERM, [Arg::Str(term)]) => {
            let start = english.text.len();
            english.text.push_str(term);
            english.terms.push(Term {
                range: start..english.text.len(),
                entry: None,
            });
        }
        (TERM_ENTRY, [Arg::Int(entry)]) => {
            if let Some(term) = english.terms.last_mut() {
                term.entry = Some(*entry);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(lines: &[&Line], vita: &str) -> English {
        let honorifics = Honorifics {
            san: "-san",
            kun: "-kun",
        };
        super::message(lines, vita, honorifics)
    }

    fn call(scene: i32, entry: i32, args: Vec<Arg>) -> Segment {
        Segment::Call { scene, entry, args }
    }

    fn text(text: &str) -> Segment {
        Segment::Text(text.to_owned())
    }

    fn line(segments: Vec<Segment>) -> Line {
        Line {
            koe: None,
            speaker: None,
            segments,
        }
    }

    #[test]
    fn names_become_vita_placeholders() {
        let line = line(vec![
            text("Hey, "),
            call(NAME_SCENE, GIVEN_NAME, vec![]),
            text(" "),
            call(NAME_SCENE, SURNAME, vec![]),
            text(" and "),
            call(NAME_SCENE, NAME_C, vec![]),
            text(", ％Ａ."),
        ]);
        assert_eq!(message(&[&line], "").text, "Hey, ＊Ｂ ＊Ａ and ％Ｃ, ％Ａ.");
    }

    #[test]
    fn forms_of_address_follow_the_vita_take() {
        let line = line(vec![call(NAME_SCENE, HEROINE_ADDRESS, vec![]), text("...")]);
        assert_eq!(message(&[&line], "「＊Ａさん…」").text, "＊Ａ-san...");
        assert_eq!(message(&[&line], "「＊Ｂくん…」").text, "＊Ｂ-kun...");
        let sanae = self::line(vec![call(NAME_SCENE, SANAE_ADDRESS, vec![])]);
        assert_eq!(message(&[&sanae], "「＊Ｂさん」").text, "＊Ｂ-san");
        let honorifics = Honorifics {
            san: ", señor",
            kun: "",
        };
        let address = |vita| super::message(&[&line], vita, honorifics).text;
        assert_eq!(address("「＊Ａさん…」"), "＊Ａ, señor...");
        assert_eq!(address("「＊Ｂくん…」"), "＊Ｂ...");
    }

    #[test]
    fn terms_are_kept_with_their_entries() {
        let line = line(vec![
            text("Some "),
            call(NAME_SCENE, TERM, vec![Arg::Str("take-out".to_owned())]),
            text("."),
            call(NAME_SCENE, TERM_ENTRY, vec![Arg::Int(3)]),
        ]);
        let english = message(&[&line], "");
        assert_eq!(english.text, r"Some \D3;take-out\D;.");
        assert_eq!(
            english.terms,
            [Term {
                range: 9..17,
                entry: Some(3)
            }]
        );
    }

    #[test]
    fn a_term_without_an_entry_stays_unmarked() {
        let line = line(vec![
            call(NAME_SCENE, TERM, vec![Arg::Str("one".to_owned())]),
            text(" and "),
            call(NAME_SCENE, TERM, vec![Arg::Str("two".to_owned())]),
            call(NAME_SCENE, TERM_ENTRY, vec![Arg::Int(12)]),
        ]);
        let english = message(&[&line], "");
        assert_eq!(english.text, r"one and \D12;two\D;");
        let ranges: Vec<_> = english
            .terms
            .iter()
            .map(|term| term.range.clone())
            .collect();
        assert_eq!(ranges, [0..3, 13..16]);
    }

    #[test]
    fn clicks_and_breaks_carry_over_and_effects_drop() {
        let line = line(vec![
            text("Wait..."),
            call(CLICK_SCENE, 0, vec![]),
            text(" what?"),
            call(9071, 12, vec![]),
            Segment::Break,
            text("Hm."),
            call(CLICK_SCENE, 0, vec![]),
            call(9077, 0, vec![]),
        ]);
        assert_eq!(message(&[&line], "").text, r"Wait...\f what?\NHm.");
    }

    #[test]
    fn merged_lines_join_as_the_vita_does() {
        let first = line(vec![text("One.")]);
        let second = line(vec![text("Two.")]);
        assert_eq!(message(&[&first, &second], r"一\f二").text, r"One. \fTwo.");
        assert_eq!(message(&[&first, &second], r"一\N二").text, r"One.\NTwo.");
    }

    const SIZED: Segment = Segment::FontSize { sized: true };
    const UNSIZED: Segment = Segment::FontSize { sized: false };

    #[test]
    fn a_whole_message_size_starts_the_english() {
        let steam = line(vec![text("Psst. "), SIZED, text("Quiet."), UNSIZED]);
        let english = message(&[&steam], r"「\s68あ\f\s68い\s0」");
        assert_eq!(english.text, r"\s68Psst. Quiet.");
        assert_eq!(english.sizing, Sizing::Whole);
    }

    #[test]
    fn part_sizes_go_where_steam_switches_size() {
        let steam = line(vec![
            text("Hey, "),
            SIZED,
            text("LOOK"),
            UNSIZED,
            text(" here."),
        ]);
        let english = message(&[&steam], r"あ\s125い\s0う");
        assert_eq!(english.text, r"Hey, \s125LOOK\s0 here.");
        assert_eq!(english.sizing, Sizing::Steam);
        let second = line(vec![SIZED, text("Again!")]);
        let english = message(&[&steam, &second], r"あ\s125い\s0う\f\s156え");
        assert_eq!(english.text, r"Hey, \s125LOOK\s0 here. \f\s156Again!");
    }

    #[test]
    fn part_sizes_without_steam_switches_fall_back() {
        let steam = line(vec![text("Hey, look here.")]);
        let dropped = message(&[&steam], r"あ\s125い\s0う");
        assert_eq!(dropped.text, "Hey, look here.");
        assert_eq!(dropped.sizing, Sizing::Dropped);
        let whole = message(&[&steam], r"\s96あ\s53いい");
        assert_eq!(whole.text, r"\s53Hey, look here.");
        assert_eq!(whole.sizing, Sizing::WholeFallback);
    }
}
