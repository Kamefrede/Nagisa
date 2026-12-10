//! The subset of the Vita `param.sfo` key-value format the patcher reads: UTF-8 string fields.

use std::fmt;

const MAGIC: &[u8; 4] = b"\0PSF";
const HEADER_LEN: usize = 20;
const ENTRY_LEN: usize = 16;
const FORMAT_UTF8: u16 = 0x0204;
const FORMAT_UTF8_RAW: u16 = 0x0004;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SfoError {
    BadMagic,
    Truncated,
    BadString(&'static str),
    MissingKey(&'static str),
}

impl fmt::Display for SfoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(f, "it doesn't start with the PSF signature"),
            Self::Truncated => write!(f, "it is cut short"),
            Self::BadString(key) => write!(f, "its {key} field isn't readable text"),
            Self::MissingKey(key) => write!(f, "it has no {key} field"),
        }
    }
}

impl std::error::Error for SfoError {}

/// Returns the string value stored under `key`.
pub fn string(sfo: &[u8], key: &'static str) -> Result<String, SfoError> {
    if sfo.get(..4) != Some(MAGIC) {
        return Err(SfoError::BadMagic);
    }
    let key_table = u32_at(sfo, 8)?;
    let data_table = u32_at(sfo, 12)?;
    let entry_count = u32_at(sfo, 16)?;

    for index in 0..entry_count {
        let entry = HEADER_LEN + index * ENTRY_LEN;
        let key_offset = usize::from(u16_at(sfo, entry)?);
        let format = u16_at(sfo, entry + 2)?;
        let data_len = u32_at(sfo, entry + 4)?;
        let data_offset = u32_at(sfo, entry + 12)?;

        let entry_key = c_string(
            sfo.get(key_table + key_offset..)
                .ok_or(SfoError::Truncated)?,
        );
        if entry_key != key.as_bytes() {
            continue;
        }
        if format != FORMAT_UTF8 && format != FORMAT_UTF8_RAW {
            return Err(SfoError::BadString(key));
        }
        let start = data_table + data_offset;
        let data = sfo
            .get(start..start + data_len)
            .ok_or(SfoError::Truncated)?;
        let text = std::str::from_utf8(c_string(data)).map_err(|_| SfoError::BadString(key))?;
        return Ok(text.to_owned());
    }
    Err(SfoError::MissingKey(key))
}

fn c_string(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    &bytes[..end]
}

fn u16_at(bytes: &[u8], offset: usize) -> Result<u16, SfoError> {
    let field = bytes.get(offset..offset + 2).ok_or(SfoError::Truncated)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn u32_at(bytes: &[u8], offset: usize) -> Result<usize, SfoError> {
    let field = bytes.get(offset..offset + 4).ok_or(SfoError::Truncated)?;
    let value = u32::from_le_bytes([field[0], field[1], field[2], field[3]]);
    usize::try_from(value).map_err(|_| SfoError::Truncated)
}
