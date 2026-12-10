use crate::Error;

const HEADER_LEN: usize = 16;
const PADDING_OFFSET: usize = 4;
const ENTRY_LEN: usize = 3;
const SINGLE_BYTE_SLOTS: usize = 0x100;
const TRAILS_PER_LEAD: usize = 188;

/// A `.pro` metrics file: one [`Metrics`] per code [`slot`].
///
/// | Offset | Field |
/// |---|---|
/// | 0x00 | u32 slot count |
/// | 0x04 | 12 zero bytes |
/// | 0x10 | count × (i8 left, u8 top, u8 advance) |
///
/// Codes without a glyph have all-zero metrics. The 32 px fonts have 8064 slots, which end at
/// code 0xEAA4. `merged.pro` has 8061.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pro {
    metrics: Vec<Metrics>,
}

/// Placement of one glyph cell relative to the pen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    /// Columns from the pen to the cell's left edge. `j` is the only original below 0.
    pub left: i8,
    /// Rows the cell sits below the line top. Latin descenders (g j p q y) and brackets use it
    /// to reach below a 32-row cell.
    pub top: u8,
    /// Columns from the cell's left edge to the next pen position. The engine steps the pen by
    /// `left + advance`.
    pub advance: u8,
}

/// The metrics slot of a Shift-JIS code: single bytes map to themselves, double bytes follow at
/// 0x100 in lead-byte order, 188 trail bytes (0x40..=0xFC without 0x7F) per lead byte.
#[must_use]
pub fn slot(code: u16) -> Option<usize> {
    let [lead, trail] = code.to_be_bytes();
    if lead == 0 {
        return Some(usize::from(trail));
    }
    let lead_index = match lead {
        0x81..=0x9F => lead - 0x81,
        0xE0..=0xFC => lead - 0xC1,
        _ => return None,
    };
    let trail_index = match trail {
        0x40..=0x7E => trail - 0x40,
        0x80..=0xFC => trail - 0x41,
        _ => return None,
    };
    Some(SINGLE_BYTE_SLOTS + usize::from(lead_index) * TRAILS_PER_LEAD + usize::from(trail_index))
}

impl Pro {
    /// Parses a `.pro` file.
    ///
    /// # Errors
    ///
    /// Fails on a wrong length or non-zero padding.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let header = bytes.get(..HEADER_LEN).ok_or(Error::Length {
            expected: HEADER_LEN,
            actual: bytes.len(),
        })?;
        let count = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let padding = header[PADDING_OFFSET..]
            .iter()
            .fold(0_u64, |acc, &byte| acc << 8 | u64::from(byte));
        if padding != 0 {
            return Err(Error::Padding {
                offset: PADDING_OFFSET,
                value: padding,
            });
        }
        let expected = HEADER_LEN + count * ENTRY_LEN;
        if bytes.len() != expected {
            return Err(Error::Length {
                expected,
                actual: bytes.len(),
            });
        }
        let metrics = bytes[HEADER_LEN..]
            .as_chunks::<ENTRY_LEN>()
            .0
            .iter()
            .map(|&[left, top, advance]| Metrics {
                left: i8::from_le_bytes([left]),
                top,
                advance,
            })
            .collect();
        Ok(Self { metrics })
    }

    /// Serialises the metrics.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let count = u32::try_from(self.metrics.len()).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(HEADER_LEN + self.metrics.len() * ENTRY_LEN);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&[0; HEADER_LEN - PADDING_OFFSET]);
        for metrics in &self.metrics {
            out.extend_from_slice(&metrics.left.to_le_bytes());
            out.push(metrics.top);
            out.push(metrics.advance);
        }
        out
    }

    /// The metrics of a code, or `None` when the code has no slot.
    #[must_use]
    pub fn get(&self, code: u16) -> Option<Metrics> {
        slot(code).and_then(|slot| self.metrics.get(slot).copied())
    }

    /// Replaces the metrics of a code.
    ///
    /// # Errors
    ///
    /// Fails when the code has no slot in this table.
    pub fn set(&mut self, code: u16, metrics: Metrics) -> Result<(), Error> {
        let entry = slot(code)
            .and_then(|slot| self.metrics.get_mut(slot))
            .ok_or(Error::NoSlot(code))?;
        *entry = metrics;
        Ok(())
    }
}
