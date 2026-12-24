//! The readable tokens of `translation.json` and the control codes they stand for.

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

/// Codes of the message window. The names are the placeholders name entry fills in.
pub fn story(token: &str) -> Option<String> {
    let code = match token {
        "break" => r"\N",
        "click" => r"\f",
        "center" => r"\c",
        "surname" => "＊Ａ",
        "given_name" => "＊Ｂ",
        _ => {
            let percent: u32 = token.strip_prefix("size:")?.parse().ok()?;
            return Some(format!(r"\s{percent}"));
        }
    };
    Some(code.to_owned())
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
    use super::story;

    #[test]
    fn a_size_is_a_percentage() {
        assert_eq!(story("size:80").as_deref(), Some(r"\s80"));
        assert_eq!(story("size:big"), None);
        assert_eq!(story("size"), None);
    }
}
