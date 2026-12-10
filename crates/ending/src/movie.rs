//! The ending movie's frames: Steam's second staff roll re-composed on the Vita's timeline.
//!
//! `ed00.mp4` is Steam's Seen 9999 roll 1 rendered for 16:9, without lyrics
//! (`docs/technical.md#the-ending`). Every frame here is built from Steam's CGs on Steam's
//! millisecond schedule, with the Vita's framing of each CG, Steam's English lyrics split to fit
//! the 16:9 frame, the English title cards and the English roll at the Vita movie's positions and
//! speed. Layers, bottom to top: CG, title card, roll, border, lyric.

use std::collections::HashMap;
use std::path::Path;

use images::{Rgba, to_f64};
use num_traits::ToPrimitive;

use crate::{Credits, Error};

/// The frame's width and height, the Vita screen's.
pub const FRAME_SIZE: (u16, u16) = (960, 544);
const WIDTH: usize = FRAME_SIZE.0 as usize;
const HEIGHT: usize = FRAME_SIZE.1 as usize;
/// The Vita movie's frame count, 282.015 s at 29.97 fps.
pub const FRAME_COUNT: usize = 8452;
/// Seconds per frame, as a fraction.
pub const FRAME_DURATION: (i32, i32) = (1001, 30000);

/// Steam's plain white image.
const WHITE: &str = "SIRO";
/// The CG on screen when the roll starts: the scene's last one, which fades to white.
const OPENING_CG: &str = "FGNG20";

/// The CG schedule of Seen 9999 roll 1: start in ms, CG, crossfade length in ms.
const SCHEDULE: [(u32, &str, u32); 30] = [
    (0, WHITE, 25_000),
    (39_000, "ED1_01", 5_000),
    (58_000, "ED1_02", 5_000),
    (77_000, "ED1_03", 5_000),
    (100_000, "ED1_04", 5_000),
    (115_000, WHITE, 3_000),
    (119_000, "ED2_01", 3_000),
    (136_000, WHITE, 2_000),
    (138_000, "ED2_02", 3_000),
    (155_000, WHITE, 3_000),
    (159_000, "ED3_01", 3_000),
    (164_400, "ED3_02", 3_000),
    (169_800, "ED3_03", 3_000),
    (175_200, "ED3_04", 3_000),
    (180_632, "ED3_05", 3_000),
    (186_000, "ED3_06", 3_000),
    (191_400, "ED3_07", 3_000),
    (197_000, "ED3_08", 3_000),
    (201_000, "ED3_09", 3_000),
    (205_000, "ED3_10", 3_000),
    (209_000, "ED3_11", 3_000),
    (215_000, "ED3_12", 3_000),
    (219_000, "ED3_13", 3_000),
    (224_000, "ED3_14", 3_000),
    (228_000, "ED3_15", 3_000),
    (232_000, WHITE, 3_000),
    (237_000, "ED4_01", 3_000),
    (254_000, WHITE, 3_000),
    (259_000, "ED4_02", 3_000),
    (270_000, WHITE, 5_000),
];

/// How the Vita movie frames each 1280 × 960 CG: scale, then the crop's top-left corner in Vita
/// pixels. Fitted against `ed00.mp4`; a negative origin leaves white above or left of the CG.
const FRAMING: [(&str, f64, f64, f64); 24] = [
    ("FGNG20", 0.75, 0.0, 133.0),
    ("ED1_01", 0.75, 0.0, 48.3),
    ("ED1_02", 0.75, 0.0, 48.3),
    ("ED1_03", 0.75, 0.0, 48.3),
    ("ED1_04", 0.75, 0.0, 48.3),
    ("ED2_01", 0.75, 0.0, 41.1),
    ("ED2_02", 0.7503, -0.9, 0.4),
    ("ED3_01", 0.75, 0.0, -2.0),
    ("ED3_02", 0.75, 0.0, -2.0),
    ("ED3_03", 0.75, 0.0, 48.3),
    ("ED3_04", 0.75, 0.0, 48.3),
    ("ED3_05", 0.75, 0.0, -2.0),
    ("ED3_06", 0.75, 0.0, 23.6),
    ("ED3_07", 0.75, 0.0, 48.3),
    ("ED3_08", 0.75, 0.0, 48.3),
    ("ED3_09", 0.75, 0.0, 48.3),
    ("ED3_10", 0.75, 0.0, -2.0),
    ("ED3_11", 0.75, 0.0, 23.6),
    ("ED3_12", 0.75, 0.0, 48.3),
    ("ED3_13", 0.75, 0.0, 48.3),
    ("ED3_14", 0.75, 0.0, -2.0),
    ("ED3_15", 0.75, 0.0, 35.7),
    ("ED4_01", 0.76, 6.5, 27.6),
    ("ED4_02", 0.7203, -19.2, 74.0),
];

