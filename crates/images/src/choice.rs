//! The choice buttons' art, `selframe2`, with the taller buttons that options on more than one
//! line need.
//!
//! The engine draws a button from three pieces of a 64 px row of the art: a 128 px left cap, a
//! 16 px middle it stretches across, and a 128 px right cap. Row 0 holds the plain button and
//! row 64 the highlighted one, whose right cap carries the "OK ○" confirm hint.
//!
//! A button for an option on more than one line is [`LINE_PITCH`] taller per extra line. Each is
//! cut from its 64 px button at [`STRETCH`], the rows where both rounded ends run straight and
//! the fill is plain, and only that strip is stretched to the new height. The hint keeps its
//! size and sits at the button's vertical centre.
//!
//! The tall buttons go below the original rows, in cells of [`CELL_WIDTH`]: left cap, middle and
//! right cap side by side, [`CELLS_PER_ROW`] cells per row from [`ATLAS_TOP`]. A button's cell
//! is `(lines − 2) × 2 + highlighted`. `payload/choice.c` reads the same layout.

use std::ops::Range;

use crate::Error;
use crate::raster::{Rgba, downscale};

/// The archive and ID of `selframe2`.
pub const FRAME: (&str, u32) = ("imgsys", 0x0e1c_ae38);
/// The most lines an option may take: the art has a button for each line count up to this.
pub const LINES_MAX: usize = 3;
/// The extra height of each line after the first: the text's 32 px plus its 9 px line gap.
pub const LINE_PITCH: usize = 41;

const BUTTON_HEIGHT: usize = 64;
const CAP: usize = 128;
const MIDDLE: usize = 16;
/// Where the right cap starts in the art.
const RIGHT_CAP: usize = 537;
const STRETCH: Range<usize> = 28..36;
/// The "OK ○" hint in the highlighted right cap, and an empty column of the fill behind it.
const HINT_COLUMNS: Range<usize> = 558..634;
const HINT_ROWS: Range<usize> = 15..50;
const FILL_COLUMN: usize = 540;

const CELL_WIDTH: usize = 2 * CAP + MIDDLE;
const CELLS_PER_ROW: usize = 3;
const ATLAS_TOP: usize = 2 * BUTTON_HEIGHT;
/// The grown texture's height, the next power of two that holds every cell.
const ATLAS_HEIGHT: usize = 512;
const _: () = assert!(
    ATLAS_TOP + (2 * (LINES_MAX - 1)).div_ceil(CELLS_PER_ROW) * button_height(LINES_MAX)
        <= ATLAS_HEIGHT
);

/// The height of the button for an option on `lines` lines.
#[must_use]
pub const fn button_height(lines: usize) -> usize {
    BUTTON_HEIGHT + LINE_PITCH * (lines - 1)
}

/// The top-left corner of the tall button's cell.
fn cell(lines: usize, highlighted: bool) -> (usize, usize) {
    let index = (lines - 2) * 2 + usize::from(highlighted);
    (
        index % CELLS_PER_ROW * CELL_WIDTH,
        ATLAS_TOP + index / CELLS_PER_ROW * button_height(LINES_MAX),
    )
}

/// Adds the tall buttons below the rendered English art.
///
/// # Errors
///
/// Fails when `original` is not the texture whose layout this module expects. A paletted
/// original comes back as RGBA, as the other rendered images do.
pub fn with_tall_buttons(original: &pt2::Image, art: &Rgba) -> Result<pt2::Image, Error> {
    let layout = |reason| Error::Layout {
        archive: FRAME.0,
        id: FRAME.1,
        reason,
    };
    if matches!(original.pixels, pt2::Pixels::Rgb(_))
        || (art.width, art.height) != (usize::from(original.width), 2 * BUTTON_HEIGHT)
        || (original.image_width, original.image_height) != (original.width, original.height)
    {
        return Err(layout("the choice frame art isn't the expected texture"));
    }
    let atlas = tall_buttons(art);
    let height = u16::try_from(atlas.height).map_err(|_| layout("the atlas is too tall"))?;
    Ok(pt2::Image {
        width: original.width,
        height,
        image_width: original.width,
        image_height: height,
        bounds: pt2::Rect {
            x: 0,
            y: 0,
            width: original.width,
            height,
        },
        tag: original.tag,
        filter: original.filter,
        palette: original.palette.clone(),
        pixels: pt2::Pixels::Rgba(atlas.to_bytes()),
    })
}

/// The art with the tall buttons added below it.
#[must_use]
pub fn tall_buttons(art: &Rgba) -> Rgba {
    let mut atlas = Rgba::new(art.width, ATLAS_HEIGHT);
    atlas.paste(art, 0, 0);
    for lines in 2..=LINES_MAX {
        for highlighted in [false, true] {
            let (x, y) = cell(lines, highlighted);
            atlas.paste(&tall_button(art, highlighted, button_height(lines)), x, y);
        }
    }
    atlas
}

/// One button of the art, left cap, middle and right cap side by side.
fn pieces(art: &Rgba, highlighted: bool) -> Rgba {
    let top = if highlighted { BUTTON_HEIGHT } else { 0 };
    let mut button = Rgba::new(CELL_WIDTH, BUTTON_HEIGHT);
    for (x, width, at) in [
        (0, CAP, 0),
        (CAP, MIDDLE, CAP),
        (RIGHT_CAP, CAP, CAP + MIDDLE),
    ] {
        let piece = art.crop_padded(to_i64(x), to_i64(top), width, BUTTON_HEIGHT);
        button.paste(&piece, at, 0);
    }
    button
}

