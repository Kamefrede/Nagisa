//! English for Vita messages Steam has no line for, from `overrides.tsv`.
//!
//! Each row is `script<TAB>message<TAB>english`: the script's archive ID in hex, the message ID
//! in decimal, and the English text with the Vita's `\f` and `\N` escapes and name placeholders.
//! English of the form `@scene:item` takes that Steam line instead, for messages the alignment
//! pairs one line off, and for name variants whose Steam line the alignment cannot find. Lines
//! starting with `#` are comments. The file never holds the Japanese text, nor Steam's.
//!
//! An override wins over Steam's line, so a row also fixes a message the alignment pairs wrongly.

use std::collections::BTreeMap;

use super::align::SteamRef;

const OVERRIDES: &str = include_str!("overrides.tsv");
const COMMENT: char = '#';

/// A message of a script: its archive ID and its message ID.
pub type MessageRef = (u32, u32);

/// Marks English that names a Steam line, `@scene:item`.
const STEAM_LINE: char = '@';

/// What an overridden message shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Override {
    English(String),
    Steam(SteamRef),
}

#[derive(Debug, thiserror::Error)]
pub enum OverrideError {
    #[error("overrides.tsv line {line} is not `script<TAB>message<TAB>english`")]
    Syntax { line: usize },
    #[error("overrides.tsv lists script {script:#x} message {message} twice")]
    Duplicate { script: u32, message: u32 },
}

/// The English of every overridden message.
///
/// # Errors
///
/// Fails when a row does not parse or a message appears twice.
pub fn overrides() -> Result<BTreeMap<MessageRef, Override>, OverrideError> {
    parse(OVERRIDES)
}

fn parse(tsv: &str) -> Result<BTreeMap<MessageRef, Override>, OverrideError> {
    let mut rows = BTreeMap::new();
    for (index, row) in tsv.lines().enumerate() {
        if row.trim().is_empty() || row.starts_with(COMMENT) {
            continue;
        }
        let syntax = || OverrideError::Syntax { line: index + 1 };
        let mut fields = row.splitn(3, '\t');
        let (Some(script), Some(message), Some(english)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Err(syntax());
        };
        let script = u32::from_str_radix(script, 16).map_err(|_| syntax())?;
        let message = message.parse().map_err(|_| syntax())?;
        let english = match english.strip_prefix(STEAM_LINE) {
            Some(line) => Override::Steam(steam_ref(line).ok_or_else(syntax)?),
            None if english.is_empty() => return Err(syntax()),
            None => Override::English(english.to_owned()),
        };
        if rows.insert((script, message), english).is_some() {
            return Err(OverrideError::Duplicate { script, message });
        }
    }
    Ok(rows)
}

fn steam_ref(line: &str) -> Option<SteamRef> {
    let (scene, item) = line.split_once(':')?;
    Some(SteamRef {
        scene: scene.parse().ok()?,
        item: item.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_parses() {
        assert!(!overrides().unwrap().is_empty());
    }

    #[test]
    fn reads_rows_and_rejects_bad_ones() {
        let rows =
            parse("# note\n\nf543ae7\t12\tHello, ＊Ｂ.\\fBye.\nf543ae7\t13\t@7300:224\n").unwrap();
        assert_eq!(
            rows[&(0x0F54_3AE7, 12)],
            Override::English(r"Hello, ＊Ｂ.\fBye.".to_owned())
        );
        assert_eq!(
            rows[&(0x0F54_3AE7, 13)],
            Override::Steam(SteamRef {
                scene: 7300,
                item: 224
            })
        );
        assert!(matches!(
            parse("a\t1\t@7300\n"),
            Err(OverrideError::Syntax { line: 1 })
        ));
        assert!(matches!(
            parse("f543ae7\t12\n"),
            Err(OverrideError::Syntax { line: 1 })
        ));
        assert!(matches!(
            parse("a\t1\tx\na\t1\ty\n"),
            Err(OverrideError::Duplicate { .. })
        ));
    }
}
