//! Cues that a Japanese line and its English translation share: a leading ellipsis, a closing
//! question or exclamation mark, thought parentheses, length and character names.
//!
//! Each cue scores about twice its log-likelihood ratio, measured on the 43k voice-matched pairs
//! against the same lines shifted by one (`docs/technical.md#alignment`).

/// English characters per Japanese character: the median ratio is about e^0.82.
const LOG_LENGTH_RATIO: f64 = 0.82;

/// How a line's last sentence ends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Ending {
    #[default]
    Plain,
    Question,
    Exclamation,
}

impl Ending {
    fn of(end: &str, question: &[char], exclamation: &[char]) -> Self {
        if end.ends_with(question) {
            Self::Question
        } else if end.ends_with(exclamation) {
            Self::Exclamation
        } else {
            Self::Plain
        }
    }
}

/// What [`score`] compares of one line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cues {
    ellipsis: bool,
    thought: bool,
    ending: Ending,
    chars: usize,
    /// Indices into the name table of the characters the line names.
    names: Vec<usize>,
}

impl Cues {
    /// Cues of Vita text. `names` holds (Japanese, English) pairs.
    pub fn vita(text: &str, names: &[(String, String)]) -> Self {
        let plain = strip_escapes(text);
        let thought = plain.starts_with('（');
        let body = plain.trim_start_matches(['「', '（', '『']);
        let end = body.trim_end_matches(['」', '）', '』', '…', '‥', 'ー', '～', '。']);
        Self {
            ellipsis: body.starts_with(['…', '‥']),
            thought,
            ending: Ending::of(end, &['？', '?'], &['！', '!']),
            chars: body.chars().count(),
            names: names_in(&plain, names.iter().map(|(japanese, _)| japanese.as_str())),
        }
    }

    /// Cues of Steam text, without its speaker tag.
    pub fn steam(text: &str, names: &[(String, String)]) -> Self {
        let body = text.trim();
        let end = body.trim_end_matches(['.', '…', ')', '"', ' ']);
        Self {
            ellipsis: body.starts_with("...") || body.starts_with('…'),
            thought: body.starts_with('('),
            ending: Ending::of(end, &['?'], &['!']),
            chars: body.chars().count(),
            names: names_in(body, names.iter().map(|(_, english)| english.as_str())),
        }
    }
}

/// How well Vita text fits a run of consecutive Steam lines shown as one message.
pub fn score(vita: &Cues, steam: &[&Cues]) -> i32 {
    let (Some(first), Some(last)) = (steam.first(), steam.last()) else {
        return 0;
    };
    let mut score = match (vita.ellipsis, first.ellipsis) {
        (true, true) => 4,
        (false, false) => 0,
        _ => -4,
    };
    score += match (vita.ending, last.ending) {
        (Ending::Plain, Ending::Plain) => 0,
        (Ending::Question, Ending::Question) => 3,
        (Ending::Exclamation, Ending::Exclamation) => 2,
        (Ending::Plain, _) => -1,
        (Ending::Question, Ending::Plain) => -3,
        (Ending::Question, Ending::Exclamation) | (Ending::Exclamation, Ending::Plain) => -4,
        (Ending::Exclamation, Ending::Question) => -5,
    };
    score += match (vita.thought, first.thought) {
        (true, true) => 4,
        (false, false) => 0,
        _ => -4,
    };
    let chars: usize = steam.iter().map(|cues| cues.chars).sum();
    score += length_score(vita.chars, chars);
    for name in &vita.names {
        score += if steam.iter().any(|cues| cues.names.contains(name)) {
            5
        } else {
            -2
        };
    }
    score
}

/// 2 for the usual English-to-Japanese length ratio, one point less for each quarter of a
/// natural-log unit away from it, down to -4.
fn length_score(japanese: usize, english: usize) -> i32 {
    const STEPS: [f64; 6] = [0.125, 0.375, 0.625, 0.875, 1.125, 1.375];
    let len = |chars: usize| f64::from(u32::try_from(chars).unwrap_or(u32::MAX)) + 1.0;
    let distance = ((len(english) / len(japanese)).ln() - LOG_LENGTH_RATIO).abs();
    STEPS
        .iter()
        .take_while(|&&step| distance >= step)
        .fold(2, |points, _| points - 1)
}

/// Indices of the names that occur in `text`.
fn names_in<'a>(text: &str, names: impl Iterator<Item = &'a str>) -> Vec<usize> {
    names
        .enumerate()
        .filter(|(_, name)| text.contains(name))
        .map(|(index, _)| index)
        .collect()
}

/// Drops the Vita's inline escapes: `\f`, `\N`, `\n`, `\e`, `\c`, `\b`, `\s<size>` and
/// `\p<digits>`.
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        chars.next();
        while chars.next_if(char::is_ascii_digit).is_some() {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<(String, String)> {
        vec![("たろう".to_owned(), "Taro".to_owned())]
    }

    #[test]
    fn a_translation_outscores_its_neighbour() {
        let names = names();
        let vita = Cues::vita(r"「…たろう、\fあいうえか？」", &names);
        let right = Cues::steam("...Taro, is that so then?", &names);
        let wrong = Cues::steam(
            "The sky turns grey and the wind picks up over the field.",
            &names,
        );
        assert!(score(&vita, &[&right]) > 10);
        assert!(score(&vita, &[&wrong]) < 0);
    }

    #[test]
    fn strips_vita_escapes() {
        assert_eq!(strip_escapes(r"\s120big\p000100 \Nend\f"), "big end");
    }
}
