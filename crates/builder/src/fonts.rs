//! The message font: Literata drawn into the four font slots and `merged.pro`.
//!
//! The player picks one of four 32 px fonts in Config, and every message uses that slot. Each
//! slot gets the same Latin glyphs, so the choice no longer changes the Latin text. The engine
//! draws with the slot's `.pro` and measures lines with `merged.pro`
//! (`docs/technical.md#word-wrap`), so `merged.pro` takes the widest pen step of the four slots.

use std::collections::BTreeMap;
use std::path::Path;

use font::{Fnt, Metrics, Pro, Rasteriser, Shadow};

use translation::{Place, Problem};

use crate::charset::Charset;

/// Literata, SIL Open Font License 1.1 (`fonts/OFL.txt`), from `github.com/googlefonts/literata`.
const LITERATA: &[u8] = include_bytes!("../fonts/Literata.ttf");
/// Pixels per em. About 63 characters of English fit the 848 px line, so a Steam page of 3
/// lines of 60 characters fits the window.
const EM: f32 = 28.0;
/// The shadow every slot is drawn with.
pub const SHADOW: Shadow = Shadow::LIGHT;

/// imgsys IDs of the `.fnt` and `.pro` of each slot: `gothp32`, `mgothp32`, `minp32`, `mdnp32`.
const SLOTS: [(u32, u32); 4] = [
    (0x3e3_a382, 0x75a_e8f1),
    (0x10d_f753, 0x5b4_bc20),
    (0x8f9_97cc, 0xc40_dcbf),
    (0x9b6_709b, 0xd0f_3be8),
];
/// `merged.pro` in imgsys.
pub const MERGED_PRO: u32 = 0x8f0_523c;

