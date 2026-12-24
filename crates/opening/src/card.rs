//! One name card: its band captured from the movie, the fitted layers, and the English drawn
//! over each of its frames.

use images::{to_f32, to_f64, to_u8};

use crate::cards::{Align, BAND, Card, Exit};
use crate::solve::{Geometry, Row, Solved, Strengths, fit_strengths, solve_rows};
use crate::text::{Anchor, Lettering};
use crate::{HEIGHT, WIDTH};

/// BT.709 limited-range black, which the kanji are, per plane.
const BLACK: [f64; 3] = [16.0, 128.0, 128.0];
/// A luma pixel whose brightest value over the hold stays below this is kanji or shadow: the
/// band behind them is much lighter.
const KANJI_LEVEL: u8 = 205;
/// How far the kanji mask reaches past the dark pixels: their shadow's soft edge, and while the
/// kanji blur in, the blur.
const HOLD_REACH: usize = 3;
const ENTRY_REACH: usize = 9;
/// The kanji's own blur as they come in, at zero opacity, in pixels.
const ENTRY_BLUR: f32 = 1.5;
/// How far the English baseline sits above the kanji's bottom row, which centres its capitals
/// on the kanji.
const BASELINE_RISE: usize = 5;
/// Box radius of the low-pass whose remainder measures how strongly the kanji show.
const DETAIL_RADIUS: usize = 4;

/// The rows a plane's band covers.
const fn band_rows(plane: usize) -> (usize, usize) {
    if plane == 0 {
        BAND
    } else {
        (BAND.0 / 2, BAND.1.div_ceil(2))
    }
}

const fn plane_width(plane: usize) -> usize {
    if plane == 0 { WIDTH } else { WIDTH / 2 }
}

/// A card's band pixels for each frame it needs, while the movie is scanned.
pub struct Capture {
    pub card: Card,
    pub first: usize,
    pub frames: usize,
    /// `[plane][frame][row][column]`, flattened per plane.
    pub planes: [Vec<u8>; 3],
}

impl Capture {
    pub fn new(card: Card) -> Self {
        let first = card.fit.0;
        let last = card.fit.1.max(card.exit.1);
        let frames = last + 1 - first;
        let planes = std::array::from_fn(|plane| {
            let (top, bottom) = band_rows(plane);
            vec![0; frames * (bottom - top) * plane_width(plane)]
        });
        Self {
            card,
            first,
            frames,
            planes,
        }
    }

    pub fn add(&mut self, index: usize, planes: [&[u8]; 3]) {
        let Some(frame) = index
            .checked_sub(self.first)
            .filter(|&frame| frame < self.frames)
        else {
            return;
        };
        for (plane, source) in planes.into_iter().enumerate() {
            let (top, bottom) = band_rows(plane);
            let width = plane_width(plane);
            let size = (bottom - top) * width;
            self.planes[plane][frame * size..(frame + 1) * size]
                .copy_from_slice(&source[top * width..bottom * width]);
        }
    }

    fn pixel(&self, plane: usize, frame: usize, row: usize, column: usize) -> u8 {
        let (top, bottom) = band_rows(plane);
        let width = plane_width(plane);
        self.planes[plane][(frame * (bottom - top) + row) * width + column]
    }
}

/// A card ready to draw: its fitted band and its English.
pub struct Drawn {
    card: Card,
    first: usize,
    fit_frames: usize,
    geometries: [Geometry; 3],
    strengths: Strengths,
    /// The fitted row images, `[plane][row]`.
    solved: [Vec<Solved>; 3],
    /// Where the kanji and their shadow cover the band: while they hold and while they come in,
    /// `[plane]`, one value per band pixel.
    hold_mask: [Vec<f32>; 3],
    entry_mask: [Vec<f32>; 3],
    /// How much each band pixel is kanji, `[plane]`.
    alpha: [Vec<f64>; 3],
    /// Each kanji's strength in each frame from the first kanji to the exit.
    glyphs: Vec<Vec<f64>>,
    /// The card's strength in each frame of the exit.
    exit: Vec<f64>,
    lettering: Lettering,
}

