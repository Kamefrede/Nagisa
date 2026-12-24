//! Shift-JIS string literals.

use std::fmt;

use encoding_rs::SHIFT_JIS;

/// The longest string a literal can hold: its `u16` token length also counts the type byte, the
/// `u16` string length and the NUL terminator.
const MAX_LEN: usize = u16::MAX as usize - 4;

/// The bytes of a string literal, without its NUL terminator.
///
/// Holds the original bytes, so strings nobody edits re-encode byte for byte even where Shift-JIS
/// has two codes for one character.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct SjisString(Vec<u8>);

#[derive(Debug, thiserror::Error)]
pub enum StringError {
    #[error("{0:?} has characters Shift-JIS cannot encode")]
    Unencodable(String),
    #[error("strings cannot contain NUL, which terminates them")]
    Nul,
    #[error("string is {len} bytes, longer than the {MAX_LEN} a literal holds")]
    TooLong { len: usize },
}

impl SjisString {
    /// Encodes text as Shift-JIS.
    ///
    /// # Errors
    ///
    /// Fails when the text has a character Shift-JIS lacks, contains NUL, or is too long for a
    /// literal.
    pub fn encode(text: &str) -> Result<Self, StringError> {
        let (bytes, _, unencodable) = SHIFT_JIS.encode(text);
        if unencodable {
            return Err(StringError::Unencodable(text.to_owned()));
        }
        Self::from_bytes(bytes.into_owned())
    }

    /// Takes Shift-JIS bytes as they are, such as a piece of another string.
    ///
    /// # Errors
    ///
    /// Fails when the bytes hold a NUL or are too long for a literal.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, StringError> {
        if bytes.contains(&0) {
            return Err(StringError::Nul);
        }
        if bytes.len() > MAX_LEN {
            return Err(StringError::TooLong { len: bytes.len() });
        }
        Ok(Self(bytes))
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The text, with any invalid bytes replaced by U+FFFD.
    #[must_use]
    pub fn decode(&self) -> String {
        SHIFT_JIS
            .decode_without_bom_handling(&self.0)
            .0
            .into_owned()
    }
}

impl fmt::Debug for SjisString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.decode(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_ascii_verbatim() {
        let text = r"Okay.\fI think\Nso.";
        assert_eq!(
            SjisString::encode(text).unwrap().as_bytes(),
            text.as_bytes()
        );
    }

    #[test]
    fn round_trips_placeholder_names() {
        let string = SjisString::encode("＊Ａ＊Ｂ").unwrap();
        assert_eq!(
            string.as_bytes(),
            [0x81, 0x96, 0x82, 0x60, 0x81, 0x96, 0x82, 0x61]
        );
        assert_eq!(string.decode(), "＊Ａ＊Ｂ");
    }

    #[test]
    fn rejects_what_a_literal_cannot_hold() {
        assert!(matches!(
            SjisString::encode("é"),
            Err(StringError::Unencodable(_))
        ));
        assert!(matches!(SjisString::encode("a\0b"), Err(StringError::Nul)));
        assert!(matches!(
            SjisString::encode(&"a".repeat(MAX_LEN + 1)),
            Err(StringError::TooLong { .. })
        ));
    }
}
