//! Which Steam g00 goes into which Vita image, and where.
//!
//! `map.tsv` has one row per region. A Vita image is an `(archive, id)` pair. Its rows share the
//! action and come in order. For `scale` rows, the source rectangle of the g00 canvas (it may
//! reach past the canvas, which reads as transparent) is resampled into the destination
//! rectangle of the Vita image. `render` and `keep` rows carry no rectangles: `render` images
//! need patcher-rendered text because the Steam art doesn't fit the Vita layout, and `keep`
//! images need no change. `docs/technical.md#the-image-map` explains how the table was made.

use crate::Error;

const TABLE: &str = include_str!("map.tsv");
const COLUMNS: usize = 17;

/// What happens to a Vita image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Steam art is scaled into it.
    Scale,
    /// Its text needs rendering, because the Steam art's composition doesn't fit.
    Render,
    /// Steam shows the same Japanese text, so it stays.
    Keep,
}

/// A rectangle that may start left of or above its canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRect {
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
}

/// One Steam region scaled into one Vita region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub g00: &'static str,
    pub source: SourceRect,
    pub target: pt2::Rect,
}

/// Everything the table says about one Vita image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub archive: &'static str,
    pub id: u32,
    /// The archive's storage index, for people cross-checking with extraction tools.
    pub index: u32,
    pub width: u16,
    pub height: u16,
    pub action: Action,
    /// The image group, such as `date` or `narration`.
    pub family: &'static str,
    /// The Steam counterpart. For `render` and `keep` images this may name several g00 files.
    pub g00: &'static str,
    /// Empty unless the action is [`Action::Scale`].
    pub regions: Vec<Region>,
    pub note: &'static str,
}

/// Every image of the table, in table order.
///
/// # Errors
///
/// Fails when a row is malformed or an image's rows disagree.
pub fn plans() -> Result<Vec<Plan>, Error> {
    let mut plans: Vec<Plan> = Vec::new();
    for (index, line) in TABLE.lines().enumerate().skip(1) {
        let line_number = index + 1;
        let bad = |reason: &'static str| Error::Table {
            line: line_number,
            reason,
        };
        let fields: Vec<&'static str> = line.split('\t').collect();
        if fields.len() != COLUMNS {
            return Err(bad("wrong column count"));
        }
        let number = |text: &str| text.parse::<u16>().map_err(|_| bad("bad number"));
        let archive = fields[0];
        let id = u32::from_str_radix(fields[1], 16).map_err(|_| bad("bad id"))?;
        let action = match fields[5] {
            "scale" => Action::Scale,
            "render" => Action::Render,
            "keep" => Action::Keep,
            _ => return Err(bad("unknown action")),
        };
        let region = if action == Action::Scale {
            let offset = |text: &str| text.parse::<i32>().map_err(|_| bad("bad offset"));
            Some(Region {
                g00: fields[7],
                source: SourceRect {
                    x: offset(fields[8])?,
                    y: offset(fields[9])?,
                    width: number(fields[10])?,
                    height: number(fields[11])?,
                },
                target: pt2::Rect {
                    x: number(fields[12])?,
                    y: number(fields[13])?,
                    width: number(fields[14])?,
                    height: number(fields[15])?,
                },
            })
        } else {
            None
        };

        if let Some(last) = plans.last_mut()
            && last.archive == archive
            && last.id == id
        {
            if last.action != action || last.action != Action::Scale {
                return Err(bad(
                    "an image repeats with a different action or without regions",
                ));
            }
            last.regions.extend(region);
            continue;
        }
        plans.push(Plan {
            archive,
            id,
            index: fields[2].parse().map_err(|_| bad("bad index"))?,
            width: number(fields[3])?,
            height: number(fields[4])?,
            action,
            family: fields[6],
            g00: fields[7],
            regions: region.into_iter().collect(),
            note: fields[16],
        });
    }
    Ok(plans)
}
