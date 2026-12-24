use ab_glyph::{Font, FontVec, GlyphId, OutlinedGlyph, PxScale, ScaleFont, VariableFont, point};
use num_traits::ToPrimitive;

use crate::{Error, Glyph, Metrics};

/// Cell size of the fonts [`Rasteriser`] draws for.
const CELL: usize = 32;
const CELL_PX: i32 = 32;
/// Row of the baseline in a 32 px cell.
///
/// Latin capitals of the originals end on row 27, a baseline of 28, but Literata's descenders then pass the screen's bottom edge on the message
/// window's 3rd line. Three rows higher, they clear it.
pub const BASELINE: f32 = 25.0;
/// How far the engine's shadow quad reaches past the fill cell on every side, in pixels.
///
/// Shadow texel coordinate `u` lands on screen at `u × SHADOW_STRETCH − SHADOW_BLEED` from the
/// fill cell (`docs/technical.md#the-shadow-quad`).
pub const SHADOW_BLEED: f32 = 2.0;
/// The shadow quad's size over the cell's: 36 px over 32.
pub const SHADOW_STRETCH: f32 = 36.0 / 32.0;
const MAX_LEVEL: f32 = 15.0;
/// The blur kernel reaches this many sigmas each way.
const KERNEL_SIGMAS: f32 = 3.0;
/// The shadow visibly reaches this many sigmas past the ink.
const VISIBLE_SIGMAS: f32 = 2.0;
/// Variable fonts draw at Regular. Their default instance may be another weight: Source Sans 3
/// defaults to Extra Light.
const REGULAR_WEIGHT: f32 = 400.0;

/// How the shadow layer is made from the fill.
///
/// The fill is moved by `offset` pixels right and down, blurred with a Gaussian of `sigma`
/// pixels, and multiplied by `gain`. The engine draws the shadow layer under the fill, stretched
/// over a quad 2 pixels larger than the cell on every side, so the rasteriser draws the shadow
/// shrunk by the same factor to land it at `offset` on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub offset: (f32, f32),
    pub sigma: f32,
    pub gain: f32,
}

impl Shadow {
    /// The original fonts' shadow, fitted to the shadow layers of `gothp32`.
    pub const ORIGINAL: Self = Self {
        offset: (1.5, 0.5),
        sigma: 1.1,
        gain: 1.2,
    };
    /// A tighter, fainter drop shadow.
    pub const LIGHT: Self = Self {
        offset: (1.0, 0.5),
        sigma: 0.7,
        gain: 0.75,
    };
    /// A soft halo centred on the fill.
    pub const GLOW: Self = Self {
        offset: (0.0, 0.0),
        sigma: 1.0,
        gain: 1.0,
    };
    /// A soft shadow straight down and right, as heavy as the original's on its thicker strokes.
    pub const SOFT: Self = Self {
        offset: (1.0, 1.0),
        sigma: 0.9,
        gain: 1.0,
    };
    /// Half the original offset, at half its strength.
    pub const FAINT: Self = Self {
        offset: (0.75, 0.25),
        sigma: 1.1,
        gain: 0.6,
    };
}

/// Draws characters of a TrueType or OpenType font into 32 px cells.
pub struct Rasteriser {
    font: FontVec,
    scale: PxScale,
    shadow: Shadow,
}

impl Rasteriser {
    /// Loads a font to draw at `em` pixels per em, with `shadow` as its shadow layer. Variable
    /// fonts draw at Regular weight and their default on other axes.
    ///
    /// # Errors
    ///
    /// Fails when the bytes are not a font `ab_glyph` reads.
    pub fn new(font: Vec<u8>, em: f32, shadow: Shadow) -> Result<Self, Error> {
        let mut font = FontVec::try_from_vec(font).map_err(|_| Error::Truetype)?;
        font.set_variation(b"wght", REGULAR_WEIGHT);
        let units_per_em = font.units_per_em().ok_or(Error::Truetype)?;
        let scale = PxScale::from(em * font.height_unscaled() / units_per_em);
        Ok(Self {
            font,
            scale,
            shadow,
        })
    }

