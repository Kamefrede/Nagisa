//! English for messages the alignment gives no Steam line, or the wrong one.
//!
//! The `lines` section of `translation.json` holds English of our own, for messages Steam has no
//! line for. A translation may put any other story message there too. `overrides.tsv` names Steam
//! lines instead, for messages the alignment pairs one line off, and for name variants whose Steam
//! line the alignment cannot find. Each row is `script<TAB>message<TAB>@scene:item`: the script's
//! archive ID in hex, the message ID in decimal, and the Steam line. Lines starting with `#` are comments. Neither file ever holds the
//! Japanese text, nor Steam's.
//!
//! An override wins over the aligned Steam line, and `translation.json` over `overrides.tsv`.

use std::collections::BTreeMap;

use translation::Translation;

use super::align::SteamRef;

const OVERRIDES: &str = include_str!("overrides.tsv");
const COMMENT: char = '#';

/// A message of a script: its archive ID and its message ID.
pub type MessageRef = (u32, u32);

/// Starts a Steam line's name, `@scene:item`.
const STEAM_LINE: char = '@';

/// What an overridden message shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Override {
    /// Text of the `lines` section.
    Own(String),
    Steam(SteamRef),
}

#[derive(Debug, thiserror::Error)]
pub enum OverrideError {
    #[error("overrides.tsv line {line} is not `script<TAB>message<TAB>@scene:item`")]
    Syntax { line: usize },
    #[error("overrides.tsv lists script {script:#x} message {message} twice")]
    Duplicate { script: u32, message: u32 },
}

/// The English of every overridden message.
///
/// # Errors
///
/// Fails when a row of `overrides.tsv` does not parse or a message appears twice in it.
pub fn overrides(
    translation: &Translation,
) -> Result<BTreeMap<MessageRef, Override>, OverrideError> {
    let mut overrides: BTreeMap<MessageRef, Override> = parse(OVERRIDES)?
        .into_iter()
        .map(|(message, line)| (message, Override::Steam(line)))
        .collect();
    for (message, own) in &translation.lines {
        overrides.insert(*message, Override::Own(own.clone()));
    }
    Ok(overrides)
}

fn parse(tsv: &str) -> Result<BTreeMap<MessageRef, SteamRef>, OverrideError> {
    let mut rows = BTreeMap::new();
    for (index, row) in tsv.lines().enumerate() {
        if row.trim().is_empty() || row.starts_with(COMMENT) {
            continue;
        }
        let syntax = || OverrideError::Syntax { line: index + 1 };
        let mut fields = row.splitn(3, '\t');
        let (Some(script), Some(message), Some(line)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Err(syntax());
        };
        let script = u32::from_str_radix(script, 16).map_err(|_| syntax())?;
        let message = message.parse().map_err(|_| syntax())?;
        let line = steam_ref(line).ok_or_else(syntax)?;
        if rows.insert((script, message), line).is_some() {
            return Err(OverrideError::Duplicate { script, message });
        }
    }
    Ok(rows)
}

fn steam_ref(line: &str) -> Option<SteamRef> {
    let (scene, item) = line.strip_prefix(STEAM_LINE)?.split_once(':')?;
    Some(SteamRef {
        scene: scene.parse().ok()?,
        item: item.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_overrides_come_from_both_files() {
        let translation = Translation::english().unwrap();
        let steam_lines = parse(OVERRIDES).unwrap();
        let overrides = overrides(&translation).unwrap();
        assert!(!steam_lines.is_empty());
        assert_eq!(
            overrides.len(),
            translation.lines.len() + steam_lines.len(),
            "a message has both our English and a Steam line"
        );
    }

    #[test]
    fn a_line_of_the_translation_wins_over_a_steam_line() {
        let (&(script, message), _) = parse(OVERRIDES).unwrap().first_key_value().unwrap();
        let json =
            format!(r#"{{"language": "Test", "lines": {{"{script:x}:{message}": "Ours."}}}}"#);
        let overrides = overrides(&Translation::parse(&json).unwrap()).unwrap();
        assert_eq!(
            overrides[&(script, message)],
            Override::Own("Ours.".to_owned())
        );
    }

    #[test]
    fn reads_rows_and_rejects_bad_ones() {
        let rows = parse("# note\n\nf543ae7\t13\t@7300:224\n").unwrap();
        assert_eq!(
            rows[&(0x0F54_3AE7, 13)],
            SteamRef {
                scene: 7300,
                item: 224
            }
        );
        for bad in ["a\t1\t@7300\n", "a\t1\tHello.\n", "f543ae7\t12\n"] {
            assert!(matches!(parse(bad), Err(OverrideError::Syntax { line: 1 })));
        }
        assert!(matches!(
            parse("a\t1\t@1:1\na\t1\t@1:2\n"),
            Err(OverrideError::Duplicate { .. })
        ));
    }
}