fn tall_button(art: &Rgba, highlighted: bool, height: usize) -> Rgba {
    let button = pieces(art, highlighted);
    let mut plain = button.clone();
    let hint_columns = to_cell(HINT_COLUMNS.start)..to_cell(HINT_COLUMNS.end);
    if highlighted {
        for y in HINT_ROWS {
            let fill = plain.pixels[y * CELL_WIDTH + to_cell(FILL_COLUMN)];
            plain.pixels[y * CELL_WIDTH + hint_columns.start..y * CELL_WIDTH + hint_columns.end]
                .fill(fill);
        }
    }

    let extra = height - BUTTON_HEIGHT;
    let mut tall = Rgba::new(CELL_WIDTH, height);
    let above = plain.crop_padded(0, 0, CELL_WIDTH, STRETCH.start);
    let strip = plain.crop_padded(0, to_i64(STRETCH.start), CELL_WIDTH, STRETCH.len());
    let below_height = BUTTON_HEIGHT - STRETCH.end;
    let below = plain.crop_padded(0, to_i64(STRETCH.end), CELL_WIDTH, below_height);
    tall.paste(&above, 0, 0);
    tall.paste(
        &downscale(&strip, CELL_WIDTH, STRETCH.len() + extra),
        0,
        STRETCH.start,
    );
    tall.paste(&below, 0, STRETCH.end + extra);

    if highlighted {
        // The hint moves onto the stretched fill by its difference from the fill it was drawn on.
        let down = extra / 2;
        for y in HINT_ROWS {
            let fill = plain.pixels[y * CELL_WIDTH + to_cell(FILL_COLUMN)];
            for x in hint_columns.clone() {
                let hint = button.pixels[y * CELL_WIDTH + x];
                let target = &mut tall.pixels[(y + down) * CELL_WIDTH + x];
                for channel in 0..4 {
                    let moved = i16::from(target[channel]) + i16::from(hint[channel])
                        - i16::from(fill[channel]);
                    target[channel] = u8::try_from(moved.clamp(0, 255)).unwrap_or(u8::MAX);
                }
            }
        }
    }
    tall
}

/// The x of an art column within a button's cell. Only right cap columns are asked for.
const fn to_cell(art_x: usize) -> usize {
    art_x - RIGHT_CAP + CAP + MIDDLE
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Art whose rows are each one colour, the row index in red, and whose hint is a white square.
    fn art() -> Rgba {
        let mut art = Rgba::new(1024, 2 * BUTTON_HEIGHT);
        for (index, pixel) in art.pixels.iter_mut().enumerate() {
            let row = index / 1024 % BUTTON_HEIGHT;
            *pixel = [u8::try_from(row).unwrap(), 0, 0, 255];
        }
        for y in 30..34 {
            for x in 600..604 {
                art.pixels[(BUTTON_HEIGHT + y) * 1024 + x] = [255, 255, 255, 255];
            }
        }
        art
    }

    fn pixel(atlas: &Rgba, lines: usize, highlighted: bool, x: usize, y: usize) -> [u8; 4] {
        let (left, top) = cell(lines, highlighted);
        atlas.pixels[(top + y) * atlas.width + left + x]
    }

    #[test]
    fn only_the_strip_stretches() {
        let atlas = tall_buttons(&art());
        assert_eq!((atlas.width, atlas.height), (1024, ATLAS_HEIGHT));
        for lines in 2..=LINES_MAX {
            let extra = button_height(lines) - BUTTON_HEIGHT;
            for x in [0, CAP, CELL_WIDTH - 1] {
                for y in 0..STRETCH.start {
                    assert_eq!(
                        pixel(&atlas, lines, false, x, y)[0],
                        u8::try_from(y).unwrap()
                    );
                }
                for y in STRETCH.end..BUTTON_HEIGHT {
                    let moved = pixel(&atlas, lines, false, x, y + extra);
                    assert_eq!(moved[0], u8::try_from(y).unwrap());
                }
                let middle = pixel(&atlas, lines, false, x, STRETCH.start + extra / 2 + 4);
                assert!(STRETCH.contains(&usize::from(middle[0])));
            }
        }
    }

    #[test]
    fn the_hint_keeps_its_size_at_the_centre() {
        let atlas = tall_buttons(&art());
        let hint_x = to_cell(600);
        for lines in 2..=LINES_MAX {
            let down = (button_height(lines) - BUTTON_HEIGHT) / 2;
            // Only the hint has green. Its red moves with the fill it now sits on.
            let hint: Vec<usize> = (0..button_height(lines))
                .filter(|&y| pixel(&atlas, lines, true, hint_x, y)[1] == 255)
                .collect();
            assert_eq!(hint, (30 + down..34 + down).collect::<Vec<_>>());
            assert_eq!(pixel(&atlas, lines, false, hint_x, 30 + down)[1], 0);
        }
    }

    #[test]
    fn the_original_rows_stay() {
        let art = art();
        let atlas = tall_buttons(&art);
        assert_eq!(atlas.pixels[..art.pixels.len()], art.pixels[..]);
    }
}