/// Lyrics (object 66 of the roll): start in ms, the lyric shown or `None` to hide it, and the
/// fade in or out in ms. A lyric replacing another shows at once; fades apply from or to hidden.
const LYRICS: [(u32, Option<&str>, u32); 25] = [
    (38_240, Some("ED2_JA1"), 1_000),
    (46_380, Some("ED2_JA2"), 0),
    (57_480, Some("ED2_JA3"), 0),
    (65_940, Some("ED2_JA4"), 0),
    (76_720, Some("ED2_JA5"), 0),
    (85_660, Some("ED2_JA6"), 0),
    (94_700, Some("ED2_JA7"), 0),
    (97_620, None, 1_500),
    (118_660, Some("ED2_JA9"), 250),
    (128_390, Some("ED2_JA10"), 0),
    (137_970, Some("ED2_JA11"), 0),
    (147_570, Some("ED2_JA12"), 0),
    (155_985, None, 2_000),
    (158_350, Some("ED2_JA13"), 250),
    (167_930, Some("ED2_JA14"), 0),
    (177_580, Some("ED2_JA15"), 0),
    (185_940, Some("ED2_JA16"), 0),
    (193_200, None, 1_500),
    (195_820, Some("ED2_JA9"), 250),
    (205_430, Some("ED2_JA19"), 0),
    (215_000, Some("ED2_JA11"), 0),
    (224_550, Some("ED2_JA21"), 0),
    (234_230, Some("ED2_JA22"), 0),
    (243_830, Some("ED2_JA23"), 0),
    (255_550, None, 3_000),
];

/// The white vignette under the lyrics, shown from and hidden at these ms.
const BORDER: (&str, u32, u32) = ("ED2_BORD", 158_350, 234_230);

/// Steam overlays are 1280 × 960 and the frame keeps 0.75 of them. The upper half moves up
/// `TOP_SHIFT` and the lower half up `BOTTOM_SHIFT` Vita pixels, so both lyric blocks fit the
/// 16:9 frame (`docs/technical.md#ending-lyrics`).
const OVERLAY_SCALE: f64 = 0.75;
const TOP_SHIFT: usize = 8;
const BOTTOM_SHIFT: usize = 182;

/// Title cards: start in ms and top-left corner. Each fades in over 5 s, holds, and fades out
/// over 5 s from 8 s after its start. Positions measured on `ed00.mp4`.
const CARD_TIMES: [(u32, usize, usize); 5] = [
    (47_000, 601, 336),
    (60_600, 592, 336),
    (74_200, 586, 336),
    (87_800, 590, 335),
    (101_400, 590, 336),
];
const CARD_FADE: f64 = 5_000.0;
const CARD_HOLD: f64 = 8_000.0;

/// The roll: the stacked sheets at x 80, moving up 349 px every 150 frames, its top at row 184
/// on frame 4930, as measured on `ed00.mp4`.
const ROLL_LEFT: usize = 80;
const ROLL_STEP: (f64, f64) = (349.0, 150.0);
const ROLL_ANCHOR: (f64, f64) = (4930.0, 184.0);
/// The roll fades out linearly over these ms, as measured on `ed00.mp4`.
const ROLL_FADE: (f64, f64) = (230_200.0, 234_200.0);

