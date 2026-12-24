//! Text drawn with the bundled OFL fonts: layout, fitting and effects.
//!
//! A text block is laid out in a box: explicit line breaks, optional word wrap, and a uniform
//! shrink until the block fits. Each style of the block gets a coverage mask, and the effects
//! are built from the masks: every shadow first, then every outline, then every fill.
//!
//! Button icons travel through layout as private-use characters, one per icon, so wrapping and
//! measuring treat them like letters. An ink icon joins its style's mask and so takes the
//! style's colour and effects. An art icon is drawn last, as it is.

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, point};
use num_traits::ToPrimitive;
use translation::{listed, shorten};

use crate::icon::{Icon, Kind};
use crate::raster::{Rgba, downscale};
use crate::spec::{Align, Effect, ICON_PREFIX, Style, TextOptions, markup};

/// The smallest shrink a block may get before it counts as not fitting. Below it, a label stands
/// out from those around it.
const MIN_SHRINK: f32 = 0.6;
/// The smallest size a block may shrink to, in pixels per em. The smallest text the shipped English
/// has is 13.8 px, the Dangopedia page's button hints. Letters much smaller than that are hard to
/// read on the Vita's 5-inch screen.
const MIN_SIZE: f32 = 13.5;
const SHRINK_STEP: f32 = 0.98;
/// Icon `n` stands in the text as this character plus `n`, in Unicode's private use area.
const FIRST_ICON: u32 = 0xE000;
const LAST_PRIVATE_USE: u32 = 0xF8FF;

/// A bundled font.
#[must_use]
pub fn face(name: &str) -> Option<FontRef<'static>> {
    let bytes: &'static [u8] = match name {
        "mplus-light" => include_bytes!("../fonts/MPLUS1p-Light.ttf"),
        "mplus" => include_bytes!("../fonts/MPLUS1p-Regular.ttf"),
        "mplus-medium" => include_bytes!("../fonts/MPLUS1p-Medium.ttf"),
        "mplus-bold" => include_bytes!("../fonts/MPLUS1p-Bold.ttf"),
        "crimson" => include_bytes!("../fonts/CrimsonPro-Regular.ttf"),
        "crimson-semibold" => include_bytes!("../fonts/CrimsonPro-SemiBold.ttf"),
        "crimson-bold" => include_bytes!("../fonts/CrimsonPro-Bold.ttf"),
        "caveat" => include_bytes!("../fonts/Caveat-Medium.ttf"),
        _ => return None,
    };
    FontRef::try_from_slice(bytes).ok()
}

/// Premultiplied RGBA in `0.0..=1.0`, the size of a text box plus a margin for effects.
#[derive(Debug, Clone)]
pub struct Layer {
    /// Canvas position of the layer's top-left pixel.
    pub left: i64,
    pub top: i64,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 4]>,
}

/// Why a block can't be drawn. The messages follow the quoted text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TextError {
    #[error("is in an unknown font.")]
    UnknownFont,
    #[error("has {}.", .0.join(", and "))]
    Undrawable(Vec<String>),
    #[error(
        "is {width} px wide at the smallest size that is easy to read. The space is {room} px. {}",
        shorten(*letters, *width, *room)
    )]
    TooWide {
        /// The letters of the widest line.
        letters: usize,
        width: usize,
        room: usize,
    },
    #[error(
        "takes {lines} lines at the smallest size that is easy to read. The space is {room} \
         lines. {}",
        shorten(*letters, *lines, *room)
    )]
    TooTall {
        letters: usize,
        lines: usize,
        room: usize,
    },
}

/// What a laid-out character draws.
#[derive(Debug, Clone, Copy)]
enum Mark {
    Glyph(GlyphId),
    /// Icon `index`, resampled to `width × height`.
    Icon {
        index: usize,
        width: usize,
        height: usize,
    },
}

struct Placed {
    style: usize,
    mark: Mark,
    x: f32,
    baseline: f32,
    scale: PxScale,
}