impl Drawn {
    pub fn new(capture: &Capture, name: &str) -> Result<Self, crate::Error> {
        let card = capture.card;
        let first = capture.first;
        let fit_frames = card.fit.1 + 1 - first;
        let (hold_luma, entry_luma) = kanji_masks(capture);
        let hold_mask: [Vec<f32>; 3] =
            std::array::from_fn(|plane| soften(&scale_mask(&hold_luma, plane), plane));
        let entry_mask: [Vec<f32>; 3] =
            std::array::from_fn(|plane| soften(&scale_mask(&entry_luma, plane), plane));

        let geometries: [Geometry; 3] = std::array::from_fn(|plane| {
            Geometry::new(
                card.layers,
                plane_width(plane),
                capture.frames,
                if plane == 0 { 1 } else { 2 },
            )
        });
        let rows: [Vec<Row>; 3] = std::array::from_fn(|plane| {
            fit_rows(
                capture,
                plane,
                fit_frames,
                &scale_mask(&hold_luma, plane),
                &scale_mask(&entry_luma, plane),
            )
        });
        let strengths = fit_strengths(&geometries[0], card.layers, &rows[0]);
        let solved: [Vec<Solved>; 3] =
            std::array::from_fn(|plane| solve_rows(&geometries[plane], &rows[plane], &strengths));

        let mut drawn = Self {
            card,
            first,
            fit_frames,
            geometries,
            strengths,
            solved,
            hold_mask,
            entry_mask,
            alpha: [Vec::new(), Vec::new(), Vec::new()],
            glyphs: Vec::new(),
            exit: Vec::new(),
            lettering: Lettering {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                letters: Vec::new(),
            },
        };
        drawn.measure_kanji(capture);
        let (spans, rows) = glyph_spans(&drawn.alpha[0]);
        drawn.measure_glyphs(capture, &spans);
        drawn.measure_exit(capture);
        let anchor = match card.align {
            Align::Left => Anchor::Left(spans.first().map_or(card.columns.0, |span| span.0)),
            Align::Right => Anchor::Right(spans.last().map_or(card.columns.1, |span| span.1 + 1)),
        };
        let baseline = BAND.0 + rows.1.saturating_sub(BASELINE_RISE);
        drawn.lettering = Lettering::new(card.id, name, anchor, baseline)?;
        Ok(drawn)
    }

    /// The band row `row` of `plane` as the fitted layers draw it in movie frame `index`.
    fn clean_row(&self, plane: usize, row: usize, index: usize, out: &mut [f64]) {
        let frame = index - self.first;
        let strengths: Vec<f64> = self
            .strengths
            .iter()
            .map(|layer| layer[frame.min(self.fit_frames - 1)])
            .collect();
        self.geometries[plane].predict(&self.solved[plane][row], &strengths, frame, out);
    }