/// Everything a frame is drawn from, scaled and placed for the 960 × 544 frame.
pub struct Movie {
    /// Framed CGs as RGB, by name.
    cgs: HashMap<&'static str, Vec<u8>>,
    /// Lyric and border overlays, placed for the frame.
    overlays: HashMap<&'static str, Rgba>,
    roll: Rgba,
    cards: Vec<Rgba>,
}

impl Movie {
    /// Loads and frames every Steam image the movie needs. `steam_dir` is the Steam `CLANNAD`
    /// folder.
    ///
    /// # Errors
    ///
    /// When a g00 is missing or corrupt.
    pub fn new(steam_dir: &Path, credits: &Credits) -> Result<Self, Error> {
        let mut cgs = HashMap::from([(WHITE, vec![u8::MAX; WIDTH * HEIGHT * 3])]);
        for &(name, scale, x, y) in &FRAMING {
            cgs.insert(name, frame_cg(&load_g00(steam_dir, name)?, scale, x, y));
        }
        let mut overlays = HashMap::new();
        let names = LYRICS
            .iter()
            .filter_map(|(_, lyric, _)| *lyric)
            .chain([BORDER.0]);
        for name in names {
            if !overlays.contains_key(name) {
                overlays.insert(name, place_overlay(&load_g00(steam_dir, name)?));
            }
        }
        Ok(Self {
            cgs,
            overlays,
            roll: credits.roll.clone(),
            cards: credits.cards.clone(),
        })
    }

    /// Draws frame `index` as packed RGB24 into `rgb`, 960 × 544 × 3 bytes.
    pub fn draw(&self, index: usize, rgb: &mut [u8]) {
        let ms = frame_ms(index);
        self.draw_background(ms, rgb);
        for (card, &(start, x, y)) in self.cards.iter().zip(&CARD_TIMES) {
            let elapsed = ms - f64::from(start);
            let alpha = ramp(elapsed, CARD_FADE) - ramp(elapsed - CARD_HOLD, CARD_FADE);
            blend(rgb, card, x, as_i64(y), alpha);
        }
        self.draw_roll(rgb, index, ms);
        if (f64::from(BORDER.1)..f64::from(BORDER.2)).contains(&ms) {
            blend(rgb, &self.overlays[BORDER.0], 0, 0, 1.0);
        }
        if let Some((lyric, alpha)) = lyric_at(ms) {
            blend(rgb, &self.overlays[lyric], 0, 0, alpha);
        }
    }

    /// The CG layer: the scheduled CG crossfading in over the one before it.
    fn draw_background(&self, ms: f64, rgb: &mut [u8]) {
        let current = SCHEDULE
            .iter()
            .rposition(|&(start, _, _)| ms >= f64::from(start))
            .unwrap_or(0);
        let (start, name, fade) = SCHEDULE[current];
        let previous = current
            .checked_sub(1)
            .map_or(OPENING_CG, |index| SCHEDULE[index].1);
        let progress = fixed(ramp(ms - f64::from(start), f64::from(fade)), FULL);
        let (from, to) = (&self.cgs[previous], &self.cgs[name]);
        for ((target, &from), &to) in rgb.iter_mut().zip(from).zip(to) {
            let mixed = u32::from(from) * (FULL - progress) + u32::from(to) * progress;
            *target = narrow((mixed + FULL / 2) / FULL);
        }
    }

    fn draw_roll(&self, rgb: &mut [u8], index: usize, ms: f64) {
        let alpha = 1.0 - ramp(ms - ROLL_FADE.0, ROLL_FADE.1 - ROLL_FADE.0);
        let (step, frames) = ROLL_STEP;
        let (anchor_frame, anchor_top) = ROLL_ANCHOR;
        let top = (anchor_top - (to_f64(index) - anchor_frame) * step / frames)
            .round()
            .to_i64()
            .unwrap_or(i64::MAX);
        if top < as_i64(HEIGHT) {
            blend(rgb, &self.roll, ROLL_LEFT, top, alpha);
        }
    }
}

