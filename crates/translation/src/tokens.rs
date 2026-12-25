//! The readable tokens of `translation.json` and the control codes they stand for.

/// Starts a glossary term, before the number that the Dangopedia page shows.
const TERM: &str = "term:";

/// Replaces every `{token}` of `text` with what `code` gives for its name.
///
/// # Errors
///
/// Returns every token `code` has nothing for, braces included, with the rest of the text when a
/// brace never closes.
pub fn convert(text: &str, code: fn(&str) -> Option<String>) -> Result<String, Vec<&str>> {
    let mut converted = String::with_capacity(text.len());
    let mut unknown = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        converted.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find('}') else {
            unknown.push(rest);
            break;
        };
        match code(&rest[1..end]) {
            Some(code) => converted.push_str(&code),
            None => unknown.push(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    converted.push_str(rest);
    if unknown.is_empty() {
        Ok(converted)
    } else {
        Err(unknown)
    }
}

/// Whether no entry may hold `ch`: control codes are written as tokens.
pub const fn is_forbidden(ch: char) -> bool {
    ch == '\\' || ch.is_control()
}

/// Codes of the message window. The names are the placeholders name entry fills in.
pub fn story(token: &str) -> Option<String> {
    let code = match token {
        "break" => r"\N",
        "click" => r"\f",
        "center" => r"\c",
        "surname" => "＊Ａ",
        "given_name" => "＊Ｂ",
        "/term" => r"\D;",
        _ => {
            if let Some(number) = token.strip_prefix(TERM) {
                let entry = number.parse::<u32>().ok()?.checked_sub(1)?;
                return Some(format!(r"\D{entry};"));
            }
            let percent: u32 = token.strip_prefix("size:")?.parse().ok()?;
            return Some(format!(r"\s{percent}"));
        }
    };
    Some(code.to_owned())
}

/// What is wrong with the glossary terms that `text` marks, where the glossary has `entries`
/// entries.
pub fn wrong_term(text: &str, entries: usize) -> Option<String> {
    let mut open = false;
    let tokens = text
        .split('{')
        .skip(1)
        .filter_map(|rest| Some(rest.split_once('}')?.0));
    for token in tokens {
        if let Some(number) = token.strip_prefix(TERM) {
            if !number
                .parse::<usize>()
                .is_ok_and(|number| number <= entries)
            {
                return Some(format!(
                    "names glossary entry {number}. The entries go from 1 to {entries}."
                ));
            }
            if open {
                return Some(
                    "starts a term inside another. Write {/term} between them.".to_owned(),
                );
            }
            open = true;
        } else if token == "/term" {
            if !open {
                return Some("has {/term} without a term before it.".to_owned());
            }
            open = false;
        }
    }
    open.then(|| "has a term without an end. Write {/term} after it.".to_owned())
}

/// Codes of the engine's dialogs and labels.
pub fn system(token: &str) -> Option<String> {
    let code = match token {
        "break" => r"\n",
        "center" => r"\c",
        _ => return None,
    };
    Some(code.to_owned())
}

/// The image renderer reads its own markup in braces, and checks the style and icon names.
pub fn image(token: &str) -> String {
    match token {
        "break" => r"\n".to_owned(),
        _ => format!("{{{token}}}"),
    }
}

/// Names, labels, credits and glossary texts take no codes.
pub const fn none(_token: &str) -> Option<String> {
    None
}

/// The parts of a date stay tokens, which [`crate::Dates::label`] fills in.
pub fn date(token: &str) -> Option<String> {
    matches!(token, "month" | "day" | "weekday").then(|| format!("{{{token}}}"))
}

/// Codes of the payload's save slot date (`payload/date.c`).
pub fn save_slot(token: &str) -> Option<String> {
    let code = match token {
        "month" => "\u{1}",
        "day" => "\u{2}",
        "year" => "\u{3}",
        _ => return None,
    };
    Some(code.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{story, wrong_term};

    #[test]
    fn a_term_is_marked_with_its_entry_counted_from_0() {
        assert_eq!(story("term:12").as_deref(), Some(r"\D11;"));
        assert_eq!(story("/term").as_deref(), Some(r"\D;"));
        assert_eq!(story("term:0"), None);
        assert_eq!(story("term:"), None);
    }

    #[test]
    fn a_term_needs_an_entry_and_an_end() {
        let term = |entry: u32| format!("a {{term:{entry}}}b");
        let end = "{/term}";
        for (text, wrong) in [
            (format!("{}{end}{}{end} c", term(1), term(3)), None),
            (
                term(4) + end,
                Some("names glossary entry 4. The entries go from 1 to 3."),
            ),
            (
                term(1),
                Some("has a term without an end. Write {/term} after it."),
            ),
            (
                format!("b{end}"),
                Some("has {/term} without a term before it."),
            ),
            (
                term(1) + &term(2) + end,
                Some("starts a term inside another. Write {/term} between them."),
            ),
        ] {
            assert_eq!(wrong_term(&text, 3).as_deref(), wrong, "{text}");
        }
    }

    #[test]
    fn a_size_is_a_percentage() {
        assert_eq!(story("size:80").as_deref(), Some(r"\s80"));
        assert_eq!(story("size:big"), None);
        assert_eq!(story("size"), None);
    }
}