    /// How much each band pixel is kanji, from the frames where they hold whole.
    fn measure_kanji(&mut self, capture: &Capture) {
        let (top, bottom) = BAND;
        let mut numerator = vec![0.0; (bottom - top) * WIDTH];
        let mut denominator = vec![0.0; (bottom - top) * WIDTH];
        let mut clean = vec![0.0; WIDTH];
        for index in self.card.kanji_in.1..self.card.exit.0 {
            for row in 0..bottom - top {
                self.clean_row(0, row, index, &mut clean);
                let (left, right) = self.card.columns;
                for (column, band) in clean.iter().enumerate().take(right).skip(left) {
                    let seen = f64::from(capture.pixel(0, index - self.first, row, column));
                    let above_black = band - BLACK[0];
                    let pixel = row * WIDTH + column;
                    numerator[pixel] = (band - seen).mul_add(above_black, numerator[pixel]);
                    denominator[pixel] = above_black.mul_add(above_black, denominator[pixel]);
                }
            }
        }
        let luma: Vec<f64> = numerator
            .iter()
            .zip(&denominator)
            .map(|(n, d)| {
                if *d > 0.0 {
                    (n / d).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        let chroma = average_down(&luma);
        self.alpha = [luma, chroma.clone(), chroma];
    }

    /// Each kanji's strength in each frame before the exit: how much of its whole darkening the
    /// frame shows.
    fn measure_glyphs(&mut self, capture: &Capture, spans: &[(usize, usize)]) {
        let (top, bottom) = BAND;
        let mut clean = vec![0.0; WIDTH];
        self.glyphs = spans
            .iter()
            .map(|_| Vec::with_capacity(self.card.exit.0 - self.card.kanji_in.0))
            .collect();
        for index in self.card.kanji_in.0..self.card.exit.0 {
            let mut sums = vec![(0.0, 0.0); spans.len()];
            for row in 0..bottom - top {
                self.clean_row(0, row, index, &mut clean);
                for (sum, span) in sums.iter_mut().zip(spans) {
                    for column in span.0..=span.1 {
                        let seen = f64::from(capture.pixel(0, index - self.first, row, column));
                        let whole =
                            self.alpha[0][row * WIDTH + column] * (clean[column] - BLACK[0]);
                        sum.0 = (clean[column] - seen).mul_add(whole, sum.0);
                        sum.1 = whole.mul_add(whole, sum.1);
                    }
                }
            }
            for (glyph, (numerator, denominator)) in self.glyphs.iter_mut().zip(sums) {
                let strength = if denominator > 0.0 {
                    numerator / denominator
                } else {
                    0.0
                };
                glyph.push(strength.clamp(0.0, 1.0));
            }
        }
    }

    /// The card's strength in each exit frame. The frame there may mix in the next shot, which
    /// no model knows, so the strength is how much of the kanji's fine detail the frame keeps:
    /// the next shot's own detail doesn't line up with it. Scaled so the hold reads 1.
    fn measure_exit(&mut self, capture: &Capture) {
        let detail = |index: usize| -> f64 {
            let (top, bottom) = BAND;
            let rows = bottom - top;
            let (left, right) = self.card.columns;
            let span = right - left;
            let mut expected = vec![0.0; rows * span];
            let mut seen = vec![0.0; rows * span];
            let mut clean = vec![0.0; WIDTH];
            for row in 0..rows {
                self.clean_row(0, row, index, &mut clean);
                for column in left..right {
                    let alpha = self.alpha[0][row * WIDTH + column];
                    expected[row * span + column - left] =
                        alpha.mul_add(BLACK[0] - clean[column], clean[column]);
                    seen[row * span + column - left] =
                        f64::from(capture.pixel(0, index - self.first, row, column));
                }
            }
            let expected = high_pass(&expected, span, rows);
            let seen = high_pass(&seen, span, rows);
            let along = expected
                .iter()
                .zip(&seen)
                .fold(0.0, |sum, (e, s)| e.mul_add(*s, sum));
            let energy = expected.iter().fold(0.0, |sum, e| e.mul_add(*e, sum));
            if energy > 0.0 { along / energy } else { 0.0 }
        };
        let hold: Vec<f64> = (self.card.kanji_in.1..self.card.exit.0)
            .map(detail)
            .collect();
        let scale = median(&hold).max(f64::EPSILON);
        self.exit = (self.card.exit.0..self.card.exit.1)
            .map(|index| (detail(index) / scale).clamp(0.0, 1.0))
            .collect();
    }

    /// Each kanji's measured strength per frame from the first kanji, and the card's per exit
    /// frame.
    pub fn strengths(&self) -> (&[Vec<f64>], &[f64]) {
        (&self.glyphs, &self.exit)
    }

    /// Whether movie frame `index` shows this card's kanji.
    pub fn covers(&self, index: usize) -> bool {
        (self.card.kanji_in.0..self.card.exit.1).contains(&index)
    }

    /// Replaces the kanji in movie frame `index` with the English.
    pub fn draw(&self, index: usize, planes: [&mut [u8]; 3]) {
        if !self.covers(index) {
            return;
        }
        let exiting = index >= self.card.exit.0;
        let strength = if exiting {
            self.exit[index - self.card.exit.0]
        } else {
            1.0
        };
        let ink = self.ink(index);
        let lettering = &self.lettering;
        let mut clean = vec![0.0; WIDTH];
        for (plane, pixels) in planes.into_iter().enumerate() {
            let (top, bottom) = band_rows(plane);
            let width = plane_width(plane);
            let step = if plane == 0 { 1 } else { 2 };
            let (left, right) = (
                self.card.columns.0 / step,
                self.card.columns.1.div_ceil(step),
            );
            let (ink_left, ink_right) = (
                lettering.left / step,
                (lettering.left + lettering.width).div_ceil(step).min(width),
            );
            for row in 0..bottom - top {
                self.clean_row(plane, row, index, &mut clean[..width]);
                let line = &mut pixels[(top + row) * width..(top + row + 1) * width];
                let mask = if index < self.card.kanji_in.1 {
                    &self.entry_mask[plane]
                } else {
                    &self.hold_mask[plane]
                };
                for column in left.min(ink_left)..right.max(ink_right) {
                    let seen = f64::from(line[column]);
                    let band = row * width + column;
                    let mut value = if exiting {
                        (strength * self.alpha[plane][band])
                            .mul_add(clean[column] - BLACK[plane], seen)
                    } else {
                        f64::from(mask[band]).mul_add(clean[column] - seen, seen)
                    };
                    let under = if exiting && self.card.how_it_exits == Exit::Shot {
                        clean[column]
                    } else {
                        value
                    };
                    let coverage = ink_at(&ink, lettering, plane, top + row, column);
                    value = (strength * coverage).mul_add(BLACK[plane] - under, value);
                    line[column] = to_u8(value + 0.5);
                }
            }
        }
    }

    /// The English's ink over its box in movie frame `index`: each letter as strong as the
    /// kanji at its place across the name while they come in, and all as strong as the card.
    fn ink(&self, index: usize) -> Vec<f32> {
        if index >= self.card.exit.0 {
            return self.lettering.ink(&|_| 1.0, &|_| 0.0);
        }
        let frame = index - self.card.kanji_in.0;
        let glyphs = &self.glyphs;
        let strength = |position: f32| -> f32 {
            let last = glyphs.len().saturating_sub(1);
            let place = position * to_f32(last);
            let below = images::to_i64(place).clamp(0, i64::try_from(last).unwrap_or(0));
            let below = usize::try_from(below).unwrap_or(0);
            let above = (below + 1).min(last);
            let part = f64::from(place - to_f32(below));
            let value = glyphs[below][frame].mul_add(1.0 - part, glyphs[above][frame] * part);
            f32::from(to_u8(value.mul_add(255.0, 0.5))) / 255.0
        };
        self.lettering.ink(&strength, &|position| {
            ENTRY_BLUR * (1.0 - strength(position))
        })
    }
}

/// The ink at band pixel (`row`, `column`) of `plane`: for chroma, the mean of the four luma
/// pixels it covers.
fn ink_at(ink: &[f32], lettering: &Lettering, plane: usize, row: usize, column: usize) -> f64 {
    let read = |y: usize, x: usize| -> f64 {
        let (Some(y), Some(x)) = (y.checked_sub(lettering.top), x.checked_sub(lettering.left))
        else {
            return 0.0;
        };
        if y >= lettering.height || x >= lettering.width {
            return 0.0;
        }
        f64::from(ink[y * lettering.width + x])
    };
    if plane == 0 {
        return read(row, column);
    }
    let (y, x) = (row * 2, column * 2);
    (read(y, x) + read(y, x + 1) + read(y + 1, x) + read(y + 1, x + 1)) / 4.0
}

/// The kanji pixels of the luma band, from the brightest each pixel gets while they hold: while
/// they hold, and wider while they blur in.
fn kanji_masks(capture: &Capture) -> (Vec<bool>, Vec<bool>) {
    let card = capture.card;
    let (top, bottom) = BAND;
    let rows = bottom - top;
    let mut dark = vec![false; rows * WIDTH];
    for row in 0..rows {
        for column in card.columns.0..card.columns.1 {
            let brightest = (card.kanji_in.1..card.exit.0)
                .map(|index| capture.pixel(0, index - capture.first, row, column))
                .max()
                .unwrap_or(u8::MAX);
            dark[row * WIDTH + column] = brightest < KANJI_LEVEL;
        }
    }
    let dark = open(&dark, rows);
    (
        grow(&dark, rows, HOLD_REACH),
        grow(&dark, rows, ENTRY_REACH),
    )
}

/// Drops dark pixels that have no dark neighbour in a 2 × 2 block: noise, not strokes.
fn open(mask: &[bool], rows: usize) -> Vec<bool> {
    let at = |row: usize, column: usize| row < rows && column < WIDTH && mask[row * WIDTH + column];
    let block = |row: usize, column: usize| {
        at(row, column) && at(row + 1, column) && at(row, column + 1) && at(row + 1, column + 1)
    };
    let mut out = vec![false; mask.len()];
    for row in 0..rows {
        for column in 0..WIDTH {
            out[row * WIDTH + column] = (0..2).any(|dy| {
                (0..2).any(|dx| {
                    row.checked_sub(dy)
                        .zip(column.checked_sub(dx))
                        .is_some_and(|(r, c)| block(r, c))
                })
            });
        }
    }
    out
}

/// The mask grown by `reach` pixels in a square.
fn grow(mask: &[bool], rows: usize, reach: usize) -> Vec<bool> {
    let mut out = vec![false; mask.len()];
    for row in 0..rows {
        for column in 0..WIDTH {
            if !mask[row * WIDTH + column] {
                continue;
            }
            for r in row.saturating_sub(reach)..(row + reach + 1).min(rows) {
                for c in column.saturating_sub(reach)..(column + reach + 1).min(WIDTH) {
                    out[r * WIDTH + c] = true;
                }
            }
        }
    }
    out
}

/// A luma band mask at `plane`'s resolution: a chroma pixel is masked when any of its four luma
/// pixels is.
fn scale_mask(mask: &[bool], plane: usize) -> Vec<bool> {
    if plane == 0 {
        return mask.to_vec();
    }
    let (top, bottom) = band_rows(plane);
    let width = plane_width(plane);
    let mut out = vec![false; (bottom - top) * width];
    for row in 0..bottom - top {
        for column in 0..width {
            out[row * width + column] = (0..2).any(|dy| {
                (0..2).any(|dx| {
                    let y = (top + row) * 2 + dy;
                    y >= BAND.0 && y < BAND.1 && mask[(y - BAND.0) * WIDTH + column * 2 + dx]
                })
            });
        }
    }
    out
}

/// A mask as weights with a one-pixel soft edge, so the rebuilt band blends into the frame.
fn soften(mask: &[bool], plane: usize) -> Vec<f32> {
    let width = plane_width(plane);
    let rows = mask.len() / width;
    let hard: Vec<f32> = mask
        .iter()
        .map(|&inside| if inside { 1.0 } else { 0.0 })
        .collect();
    let soft = images::blur_mask(&hard, width, rows, 1.0);
    hard.iter()
        .zip(soft)
        .map(|(h, s)| h.max(s.min(1.0) * 2.0).min(1.0))
        .collect()
}

/// The rows of `plane` for the fit: pixels of the fit's frames outside the character and, once
/// the kanji show, outside them.
fn fit_rows(
    capture: &Capture,
    plane: usize,
    frames: usize,
    hold: &[bool],
    entry: &[bool],
) -> Vec<Row> {
    let card = capture.card;
    let (top, bottom) = band_rows(plane);
    let width = plane_width(plane);
    let step = if plane == 0 { 1 } else { 2 };
    let character = (card.character.0 / step, card.character.1.div_ceil(step));
    (0..bottom - top)
        .map(|row| {
            let mut values = Vec::with_capacity(frames * width);
            let mut usable = Vec::with_capacity(frames * width);
            for frame in 0..frames {
                let index = capture.first + frame;
                let mask = if index < card.kanji_in.0 {
                    None
                } else if index < card.kanji_in.1 {
                    Some(entry)
                } else {
                    Some(hold)
                };
                for column in 0..width {
                    values.push(f64::from(capture.pixel(plane, frame, row, column)));
                    let kanji = mask.is_some_and(|mask| mask[row * width + column]);
                    let behind = (character.0..character.1).contains(&column);
                    usable.push(!kanji && !behind);
                }
            }
            Row { values, usable }
        })
        .collect()
}

/// The luma alpha averaged over 2 × 2 blocks, at chroma resolution.
fn average_down(luma: &[f64]) -> Vec<f64> {
    let (top, bottom) = band_rows(1);
    let width = plane_width(1);
    let mut out = vec![0.0; (bottom - top) * width];
    for row in 0..bottom - top {
        for column in 0..width {
            let mut sum = 0.0;
            for dy in 0..2 {
                let y = (top + row) * 2 + dy;
                if y < BAND.0 || y >= BAND.1 {
                    continue;
                }
                for dx in 0..2 {
                    sum += luma[(y - BAND.0) * WIDTH + column * 2 + dx];
                }
            }
            out[row * width + column] = sum / 4.0;
        }
    }
    out
}

/// Column spans of the kanji, and their top and bottom rows within the band, from where the
/// alpha is mostly kanji. Gaps narrower than 4 columns belong to one kanji.
fn glyph_spans(alpha: &[f64]) -> (Vec<(usize, usize)>, (usize, usize)) {
    let rows = BAND.1 - BAND.0;
    let solid = |row: usize, column: usize| alpha[row * WIDTH + column] > 0.6;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for column in 0..=WIDTH {
        let inked = column < WIDTH && (0..rows).any(|row| solid(row, column));
        match (inked, start) {
            (true, None) => start = Some(column),
            (false, Some(first)) => {
                match spans.last_mut() {
                    Some(last) if first - last.1 < 5 => last.1 = column - 1,
                    _ => spans.push((first, column - 1)),
                }
                start = None;
            }
            _ => {}
        }
    }
    let inked_rows: Vec<usize> = (0..rows)
        .filter(|&row| (0..WIDTH).any(|column| solid(row, column)))
        .collect();
    let extent = (
        inked_rows.first().copied().unwrap_or(0),
        inked_rows.last().copied().unwrap_or(rows - 1),
    );
    (spans, extent)
}

/// `values` minus their box average over `DETAIL_RADIUS`: the fine detail.
fn high_pass(values: &[f64], width: usize, height: usize) -> Vec<f64> {
    let average = |source: &[f64], across: bool| -> Vec<f64> {
        let mut out = vec![0.0; source.len()];
        for y in 0..height {
            for x in 0..width {
                let (at, len) = if across { (x, width) } else { (y, height) };
                let (low, high) = (
                    at.saturating_sub(DETAIL_RADIUS),
                    (at + DETAIL_RADIUS).min(len - 1),
                );
                let sum: f64 = (low..=high)
                    .map(|k| {
                        if across {
                            source[y * width + k]
                        } else {
                            source[k * width + x]
                        }
                    })
                    .sum();
                out[y * width + x] = sum / to_f64(high - low + 1);
            }
        }
        out
    };
    let low = average(&average(values, true), false);
    values
        .iter()
        .zip(low)
        .map(|(value, low)| value - low)
        .collect()
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

const _: () = assert!(HEIGHT >= BAND.1);
