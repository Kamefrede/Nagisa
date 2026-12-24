//! The English names, drawn as the kanji are: black serif letters with a soft shadow below and
//! to the right.

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, point};
use images::{blur_mask, to_f32, to_i64};

use crate::{Error, WIDTH};

/// Crimson Pro Regular, SIL Open Font License 1.1, shipped by the images crate. Its strokes
/// match the kanji's Mincho strokes in thickness.
const CRIMSON_PRO_REGULAR: &[u8] = include_bytes!("../../images/fonts/CrimsonPro-Regular.ttf");

/// Pixels per em: capitals come out about 28 pixels tall, three quarters of the kanji, so the
/// lowercase sits as heavy as the kanji do.
const EM: f32 = 46.0;
/// Extra space between letters, as the kanji are set wide.
const TRACKING: f32 = 1.5;
/// The kanji's shadow, fitted on the Furukawa card: the letters' coverage moved 2 pixels right
/// and down, blurred, and strengthened.
const SHADOW_OFFSET: usize = 2;
const SHADOW_BLUR: f32 = 3.0;
const SHADOW_GAIN: f32 = 1.2;
/// Room around the letters for the shadow.
const MARGIN: usize = 12;

/// A name laid out in a box of the frame, one coverage mask per letter.
#[derive(Debug, Clone)]
pub struct Lettering {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
    /// Each letter's coverage over the whole box, and where its middle lies across the name,
    /// from 0 at the left to 1 at the right.
    pub letters: Vec<(Vec<f32>, f32)>,
}

/// Where a name goes: its left or right end, and its baseline, in frame pixels.
#[derive(Debug, Clone, Copy)]
pub enum Anchor {
    Left(usize),
    Right(usize),
}

impl Lettering {
    /// Lays out `name`, the name of the card called `card`, with its end at `anchor` and its
    /// baseline on row `baseline`.
    ///
    /// # Errors
    ///
    /// When the bundled font doesn't load or lacks a letter, or the name leaves the frame.
    pub fn new(
        card: &'static str,
        name: &str,
        anchor: Anchor,
        baseline: usize,
    ) -> Result<Self, Error> {
        let font = FontRef::try_from_slice(CRIMSON_PRO_REGULAR).map_err(|_| Error::Font)?;
        let units_per_em = font.units_per_em().unwrap_or(1000.0);
        let scale = PxScale::from(EM * font.height_unscaled() / units_per_em);
        let scaled = font.as_scaled(scale);
        let mut pens = Vec::new();
        let mut pen = 0.0;
        let mut previous: Option<GlyphId> = None;
        for ch in name.chars() {
            let id = scaled.glyph_id(ch);
            if id.0 == 0 {
                return Err(Error::MissingGlyph { card, ch });
            }
            if let Some(previous) = previous {
                pen += scaled.kern(previous, id) + TRACKING;
            }
            pens.push((id, pen));
            pen += scaled.h_advance(id);
            previous = Some(id);
        }
        let name_width = pen;
        let ascent = scaled.ascent();
        let descent = -scaled.descent();
        let room = match anchor {
            Anchor::Left(x) => WIDTH.saturating_sub(x),
            Anchor::Right(x) => x,
        };
        if name_width > to_f32(room) {
            let name = name.to_owned();
            return Err(Error::TooWide { card, name });
        }
        let width = usize::try_from(to_i64(name_width.ceil())).unwrap_or(0) + 2 * MARGIN;
        let height = usize::try_from(to_i64((ascent + descent).ceil())).unwrap_or(0) + 2 * MARGIN;
        let name_left = match anchor {
            Anchor::Left(x) => x,
            Anchor::Right(x) => {
                x.saturating_sub(usize::try_from(to_i64(name_width.round())).unwrap_or(0))
            }
        };
        let left = name_left.saturating_sub(MARGIN);
        let top =
            baseline.saturating_sub(usize::try_from(to_i64(ascent.ceil())).unwrap_or(0) + MARGIN);
        let origin_x = to_f32(name_left - left);
        let origin_y = to_f32(baseline - top);
        let mut letters = Vec::new();
        for (id, pen) in pens {
            let glyph = id.with_scale_and_position(scale, point(origin_x + pen, origin_y));
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            let mut mask = vec![0.0_f32; width * height];
            outline.draw(|gx, gy, coverage| {
                let column = to_i64(bounds.min.x) + i64::from(gx);
                let row = to_i64(bounds.min.y) + i64::from(gy);
                if let (Ok(column), Ok(row)) = (usize::try_from(column), usize::try_from(row))
                    && column < width
                    && row < height
                {
                    mask[row * width + column] = coverage.clamp(0.0, 1.0);
                }
            });
            let middle = f32::midpoint(bounds.min.x, bounds.max.x) - origin_x;
            letters.push((mask, (middle / name_width).clamp(0.0, 1.0)));
        }
        Ok(Self {
            left,
            top,
            width,
            height,
            letters,
        })
    }

    /// The ink of the name, shadow included, with each letter at `opacity(position)` and blurred
    /// by `blur(position)` pixels, where `position` runs from 0 at the left to 1 at the right.
    pub fn ink(&self, opacity: &dyn Fn(f32) -> f32, blur: &dyn Fn(f32) -> f32) -> Vec<f32> {
        let mut text = vec![0.0_f32; self.width * self.height];
        for (mask, position) in &self.letters {
            let strength = opacity(*position);
            if strength <= 0.0 {
                continue;
            }
            let blurred = blur_mask(mask, self.width, self.height, blur(*position));
            for (sum, coverage) in text.iter_mut().zip(blurred) {
                *sum = strength.mul_add(coverage, *sum).min(1.0);
            }
        }
        let mut moved = vec![0.0_f32; text.len()];
        for row in SHADOW_OFFSET..self.height {
            for column in SHADOW_OFFSET..self.width {
                moved[row * self.width + column] =
                    text[(row - SHADOW_OFFSET) * self.width + column - SHADOW_OFFSET];
            }
        }
        let shadow = blur_mask(&moved, self.width, self.height, SHADOW_BLUR);
        text.iter()
            .zip(shadow)
            .map(|(&text, shadow)| {
                let shadow = (shadow * SHADOW_GAIN).min(1.0);
                (1.0 - text).mul_add(shadow - 1.0, 1.0)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Anchor, Lettering};

    #[test]
    fn a_name_that_cannot_be_drawn_is_named_with_the_reason() {
        let lay_out = |name: &str| Lettering::new("fuko_ibuki", name, Anchor::Left(140), 100);
        lay_out("Fúko Íbuki").unwrap();
        let error = |name: &str| lay_out(name).unwrap_err().to_string();
        assert_eq!(
            error("Фуко"),
            "opening_cards.fuko_ibuki: the font has no 'Ф'"
        );
        assert!(error(&"Fuko ".repeat(20)).contains("doesn't fit the frame"));
    }
}