    /// The advance of a character in pixels, before rounding to the metrics byte.
    ///
    /// # Errors
    ///
    /// Fails when the font lacks the character.
    pub fn advance(&self, ch: char) -> Result<f32, Error> {
        let id = self.glyph_id(ch)?;
        Ok(self.font.as_scaled(self.scale).h_advance(id))
    }

    /// Draws one character: its fill and shadow cells and its metrics.
    ///
    /// The engine steps the pen by `left + advance` and draws the cell at `left`, so `advance`
    /// is the font's advance less `left`. The ink starts at column 1, or further right when the
    /// shadow reaches far left of the ink, so the shadow fades out inside its quad.
    ///
    /// The metrics can only move a cell down. So a letter that reaches above the cell, as most
    /// accented capitals do by a row or two, is squashed onto the baseline until it fits.
    ///
    /// # Errors
    ///
    /// Fails when the font lacks the character, or the character is wider than the cell.
    pub fn render(&self, ch: char) -> Result<(Glyph, Metrics), Error> {
        let id = self.glyph_id(ch)?;
        let pen_step = round(self.advance(ch)?);
        let mut scale = self.scale;
        if let Some(outline) = self.outline(id, scale) {
            scale.y *= BASELINE / (BASELINE - outline.px_bounds().min.y.min(0.0));
        }
        let Some(fill) = self.outline(id, scale) else {
            let blank = vec![0; CELL * CELL];
            let glyph = Glyph {
                fill: blank.clone(),
                shadow: blank,
            };
            let metrics = Metrics {
                left: 0,
                top: 0,
                advance: byte(ch, pen_step)?,
            };
            return Ok((glyph, metrics));
        };
        let bounds = fill.px_bounds();
        let ink_left = round(bounds.min.x);
        let width = round(bounds.max.x) - ink_left;
        if width > CELL_PX {
            return Err(Error::TooWide {
                ch,
                width,
                cell: CELL,
            });
        }
        let ink_top = round(bounds.min.y);
        // The ink stops a row short of the cell's bottom edge. A glyph too tall for that, such
        // as a long bar, keeps its top and loses its bottom.
        let top = (round(bounds.max.y) - (CELL_PX - 1)).clamp(0, ink_top);
        let left = ink_left - self.ink_column().min(CELL_PX - width);
        let fill_coverage = coverage(&fill, (left, top));
        let shadow_coverage = self.shadow_outline(id, scale, (left, top)).map_or_else(
            || vec![0.0; CELL * CELL],
            |shadow| coverage(&shadow, (0, 0)),
        );
        let glyph = Glyph {
            fill: fill_coverage.iter().map(|&value| level(value)).collect(),
            shadow: blur(&shadow_coverage, self.shadow.sigma / SHADOW_STRETCH)
                .iter()
                .map(|&value| level(value * self.shadow.gain))
                .collect(),
        };
        let metrics = Metrics {
            left: i8::try_from(left).map_err(|_| Error::Metric { ch, value: left })?,
            top: byte(ch, top)?,
            advance: byte(ch, pen_step - left)?,
        };
        Ok((glyph, metrics))
    }

    /// The cell column the ink starts on: far enough right that the shadow's visible reach left
    /// of the ink ends inside the shadow quad's first texel.
    fn ink_column(&self) -> i32 {
        let reach = VISIBLE_SIGMAS.mul_add(self.shadow.sigma, -self.shadow.offset.0);
        round((reach - SHADOW_BLEED + SHADOW_STRETCH).ceil()).max(1)
    }

    fn glyph_id(&self, ch: char) -> Result<GlyphId, Error> {
        let id = self.font.glyph_id(ch);
        if id.0 == 0 {
            return Err(Error::Missing(ch));
        }
        Ok(id)
    }