/// Fixed-point one for crossfades.
const FULL: u32 = 1 << 16;
/// Fixed-point one for layer opacity: an 8-bit alpha times an 8-bit layer opacity.
const OPAQUE: u32 = 255 * 255;

/// `fraction` of `one`, rounded, for a fraction between 0 and 1.
fn fixed(fraction: f64, one: u32) -> u32 {
    (fraction * f64::from(one))
        .round()
        .clamp(0.0, f64::from(one))
        .to_u32()
        .unwrap_or(0)
}

fn narrow(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

/// The ms at which frame `index` starts.
fn frame_ms(index: usize) -> f64 {
    let (num, den) = FRAME_DURATION;
    to_f64(index) * f64::from(num) * 1000.0 / f64::from(den)
}

/// 0 before `elapsed` reaches 0, 1 after it reaches `length`, linear between.
fn ramp(elapsed: f64, length: f64) -> f64 {
    if length <= 0.0 {
        return if elapsed >= 0.0 { 1.0 } else { 0.0 };
    }
    (elapsed / length).clamp(0.0, 1.0)
}

/// The lyric on screen at `ms` and its opacity.
fn lyric_at(ms: f64) -> Option<(&'static str, f64)> {
    let current = LYRICS
        .iter()
        .rposition(|&(start, _, _)| ms >= f64::from(start))?;
    let (start, lyric, fade) = LYRICS[current];
    let elapsed = ms - f64::from(start);
    if let Some(lyric) = lyric {
        return Some((lyric, ramp(elapsed, f64::from(fade))));
    }
    let shown = LYRICS[..current]
        .iter()
        .rev()
        .find_map(|(_, lyric, _)| *lyric)?;
    let alpha = 1.0 - ramp(elapsed, f64::from(fade));
    (alpha > 0.0).then_some((shown, alpha))
}

fn load_g00(steam_dir: &Path, name: &'static str) -> Result<Rgba, Error> {
    let path = steam_dir.join("g00").join(format!("{name}.g00"));
    let bytes = std::fs::read(&path).map_err(|source| Error::Io { path, source })?;
    let image = g00::G00::decode(&bytes).map_err(|source| Error::G00 { name, source })?;
    Ok(Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.rgba,
    ))
}

/// Scales a CG by `scale` and crops the frame at (`x`, `y`) out of it, over white.
fn frame_cg(cg: &Rgba, scale: f64, x: f64, y: f64) -> Vec<u8> {
    let scaled = images::downscale(
        cg,
        scaled_len(cg.width, scale),
        scaled_len(cg.height, scale),
    );
    let left = x.round().to_i64().unwrap_or(0);
    let top = y.round().to_i64().unwrap_or(0);
    let mut rgb = vec![u8::MAX; WIDTH * HEIGHT * 3];
    for (row, line) in rgb
        .as_chunks_mut::<{ WIDTH * 3 }>()
        .0
        .iter_mut()
        .enumerate()
    {
        let Some(source_row) = usize::try_from(top + as_i64(row))
            .ok()
            .filter(|&source_row| source_row < scaled.height)
        else {
            continue;
        };
        for (column, pixel) in line.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let Some(source_column) = usize::try_from(left + as_i64(column))
                .ok()
                .filter(|&source_column| source_column < scaled.width)
            else {
                continue;
            };
            let source = scaled.pixels[source_row * scaled.width + source_column];
            pixel.copy_from_slice(&source[..3]);
        }
    }
    rgb
}