#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("imgsys: {0}")]
    Archive(#[from] tblpak::Error),
    #[error("font: {0}")]
    Font(#[from] font::Error),
    #[error("{ch:?} steps {step} px, more than merged.pro stores")]
    Step { ch: char, step: i32 },
}

/// The rebuilt font files.
#[derive(Debug)]
pub struct Fonts {
    /// New contents by imgsys ID: four `.fnt`/`.pro` pairs and `merged.pro`.
    pub files: BTreeMap<u32, Vec<u8>>,
    /// The rebuilt `merged.pro`, which the engine measures lines with.
    pub merged: Pro,
    /// The characters of the text that the fonts can't show.
    pub problems: Vec<Problem>,
}

/// Draws the Latin characters of `charset` into every font slot of the Vita's imgsys, with
/// `shadow`.
///
/// # Errors
///
/// Fails when imgsys does not read.
pub fn build(vita: &Path, shadow: Shadow, charset: &Charset) -> Result<Fonts, FontError> {
    let rasteriser = Rasteriser::new(LITERATA.to_vec(), EM, shadow)?;
    let mut chars = charset.drawn();
    let mut problems = Vec::new();
    let mut lacks = |ch: char, place: &Place| {
        let message = format!("has '{ch}', which the game's text font can't show.");
        problems.push(Problem::new(place.clone(), message));
    };
    for (ch, code, place) in charset.used() {
        if chars.contains(&(ch, code)) && rasteriser.render(ch).is_err() {
            chars.retain(|&(drawn, _)| drawn != ch);
            lacks(ch, place);
        }
    }
    let mut imgsys = tblpak::Archive::open(&vita.join("imgsys.tbl"))?;
    let mut files = BTreeMap::new();
    let mut pros = Vec::with_capacity(SLOTS.len());
    for (slot, (fnt_id, pro_id)) in SLOTS.into_iter().enumerate() {
        let mut fnt = Fnt::parse(&imgsys.read(fnt_id)?)?;
        let mut pro = Pro::parse(&imgsys.read(pro_id)?)?;
        // The four slots hold the same characters.
        if slot == 0 {
            for (ch, code, place) in charset.used() {
                if fnt.codes().binary_search(&code).is_err() {
                    lacks(ch, place);
                }
            }
        }
        font::build(&mut fnt, &mut pro, &rasteriser, &chars)?;
        files.insert(fnt_id, fnt.to_bytes());
        files.insert(pro_id, pro.to_bytes());
        pros.push(pro);
    }
    let mut merged = Pro::parse(&imgsys.read(MERGED_PRO)?)?;
    for (ch, code) in chars {
        let step = pros
            .iter()
            .filter_map(|pro| pro.get(code))
            .map(|metrics| i32::from(metrics.left) + i32::from(metrics.advance))
            .max()
            .unwrap_or(0);
        let advance = u8::try_from(step).map_err(|_| FontError::Step { ch, step })?;
        merged.set(
            code,
            Metrics {
                left: 0,
                top: 0,
                advance,
            },
        )?;
    }
    files.insert(MERGED_PRO, merged.to_bytes());
    Ok(Fonts {
        files,
        merged,
        problems,
    })
}

#[cfg(test)]
mod tests {
    use font::{Rasteriser, SHADOW_BLEED, SHADOW_STRETCH, Shadow, charmap};

    use super::{EM, LITERATA, SHADOW};

    /// Rows from the top of the message window's 3rd line to the bottom of the screen: the line
    /// starts at y 508 (426 plus two 41 px line pitches) on a 544-row screen.
    const LAST_LINE_ROWS: usize = 36;

    #[test]
    fn the_pen_steps_by_the_fonts_advance() {
        for shadow in [SHADOW, Shadow::ORIGINAL, Shadow::GLOW] {
            let rasteriser = Rasteriser::new(LITERATA.to_vec(), EM, shadow).expect("Literata");
            for &(ch, _) in charmap::CHARS {
                let (_, metrics) = rasteriser.render(ch).expect("draws");
                let step = i32::from(metrics.left) + i32::from(metrics.advance);
                let advance = f64::from(rasteriser.advance(ch).expect("has it")).round();
                assert_eq!(f64::from(step), advance, "{ch:?}");
            }
        }
    }

    #[test]
    fn descenders_on_the_last_line_stay_on_screen() {
        let rasteriser = Rasteriser::new(LITERATA.to_vec(), EM, SHADOW).expect("Literata");
        for &(ch, _) in charmap::CHARS {
            let (glyph, metrics) = rasteriser.render(ch).expect("draws");
            let inked = |layer: &[u8]| layer.chunks(32).rposition(|row| row.iter().any(|&v| v > 0));
            let fill_end = inked(&glyph.fill).map(|row| pixels(row + 1));
            let shadow_end = inked(&glyph.shadow)
                .map(|row| pixels(row + 1).mul_add(SHADOW_STRETCH, -SHADOW_BLEED));
            for end in [fill_end, shadow_end].into_iter().flatten() {
                let bottom = f32::from(metrics.top) + end;
                assert!(
                    bottom <= pixels(LAST_LINE_ROWS),
                    "{ch:?} reaches row {bottom}"
                );
            }
        }
    }

    /// Literata's accented capitals reach above the cell, which would cut their accents off.
    #[test]
    fn accented_capitals_keep_their_accents_and_stand_on_the_baseline() {
        let rasteriser = Rasteriser::new(LITERATA.to_vec(), EM, SHADOW).expect("Literata");
        let rows = |ch| {
            let (glyph, metrics) = rasteriser.render(ch).expect("draws");
            assert_eq!(metrics.top, 0, "{ch:?}");
            let inked: Vec<usize> = (0..32)
                .filter(|row| glyph.fill[row * 32..][..32].iter().any(|&level| level > 3))
                .collect();
            (inked[0], inked[inked.len() - 1])
        };
        for (plain, accented) in [('E', 'É'), ('U', 'Ú'), ('A', 'Ấ')] {
            let (plain, accented) = (rows(plain), rows(accented));
            assert!(accented.0 < plain.0, "the accent sits above the letter");
            assert_eq!(accented.1, plain.1, "both stand on the baseline");
        }
    }

    /// Every character's fill and shadow fade out before the cell's edge, so neither is cut off.
    #[test]
    fn no_glyph_touches_its_cell_edge() {
        for shadow in [Shadow::LIGHT, Shadow::FAINT] {
            let rasteriser = Rasteriser::new(LITERATA.to_vec(), EM, shadow).expect("Literata");
            for &(ch, _) in charmap::CHARS {
                let (glyph, _) = rasteriser.render(ch).expect("draws");
                for (name, layer) in [("fill", &glyph.fill), ("shadow", &glyph.shadow)] {
                    let on_edge = (0..32).any(|i| {
                        [
                            layer[i],
                            layer[31 * 32 + i],
                            layer[i * 32],
                            layer[i * 32 + 31],
                        ]
                        .iter()
                        .any(|&level| level > 0)
                    });
                    assert!(
                        !on_edge,
                        "{shadow:?}: {ch:?}'s {name} touches the cell edge"
                    );
                }
            }
        }
    }

    /// The engine stretches the shadow cell 9/8 about the fill cell's centre. Seen on screen
    /// through that stretch, each shadow must be its fill moved by the offset and widened by the
    /// blur: same centre plus offset, same spread plus sigma. A shadow drawn 1:1 with the fill
    /// lands up to 2 px off on narrow glyphs and spreads 12% too wide on wide ones.
    #[test]
    fn shadows_land_at_their_offset_on_screen() {
        for shadow in [Shadow::LIGHT, Shadow::FAINT] {
            let rasteriser = Rasteriser::new(LITERATA.to_vec(), EM, shadow).expect("Literata");
            for &(ch, _) in charmap::CHARS {
                let (glyph, _) = rasteriser.render(ch).expect("draws");
                let Some(fill) = moments(&glyph.fill, |texel| texel) else {
                    continue;
                };
                let screen = |texel: f32| texel.mul_add(SHADOW_STRETCH, -SHADOW_BLEED);
                let cast = moments(&glyph.shadow, screen).expect("a drawn glyph has a shadow");
                let offset: [f32; 2] = shadow.offset.into();
                for axis in 0..2 {
                    let centre = cast.centre[axis] - fill.centre[axis] - offset[axis];
                    let blurred = shadow
                        .sigma
                        .mul_add(shadow.sigma, fill.variance[axis])
                        .sqrt();
                    let spread = cast.variance[axis].sqrt() - blurred;
                    assert!(
                        centre.abs() < 0.3,
                        "{shadow:?}: {ch:?}'s shadow is {centre} px off on axis {axis}"
                    );
                    assert!(
                        spread.abs() < 0.3,
                        "{shadow:?}: {ch:?}'s shadow spreads {spread} px wider than its blurred \
                         fill on axis {axis}"
                    );
                }
            }
        }
    }

    struct Moments {
        centre: [f32; 2],
        variance: [f32; 2],
    }

    /// Centre and variance of a layer's ink in screen pixels, with `screen` placing a texel
    /// coordinate on screen.
    fn moments(layer: &[u8], screen: impl Fn(f32) -> f32) -> Option<Moments> {
        let ink: Vec<([f32; 2], f32)> = layer
            .iter()
            .enumerate()
            .filter(|&(_, &level)| level > 0)
            .map(|(i, &level)| {
                let at = |texel: usize| screen(pixels(texel) + 0.5);
                ([at(i % 32), at(i / 32)], f32::from(level))
            })
            .collect();
        let total: f32 = ink.iter().map(|&(_, weight)| weight).sum();
        if total == 0.0 {
            return None;
        }
        let mean = |axis: usize| ink.iter().map(|(at, w)| at[axis] * w).sum::<f32>() / total;
        let centre = [mean(0), mean(1)];
        let variance = |axis: usize| {
            ink.iter()
                .map(|(at, w)| (at[axis] - centre[axis]).powi(2) * w)
                .sum::<f32>()
                / total
        };
        Some(Moments {
            centre,
            variance: [variance(0), variance(1)],
        })
    }

    fn pixels(value: usize) -> f32 {
        f32::from(u16::try_from(value).unwrap_or(u16::MAX))
    }
}