    fn outline(&self, id: GlyphId, scale: PxScale) -> Option<OutlinedGlyph> {
        let glyph = id.with_scale_and_position(scale, point(0.0, BASELINE));
        self.font.outline_glyph(glyph)
    }

    /// The fill at `scale` moved by the shadow's offset, in the texels of a shadow cell whose
    /// fill cell sits at `(left, top)` from the pen.
    fn shadow_outline(
        &self,
        id: GlyphId,
        scale: PxScale,
        (left, top): (i32, i32),
    ) -> Option<OutlinedGlyph> {
        let scale = PxScale {
            x: scale.x / SHADOW_STRETCH,
            y: scale.y / SHADOW_STRETCH,
        };
        let (x, y) = self.shadow.offset;
        let x = (x + SHADOW_BLEED - pixels(left)) / SHADOW_STRETCH;
        let y = (BASELINE + y + SHADOW_BLEED - pixels(top)) / SHADOW_STRETCH;
        self.font
            .outline_glyph(id.with_scale_and_position(scale, point(x, y)))
    }
}

/// Coverage of an outline in a cell whose top-left pixel is `origin` in pen coordinates.
fn coverage(outline: &OutlinedGlyph, (left, top): (i32, i32)) -> Vec<f32> {
    let bounds = outline.px_bounds();
    let column_shift = round(bounds.min.x) - left;
    let row_shift = round(bounds.min.y) - top;
    let mut cell = vec![0.0; CELL * CELL];
    outline.draw(|x, y, value| {
        let column = i32::try_from(x).map_or(-1, |x| x + column_shift);
        let row = i32::try_from(y).map_or(-1, |y| y + row_shift);
        if let (Ok(column), Ok(row)) = (usize::try_from(column), usize::try_from(row))
            && column < CELL
            && row < CELL
        {
            cell[row * CELL + column] = value;
        }
    });
    cell
}

/// Separable Gaussian blur of one cell, treating everything outside it as empty.
fn blur(cell: &[f32], sigma: f32) -> Vec<f32> {
    if sigma <= 0.0 {
        return cell.to_vec();
    }
    let radius = round((KERNEL_SIGMAS * sigma).ceil()).clamp(1, CELL_PX);
    let kernel: Vec<f32> = (-radius..=radius)
        .map(|tap| {
            let distance = f64::from(tap);
            (-distance * distance / (2.0 * f64::from(sigma * sigma))).exp()
        })
        .map(|weight| weight.to_f32().unwrap_or(f32::NAN))
        .collect();
    let radius = radius.unsigned_abs() as usize;
    let total: f32 = kernel.iter().sum();
    let kernel: Vec<f32> = kernel.iter().map(|weight| weight / total).collect();
    let pass = |source: &[f32], step: (usize, usize)| -> Vec<f32> {
        let mut out = vec![0.0; CELL * CELL];
        for row in 0..CELL {
            for column in 0..CELL {
                out[row * CELL + column] = kernel
                    .iter()
                    .enumerate()
                    .filter_map(|(tap, weight)| {
                        let source_row = (row + tap * step.0).checked_sub(radius * step.0)?;
                        let source_column = (column + tap * step.1).checked_sub(radius * step.1)?;
                        (source_row < CELL && source_column < CELL)
                            .then(|| weight * source[source_row * CELL + source_column])
                    })
                    .sum();
            }
        }
        out
    };
    pass(&pass(cell, (0, 1)), (1, 0))
}

fn level(coverage: f32) -> u8 {
    (coverage * MAX_LEVEL)
        .round()
        .clamp(0.0, MAX_LEVEL)
        .to_u8()
        .unwrap_or(0)
}

fn pixels(value: i32) -> f32 {
    value.to_f32().unwrap_or(f32::NAN)
}

fn round(value: f32) -> i32 {
    value.round().to_i32().unwrap_or(0)
}

fn byte(ch: char, value: i32) -> Result<u8, Error> {
    u8::try_from(value).map_err(|_| Error::Metric { ch, value })
}