/// Lays out and draws `text` in the box `(x, y, width, height)` of a canvas.
///
/// `styles[0]` is the block's base style. `{name}` in the text switches to the style called
/// `name`, and `{}` back to the base. `{@name}` draws the icon called `name`, at the size of
/// the style around it. `\n` breaks the line.
///
/// # Errors
///
/// Fails when a font, glyph, style or icon is missing, or the text doesn't fit at the smallest size
/// it may shrink to.
pub fn draw(
    text: &str,
    styles: &[&Style],
    icons: &[Icon],
    options: TextOptions,
    rect: (i64, i64, usize, usize),
) -> Result<Layer, TextError> {
    let fonts: Vec<FontRef<'static>> = styles
        .iter()
        .map(|style| face(style.font).ok_or(TextError::UnknownFont))
        .collect::<Result<_, _>>()?;
    let paragraphs = parse(text, styles, icons);
    let lacking = lacking(text, &paragraphs, &fonts, styles, icons);
    if !lacking.is_empty() {
        return Err(TextError::Undrawable(lacking));
    }
    let (box_x, box_y, box_width, box_height) = rect;
    let width = to_f32(box_width);
    let height = to_f32(box_height);

    let min_shrink = MIN_SHRINK.max(MIN_SIZE / styles[0].size).min(1.0);
    let mut shrink = 1.0_f32;
    loop {
        let lines = if options.wrap {
            wrap(&paragraphs, &fonts, styles, icons, shrink, width)
        } else {
            paragraphs.clone()
        };
        let base = styles[0];
        let pitch = base.size * shrink * base.line;
        let widths: Vec<f32> = lines
            .iter()
            .map(|line| measure(line, &fonts, styles, icons, shrink))
            .collect();
        let block_height = pitch * to_f32(lines.len());
        let widest = widths.iter().copied().fold(0.0, f32::max);
        let max_height = pitch.mul_add(0.25, height);
        if widest <= width && block_height <= max_height {
            let placed = place(
                &lines,
                &fonts,
                styles,
                icons,
                shrink,
                options,
                (width, height),
            );
            return Ok(rasterise(
                &placed,
                &fonts,
                styles,
                icons,
                (box_x, box_y, box_width, box_height),
            ));
        }
        if shrink * SHRINK_STEP < min_shrink {
            let shown = |line: &[(usize, String)]| -> usize {
                line.iter().map(|(_, run)| run.chars().count()).sum()
            };
            let widest_line = lines.iter().zip(&widths).max_by(|a, b| a.1.total_cmp(b.1));
            return Err(if widest > width {
                TextError::TooWide {
                    letters: widest_line.map_or(0, |(line, _)| shown(line)),
                    width: to_usize(widest.ceil()),
                    room: box_width,
                }
            } else {
                TextError::TooTall {
                    letters: lines.iter().map(|line| shown(line)).sum(),
                    lines: lines.len(),
                    room: to_usize(max_height / pitch),
                }
            });
        }
        shrink *= SHRINK_STEP;
    }
}

/// Lines of `(style index, text)` runs.
type Lines = Vec<Vec<(usize, String)>>;

