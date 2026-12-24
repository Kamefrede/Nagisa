//! Black antialiased text in Literata, as the staff rolls draw it.

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont, VariableFont, point};
use images::{Rgba, to_i64};
use num_traits::ToPrimitive;
use translation::listed;

use crate::Error;

/// Literata, SIL Open Font License 1.1, shipped by the builder for the message font.
const LITERATA: &[u8] = include_bytes!("../../builder/fonts/Literata.ttf");
/// Semibold. Regular's hairlines thin out at roll sizes over bright CGs; Steam's roll is about
/// this heavy.
const WEIGHT: f32 = 600.0;

pub struct Face {
    font: FontVec,
}

impl Face {
    /// Literata at Semibold.
    ///
    /// # Errors
    ///
    /// When the bundled font doesn't load.
    pub fn literata() -> Result<Self, Error> {
        let mut font = FontVec::try_from_vec(LITERATA.to_vec()).map_err(|_| Error::Font)?;
        font.set_variation(b"wght", WEIGHT);
        Ok(Self { font })
    }

    /// The letters of `text` that the font lacks, listed for a message.
    pub fn missing(&self, text: &str) -> Option<String> {
        listed(text.chars().filter(|&ch| self.font.glyph_id(ch).0 == 0))
    }

    /// `ab_glyph` scales by the font's line height; this is the scale for `em` pixels per em.
    fn scale(&self, em: f32) -> PxScale {
        let units_per_em = self.font.units_per_em().unwrap_or(1000.0);
        PxScale::from(em * self.font.height_unscaled() / units_per_em)
    }

    /// The height of a capital letter at `em` pixels per em.
    pub fn cap_height(&self, em: f32) -> f32 {
        let scaled = self.font.as_scaled(self.scale(em));
        let glyph = scaled.scaled_glyph('H');
        self.font
            .outline_glyph(glyph)
            .map_or(em * 0.7, |outline| -outline.px_bounds().min.y)
    }

    /// The pen advance of `text` at `em` pixels per em, kerning included.
    pub fn width(&self, text: &str, em: f32) -> f32 {
        let scaled = self.font.as_scaled(self.scale(em));
        let mut width = 0.0;
        let mut previous: Option<GlyphId> = None;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(previous) = previous {
                width += scaled.kern(previous, id);
            }
            width += scaled.h_advance(id);
            previous = Some(id);
        }
        width
    }

    /// Draws `text` in black onto `canvas` with its pen starting at `x` on `baseline`.
    pub fn draw(&self, canvas: &mut Rgba, text: &str, x: f32, baseline: f32, em: f32) {
        let scaled = self.font.as_scaled(self.scale(em));
        let mut pen = x;
        let mut previous: Option<GlyphId> = None;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(previous) = previous {
                pen += scaled.kern(previous, id);
            }
            let glyph = id.with_scale_and_position(scaled.scale(), point(pen, baseline));
            pen += scaled.h_advance(id);
            previous = Some(id);
            let Some(outline) = self.font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, coverage| {
                let column = to_i64(bounds.min.x) + i64::from(gx);
                let row = to_i64(bounds.min.y) + i64::from(gy);
                ink(canvas, column, row, coverage);
            });
        }
    }
}

/// Lays black ink of `coverage` over the pixel at (`column`, `row`), if it is on the canvas.
fn ink(canvas: &mut Rgba, column: i64, row: i64, coverage: f32) {
    let (Ok(x), Ok(y)) = (usize::try_from(column), usize::try_from(row)) else {
        return;
    };
    if x >= canvas.width || y >= canvas.height {
        return;
    }
    let pixel = &mut canvas.pixels[y * canvas.width + x];
    let below = f32::from(pixel[3]) / 255.0;
    let ink = coverage.clamp(0.0, 1.0);
    let alpha = below.mul_add(1.0 - ink, ink);
    if alpha <= 0.0 {
        return;
    }
    for channel in &mut pixel[..3] {
        let value = f32::from(*channel) * below * (1.0 - ink) / alpha;
        *channel = to_byte(value);
    }
    pixel[3] = to_byte(alpha * 255.0);
}

pub fn to_byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0).to_u8().unwrap_or(0)
}