/// Scales a 1280 × 960 overlay by 0.75 and moves its two halves into the 960 × 544 frame.
/// Where the halves overlap, the more opaque pixel wins. The lower half ends a few rows short of
/// the frame's bottom, so its last row is repeated down to the edge.
fn place_overlay(overlay: &Rgba) -> Rgba {
    let scaled = images::downscale(
        overlay,
        scaled_len(overlay.width, OVERLAY_SCALE),
        scaled_len(overlay.height, OVERLAY_SCALE),
    );
    let half = scaled.height / 2;
    let mut placed = Rgba::new(WIDTH, HEIGHT);
    let mut lay = |source_row: usize, target_row: usize| {
        for column in 0..WIDTH.min(scaled.width) {
            let source = scaled.pixels[source_row * scaled.width + column];
            let target = &mut placed.pixels[target_row * WIDTH + column];
            if source[3] > target[3] {
                *target = source;
            }
        }
    };
    for source_row in TOP_SHIFT..half {
        lay(source_row, source_row - TOP_SHIFT);
    }
    let lower_top = half - BOTTOM_SHIFT;
    let mut last = lower_top;
    for source_row in half..scaled.height {
        let target_row = source_row - BOTTOM_SHIFT;
        if target_row < HEIGHT {
            lay(source_row, target_row);
            last = target_row;
        }
    }
    for target_row in last + 1..HEIGHT {
        for column in 0..WIDTH {
            let source = placed.pixels[last * WIDTH + column];
            let target = &mut placed.pixels[target_row * WIDTH + column];
            if source[3] > target[3] {
                *target = source;
            }
        }
    }
    placed
}

/// Lays straight-alpha `layer` over the RGB24 `frame` with its top-left corner at (`x`, `y`) and
/// its opacity scaled by `alpha`, clipped to the frame.
fn blend(frame: &mut [u8], layer: &Rgba, x: usize, y: i64, alpha: f64) {
    let layer_opacity = fixed(alpha, 255);
    if layer_opacity == 0 {
        return;
    }
    let columns = layer.width.min(WIDTH.saturating_sub(x));
    for row in 0..layer.height {
        let Some(target_row) = usize::try_from(y + as_i64(row))
            .ok()
            .filter(|&target_row| target_row < HEIGHT)
        else {
            continue;
        };
        let source = &layer.pixels[row * layer.width..row * layer.width + columns];
        let start = (target_row * WIDTH + x) * 3;
        let target = frame[start..start + columns * 3].as_chunks_mut::<3>().0;
        for (pixel, value) in target.iter_mut().zip(source) {
            let opacity = u32::from(value[3]) * layer_opacity;
            if opacity == 0 {
                continue;
            }
            for (channel, &colour) in pixel.iter_mut().zip(&value[..3]) {
                let mixed = u32::from(*channel) * (OPAQUE - opacity) + u32::from(colour) * opacity;
                *channel = narrow((mixed + OPAQUE / 2) / OPAQUE);
            }
        }
    }
}

fn scaled_len(len: usize, scale: f64) -> usize {
    (to_f64(len) * scale).round().to_usize().unwrap_or(0)
}

fn as_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{FRAMING, LYRICS, SCHEDULE, WHITE, frame_ms, lyric_at};

    #[test]
    fn every_scheduled_cg_has_a_framing() {
        for (_, name, _) in SCHEDULE {
            assert!(
                name == WHITE || FRAMING.iter().any(|row| row.0 == name),
                "{name}"
            );
        }
    }

    #[test]
    fn the_last_frame_starts_before_the_music_ends() {
        assert!(frame_ms(super::FRAME_COUNT - 1) < 282_000.0);
    }

    #[test]
    fn lyrics_fade_in_from_hidden_and_switch_at_once() {
        assert_eq!(lyric_at(38_000.0), None);
        assert_eq!(lyric_at(38_740.0), Some(("ED2_JA1", 0.5)));
        assert_eq!(lyric_at(46_380.0), Some(("ED2_JA2", 1.0)));
        assert_eq!(lyric_at(98_370.0), Some(("ED2_JA7", 0.5)));
        assert_eq!(lyric_at(99_200.0), None);
        assert!(
            LYRICS
                .iter()
                .all(|(_, lyric, fade)| lyric.is_some() || *fade > 0)
        );
    }
}