/// What `text`, laid out in `paragraphs`, names or shows that can't be drawn: styles, icons and
/// letters.
fn lacking(
    text: &str,
    paragraphs: &Lines,
    fonts: &[FontRef<'static>],
    styles: &[&Style],
    icons: &[Icon],
) -> Vec<String> {
    let is_icon = |name: &str| icons.iter().any(|icon| icon.name == name);
    let is_style = |name: &str| styles.iter().any(|style| style.name == name);
    let names = markup(text)
        .filter(|name| {
            !name
                .strip_prefix(ICON_PREFIX)
                .map_or_else(|| is_style(name), is_icon)
        })
        .map(|name| format!("{{{name}}}, which is no style or icon"));
    let undrawn = paragraphs.iter().flatten().flat_map(|(style, run)| {
        run.chars().filter(|&ch| {
            let has_glyph = ch.is_whitespace() || fonts[*style].glyph_id(ch).0 != 0;
            !has_glyph && icon_of(ch).is_none_or(|index| index >= icons.len())
        })
    });
    let letters = listed(undrawn).map(|letters| format!("{letters}, which the image fonts lack"));
    names.chain(letters).collect()
}

/// Splits `text` into lines and styles. A style or icon that doesn't exist is left out.
fn parse(text: &str, styles: &[&Style], icons: &[Icon]) -> Lines {
    let mut lines: Lines = vec![Vec::new()];
    let mut current = 0;
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("\\n") {
            lines.push(Vec::new());
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix('{')
            && let Some((name, tail)) = after.split_once('}')
        {
            if let Some(icon) = name.strip_prefix(ICON_PREFIX) {
                let mark = icons
                    .iter()
                    .position(|candidate| candidate.name == icon)
                    .and_then(|index| u32::try_from(index).ok())
                    .and_then(|index| char::from_u32(FIRST_ICON + index));
                if let Some(mark) = mark {
                    push(&mut lines, current, &mark.to_string());
                }
                rest = tail;
                continue;
            }
            current = if name.is_empty() {
                0
            } else {
                styles
                    .iter()
                    .position(|style| style.name == name)
                    .unwrap_or(0)
            };
            rest = tail;
            continue;
        }
        let end = rest
            .char_indices()
            .skip(1)
            .find(|&(index, ch)| ch == '{' || rest[index..].starts_with("\\n"))
            .map_or(rest.len(), |(index, _)| index);
        push(&mut lines, current, &rest[..end]);
        rest = &rest[end..];
    }
    lines
}

/// Appends `text` in `style` to the last line.
fn push(lines: &mut Lines, style: usize, text: &str) {
    let line = lines.last_mut().unwrap_or_else(|| unreachable!());
    match line.last_mut() {
        Some((current, run)) if *current == style => run.push_str(text),
        _ => line.push((style, text.to_owned())),
    }
}

/// The icon a private-use character stands for.
fn icon_of(ch: char) -> Option<usize> {
    let code = u32::from(ch);
    if !(FIRST_ICON..=LAST_PRIVATE_USE).contains(&code) {
        return None;
    }
    usize::try_from(code - FIRST_ICON).ok()
}

/// An icon's size at a style's size: it scales by the style's size over its own.
fn icon_size(icon: &Icon, style: &Style, shrink: f32) -> (usize, usize) {
    let factor = style.size * shrink / icon.size;
    let scaled = |len: usize| to_usize((to_f32(len) * factor).round()).max(1);
    (scaled(icon.image.width), scaled(icon.image.height))
}

fn scale_of(font: &FontRef<'static>, style: &Style, shrink: f32) -> PxScale {
    let units_per_em = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(style.size * shrink * font.height_unscaled() / units_per_em)
}

/// Advances of a line's characters, with kerning and tracking.
fn advances(
    line: &[(usize, String)],
    fonts: &[FontRef<'static>],
    styles: &[&Style],
    icons: &[Icon],
    shrink: f32,
) -> Vec<(usize, Mark, f32, f32)> {
    let mut out = Vec::new();
    let mut pen = 0.0;
    let mut previous: Option<(usize, GlyphId)> = None;
    for (style, text) in line {
        let font = &fonts[*style];
        let scaled = font.as_scaled(scale_of(font, styles[*style], shrink));
        for ch in text.chars() {
            if let Some(index) = icon_of(ch) {
                let (width, height) = icon_size(&icons[index], styles[*style], shrink);
                let mark = Mark::Icon {
                    index,
                    width,
                    height,
                };
                out.push((*style, mark, pen, to_f32(width)));
                pen += styles[*style].tracking.mul_add(shrink, to_f32(width));
                previous = None;
                continue;
            }
            let id = font.glyph_id(ch);
            if let Some((previous_style, previous_id)) = previous
                && previous_style == *style
            {
                pen += scaled.kern(previous_id, id);
            }
            out.push((*style, Mark::Glyph(id), pen, scaled.h_advance(id)));
            pen += styles[*style]
                .tracking
                .mul_add(shrink, scaled.h_advance(id));
            previous = Some((*style, id));
        }
    }
    out
}

fn measure(
    line: &[(usize, String)],
    fonts: &[FontRef<'static>],
    styles: &[&Style],
    icons: &[Icon],
    shrink: f32,
) -> f32 {
    let glyphs = advances(line, fonts, styles, icons, shrink);
    glyphs.last().map_or(0.0, |&(_, _, x, advance)| x + advance)
}

fn wrap(
    paragraphs: &Lines,
    fonts: &[FontRef<'static>],
    styles: &[&Style],
    icons: &[Icon],
    shrink: f32,
    width: f32,
) -> Lines {
    let mut lines = Vec::new();
    for paragraph in paragraphs {
        // Words keep their style runs; a word ends after a space, unless the space follows an
        // icon, which stays with the word it names, as in "○ button".
        let mut words: Vec<Vec<(usize, String)>> = vec![Vec::new()];
        for (style, text) in paragraph {
            for piece in text.split_inclusive(' ') {
                let word = words.last_mut().unwrap_or_else(|| unreachable!());
                word.push((*style, piece.to_owned()));
                let after_icon = piece.trim_end().chars().last().and_then(icon_of).is_some();
                if piece.ends_with(' ') && !after_icon {
                    words.push(Vec::new());
                }
            }
        }
        let mut line: Vec<(usize, String)> = Vec::new();
        for word in words.into_iter().filter(|word| !word.is_empty()) {
            let mut candidate = line.clone();
            candidate.extend(word.iter().cloned());
            if !line.is_empty()
                && measure(&trimmed(&candidate), fonts, styles, icons, shrink) > width
            {
                lines.push(trimmed(&line));
                line = word;
            } else {
                line = candidate;
            }
        }
        lines.push(trimmed(&line));
    }
    lines
}

fn trimmed(line: &[(usize, String)]) -> Vec<(usize, String)> {
    let mut line = line.to_vec();
    if let Some((_, last)) = line.last_mut() {
        let kept = last.trim_end().len();
        last.truncate(kept);
    }
    line
}

fn cap_height(font: &FontRef<'static>, scale: PxScale) -> f32 {
    font.outline_glyph(font.glyph_id('H').with_scale(scale))
        .map_or(scale.y * 0.7, |outline| {
            let bounds = outline.px_bounds();
            bounds.max.y - bounds.min.y
        })
}

fn place(
    lines: &Lines,
    fonts: &[FontRef<'static>],
    styles: &[&Style],
    icons: &[Icon],
    shrink: f32,
    options: TextOptions,
    (width, height): (f32, f32),
) -> Vec<Placed> {
    let base = styles[0];
    let pitch = base.size * shrink * base.line;
    let cap = cap_height(&fonts[0], scale_of(&fonts[0], base, shrink));
    let block = pitch * to_f32(lines.len());
    let top = if options.top {
        0.0
    } else {
        (height - block) / 2.0
    };
    let mut placed = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let baseline = pitch.mul_add(to_f32(index), top) + pitch / 2.0 + cap / 2.0;
        let marks = advances(line, fonts, styles, icons, shrink);
        let line_width = marks.last().map_or(0.0, |&(_, _, x, advance)| x + advance);
        let left = match options.align {
            Align::Left => 0.0,
            Align::Centre => (width - line_width) / 2.0,
            Align::Right => width - line_width,
        };
        for (style, mark, x, _) in marks {
            placed.push(Placed {
                style,
                mark,
                x: left + x,
                baseline,
                scale: scale_of(&fonts[style], styles[style], shrink),
            });
        }
    }
    placed
}

fn rasterise(
    placed: &[Placed],
    fonts: &[FontRef<'static>],
    styles: &[&Style],
    icons: &[Icon],
    (box_x, box_y, box_width, box_height): (i64, i64, usize, usize),
) -> Layer {
    let margin = styles
        .iter()
        .flat_map(|style| &style.effects)
        .map(Effect::reach)
        .fold(2.0_f32, f32::max);
    let margin_px = to_usize(margin.ceil()) + 2;
    let (width, height) = (box_width + 2 * margin_px, box_height + 2 * margin_px);
    let origin = to_f32(margin_px);
    let mut masks = vec![vec![0.0_f32; width * height]; styles.len()];
    let mut art: Vec<(Rgba, i64, i64)> = Vec::new();
    for glyph in placed {
        let font = &fonts[glyph.style];
        let id = match glyph.mark {
            Mark::Glyph(id) => id,
            Mark::Icon {
                index,
                width: icon_width,
                height: icon_height,
            } => {
                let icon = &icons[index];
                let sized = downscale(&icon.image, icon_width, icon_height);
                // Centred on the capitals, like the Japanese icons on their kana, on whole pixels
                // so its thin rules stay sharp.
                let middle = glyph.baseline - cap_height(font, glyph.scale) / 2.0;
                let left = to_i64((origin + glyph.x).round());
                let top = to_i64((origin + middle - to_f32(icon_height) / 2.0).round());
                match icon.kind {
                    Kind::Ink => stamp(&mut masks[glyph.style], width, height, &sized, left, top),
                    Kind::Art => art.push((sized, left, top)),
                }
                continue;
            }
        };
        let positioned = id.with_scale_and_position(
            glyph.scale,
            point(origin + glyph.x, origin + glyph.baseline),
        );
        let Some(outline) = font.outline_glyph(positioned) else {
            continue;
        };
        let bounds = outline.px_bounds();
        let mask = &mut masks[glyph.style];
        outline.draw(|x, y, coverage| {
            let px = to_i64(bounds.min.x) + i64::from(x);
            let py = to_i64(bounds.min.y) + i64::from(y);
            if let (Ok(px), Ok(py)) = (usize::try_from(px), usize::try_from(py))
                && px < width
                && py < height
            {
                let value = &mut mask[py * width + px];
                *value = (*value + coverage).min(1.0);
            }
        });
    }

    let mut layer = Layer {
        left: box_x - to_i64(origin),
        top: box_y - to_i64(origin),
        width,
        height,
        pixels: vec![[0.0; 4]; width * height],
    };
    for pass in 0..3 {
        for (mask, style) in masks.iter().zip(styles) {
            for effect in &style.effects {
                let coverage = match (pass, effect) {
                    (0, Effect::Shadow { dx, dy, blur, .. }) => {
                        blur_mask(&shift(mask, width, height, *dx, *dy), width, height, *blur)
                    }
                    (1, Effect::Outline { radius, blur, .. }) => {
                        blur_mask(&dilate(mask, width, height, *radius), width, height, *blur)
                    }
                    _ => continue,
                };
                paint(&mut layer.pixels, &coverage, effect.colour());
            }
            if pass == 2 {
                paint(&mut layer.pixels, mask, style.colour);
            }
        }
    }
    for (sprite, left, top) in &art {
        for (index, &[red, green, blue, alpha]) in sprite.pixels.iter().enumerate() {
            let x = usize::try_from(left + to_i64_usize(index % sprite.width));
            let y = usize::try_from(top + to_i64_usize(index / sprite.width));
            if let (Ok(x), Ok(y)) = (x, y)
                && x < width
                && y < height
            {
                let coverage = [f32::from(alpha) / 255.0];
                paint(
                    std::slice::from_mut(&mut layer.pixels[y * width + x]),
                    &coverage,
                    [red, green, blue, 255],
                );
            }
        }
    }
    layer
}

/// Adds an ink icon's alpha to a style's mask, its top-left corner at `(left, top)`.
fn stamp(mask: &mut [f32], width: usize, height: usize, icon: &Rgba, left: i64, top: i64) {
    for (index, pixel) in icon.pixels.iter().enumerate() {
        let x = usize::try_from(left + to_i64_usize(index % icon.width));
        let y = usize::try_from(top + to_i64_usize(index / icon.width));
        if let (Ok(x), Ok(y)) = (x, y)
            && x < width
            && y < height
        {
            let value = &mut mask[y * width + x];
            *value = (*value + f32::from(pixel[3]) / 255.0).min(1.0);
        }
    }
}

fn paint(pixels: &mut [[f32; 4]], coverage: &[f32], colour: [u8; 4]) {
    let alpha = f32::from(colour[3]) / 255.0;
    for (pixel, &value) in pixels.iter_mut().zip(coverage) {
        let a = (value * alpha).clamp(0.0, 1.0);
        if a <= 0.0 {
            continue;
        }
        for channel in 0..3 {
            pixel[channel] =
                (f32::from(colour[channel]) / 255.0).mul_add(a, pixel[channel] * (1.0 - a));
        }
        pixel[3] = pixel[3].mul_add(1.0 - a, a);
    }
}

/// `mask` moved by a fractional offset, with bilinear sampling.
fn shift(mask: &[f32], width: usize, height: usize, dx: f32, dy: f32) -> Vec<f32> {
    let mut out = vec![0.0; mask.len()];
    for y in 0..height {
        for x in 0..width {
            out[y * width + x] = sample(mask, width, height, to_f32(x) - dx, to_f32(y) - dy);
        }
    }
    out
}

/// Bilinear sample of a mask; outside reads as 0.
pub fn sample(mask: &[f32], width: usize, height: usize, x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let at = |cx: f32, cy: f32| {
        let (cx, cy) = (to_i64(cx), to_i64(cy));
        match (usize::try_from(cx), usize::try_from(cy)) {
            (Ok(cx), Ok(cy)) if cx < width && cy < height => mask[cy * width + cx],
            _ => 0.0,
        }
    };
    let top = at(fx, fy).mul_add(1.0 - tx, at(fx + 1.0, fy) * tx);
    let bottom = at(fx, fy + 1.0).mul_add(1.0 - tx, at(fx + 1.0, fy + 1.0) * tx);
    top.mul_add(1.0 - ty, bottom * ty)
}

/// The mask grown by `radius` pixels with a soft edge.
fn dilate(mask: &[f32], width: usize, height: usize, radius: f32) -> Vec<f32> {
    let reach = to_i64(radius.ceil()) + 1;
    let mut offsets = Vec::new();
    for oy in -reach..=reach {
        for ox in -reach..=reach {
            let distance = to_f32_i(ox).hypot(to_f32_i(oy));
            let weight = (radius + 0.5 - distance).clamp(0.0, 1.0);
            if weight > 0.0 {
                offsets.push((ox, oy, weight));
            }
        }
    }
    let mut out = vec![0.0_f32; mask.len()];
    for y in 0..height {
        for x in 0..width {
            let value = mask[y * width + x];
            if value <= 0.0 {
                continue;
            }
            for &(ox, oy, weight) in &offsets {
                let (Ok(tx), Ok(ty)) = (
                    usize::try_from(to_i64_usize(x) + ox),
                    usize::try_from(to_i64_usize(y) + oy),
                ) else {
                    continue;
                };
                if tx < width && ty < height {
                    let target = &mut out[ty * width + tx];
                    *target = target.max(value * weight);
                }
            }
        }
    }
    out
}

/// Separable Gaussian blur. `sigma` 0 returns the mask unchanged.
#[must_use]
pub fn blur_mask(mask: &[f32], width: usize, height: usize, sigma: f32) -> Vec<f32> {
    let horizontal = blur_axis(mask, width, height, sigma, true);
    blur_axis(&horizontal, width, height, sigma, false)
}

/// Gaussian blur along one axis, with zero outside the mask.
pub fn blur_axis(mask: &[f32], width: usize, height: usize, sigma: f32, across: bool) -> Vec<f32> {
    if sigma <= 0.0 {
        return mask.to_vec();
    }
    let reach = to_usize((sigma * 3.0).ceil());
    let kernel: Vec<f32> = (0..=2 * reach)
        .map(|index| {
            let distance = to_f32(index) - to_f32(reach);
            (-(distance * distance) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let total: f32 = kernel.iter().sum();
    let mut out = vec![0.0; mask.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (index, weight) in kernel.iter().enumerate() {
                let (sx, sy) = if across {
                    ((x + index).checked_sub(reach), Some(y))
                } else {
                    (Some(x), (y + index).checked_sub(reach))
                };
                if let (Some(sx), Some(sy)) = (sx, sy)
                    && sx < width
                    && sy < height
                {
                    sum += mask[sy * width + sx] * weight;
                }
            }
            out[y * width + x] = sum / total;
        }
    }
    out
}

/// Draws `layer` over `canvas`, turned by `degrees` around the centre of `rect`.
pub fn composite(canvas: &mut Rgba, layer: &Layer, degrees: f32, rect: (i64, i64, usize, usize)) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let centre_x = to_f32_i(rect.0) + to_f32(rect.2) / 2.0;
    let centre_y = to_f32_i(rect.1) + to_f32(rect.3) / 2.0;
    let planes: [Vec<f32>; 4] =
        std::array::from_fn(|channel| layer.pixels.iter().map(|pixel| pixel[channel]).collect());
    for y in 0..canvas.height {
        for x in 0..canvas.width {
            // Inverse rotation maps the canvas pixel centre into the unrotated layer.
            let (rx, ry) = (to_f32(x) + 0.5 - centre_x, to_f32(y) + 0.5 - centre_y);
            let lx = rx.mul_add(cos, ry * sin) + centre_x - to_f32_i(layer.left) - 0.5;
            let ly = (-rx).mul_add(sin, ry * cos) + centre_y - to_f32_i(layer.top) - 0.5;
            if lx < -1.0 || ly < -1.0 || lx > to_f32(layer.width) || ly > to_f32(layer.height) {
                continue;
            }
            let alpha = sample(&planes[3], layer.width, layer.height, lx, ly);
            if alpha <= 0.0 {
                continue;
            }
            let colour: [f32; 3] = std::array::from_fn(|channel| {
                sample(&planes[channel], layer.width, layer.height, lx, ly)
            });
            over(&mut canvas.pixels[y * canvas.width + x], colour, alpha);
        }
    }
}

/// Premultiplied `colour` with `alpha` over a straight-alpha pixel.
pub fn over(pixel: &mut [u8; 4], colour: [f32; 3], alpha: f32) {
    let alpha = alpha.clamp(0.0, 1.0);
    let below = f32::from(pixel[3]) / 255.0;
    let out_alpha = below.mul_add(1.0 - alpha, alpha);
    if out_alpha <= 0.0 {
        return;
    }
    for channel in 0..3 {
        let premultiplied =
            (f32::from(pixel[channel]) / 255.0 * below).mul_add(1.0 - alpha, colour[channel]);
        pixel[channel] = unit_to_u8(premultiplied / out_alpha);
    }
    pixel[3] = unit_to_u8(out_alpha);
}

impl Effect {
    /// How far the effect reaches past the glyphs, in pixels.
    const fn reach(&self) -> f32 {
        match *self {
            Self::Shadow { dx, dy, blur, .. } => blur.mul_add(3.0, dx.abs().max(dy.abs())),
            Self::Outline { radius, blur, .. } => blur.mul_add(3.0, radius),
        }
    }

    const fn colour(&self) -> [u8; 4] {
        match *self {
            Self::Shadow { colour, .. } | Self::Outline { colour, .. } => colour,
        }
    }
}

pub fn unit_to_u8(value: f32) -> u8 {
    value
        .mul_add(255.0, 0.5)
        .clamp(0.0, 255.0)
        .to_u8()
        .unwrap_or(0)
}

#[must_use]
pub fn to_f32(value: usize) -> f32 {
    value.to_f32().unwrap_or(f32::NAN)
}

pub fn to_f32_i(value: i64) -> f32 {
    value.to_f32().unwrap_or(f32::NAN)
}

#[must_use]
pub fn to_i64(value: f32) -> i64 {
    value.floor().to_i64().unwrap_or(0)
}

#[must_use]
pub fn to_usize(value: f32) -> usize {
    value.max(0.0).to_usize().unwrap_or(usize::MAX)
}

fn to_i64_usize(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::styles;

    /// A solid 20×20 ink icon drawn for 20 px text.
    fn square() -> Icon {
        let mut image = Rgba::new(20, 20);
        image.pixels.fill([255, 255, 255, 255]);
        Icon {
            name: "□",
            size: 20.0,
            kind: Kind::Ink,
            image,
        }
    }

    fn style(name: &str) -> Style {
        styles()
            .unwrap()
            .into_iter()
            .find(|style| style.name == name)
            .unwrap()
    }

    const OPTIONS: TextOptions = TextOptions {
        align: Align::Left,
        wrap: true,
        top: true,
        rotate: 0.0,
    };

    #[test]
    fn an_ink_icon_takes_the_text_size_and_colour() {
        let body = style("man-key-blue");
        let icons = [square()];
        let layer = draw("{@□}", &[&body], &icons, OPTIONS, (0, 0, 200, 40)).unwrap();
        let blue = body.colour.map(|channel| f32::from(channel) / 255.0);
        let solid: Vec<(usize, usize)> = layer
            .pixels
            .iter()
            .enumerate()
            .filter(|(_, pixel)| {
                pixel[3] > 0.99
                    && (0..3).all(|channel| (pixel[channel] - blue[channel]).abs() < 0.01)
            })
            .map(|(index, _)| (index % layer.width, index / layer.width))
            .collect();
        // The icon is drawn for 20 px text and the style is 18 px, so it is 18 px square.
        assert_eq!(solid.len(), 18 * 18);
        let (left, top) = solid[0];
        assert_eq!(solid.last(), Some(&(left + 17, top + 17)));
    }

    #[test]
    fn an_icon_stays_on_the_line_of_the_word_it_names() {
        let body = style("man-body");
        let fonts = [face(body.font).unwrap()];
        let icons = [square()];
        let paragraphs = parse("press the {@□} button", &[&body], &icons);
        let width = measure(
            &parse("press the", &[&body], &icons)[0],
            &fonts,
            &[&body],
            &icons,
            1.0,
        ) + 30.0;
        let lines = wrap(&paragraphs, &fonts, &[&body], &icons, 1.0, width);
        let texts: Vec<String> = lines
            .iter()
            .map(|line| line.iter().map(|(_, text)| text.as_str()).collect())
            .collect();
        assert_eq!(texts, ["press the", "\u{e000} button"]);
    }

    #[test]
    fn everything_a_text_cannot_show_is_told_at_once() {
        let body = style("man-body");
        let text = "{@△} {man-emm}botón ő, Ж, ő";
        let error = draw(text, &[&body], &[square()], OPTIONS, (0, 0, 200, 40)).err();
        assert_eq!(
            error.map(|error| error.to_string()).as_deref(),
            Some(
                "has {@△}, which is no style or icon, and {man-emm}, which is no style or icon, \
                 and 'ő', 'Ж', which the image fonts lack."
            )
        );
    }

    #[test]
    fn a_text_shrinks_only_while_it_is_easy_to_read() {
        let error = |name: &str, text: &str, options| {
            let error = draw(text, &[&style(name)], &[], options, (0, 0, 200, 40)).err();
            error.map(|error| error.to_string())
        };
        let one_line = TextOptions {
            wrap: false,
            ..OPTIONS
        };
        assert_eq!(style("man-body").size, 17.0);
        assert_eq!(error("man-body", &"m".repeat(18), one_line), None);
        assert_eq!(
            error("man-body", &"m".repeat(19), one_line).as_deref(),
            Some(
                "is 209 px wide at the smallest size that is easy to read. The space is 200 px. \
                 Shorten it by about 1 letter."
            )
        );
        assert_eq!(
            error("man-body", &"word ".repeat(30), OPTIONS).as_deref(),
            Some(
                "takes 6 lines at the smallest size that is easy to read. The space is 2 lines. \
                 Shorten it by about 96 letters."
            )
        );
    }
}
