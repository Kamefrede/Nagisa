//! Clearing the Japanese text out of a rectangle, rebuilding the background under it.

use crate::raster::Rgba;
use crate::spec::{Erase, Rect};
use crate::text::{to_f32, unit_to_u8};

/// Premultiplied RGBA in `0.0..=1.0`.
type Premultiplied = [f32; 4];

/// Clears `rect` of `canvas` with `method`. `rect` must lie inside the canvas.
pub fn erase(canvas: &mut Rgba, rect: Rect, method: Erase) {
    match method {
        Erase::Clear => fill(canvas, rect, [0; 4]),
        Erase::Fill(colour) => fill(canvas, rect, colour),
        Erase::Rows => {
            let membrane = lines(canvas, rect, true);
            store(canvas, rect, &membrane);
        }
        Erase::Columns => {
            let membrane = lines(canvas, rect, false);
            store(canvas, rect, &membrane);
        }
        Erase::Smooth => {
            let membrane = smooth(canvas, rect);
            store(canvas, rect, &membrane);
        }
        Erase::Ink(tolerance) => {
            let mask = ink_mask(canvas, rect, tolerance);
            inpaint(canvas, rect, &mask);
        }
        Erase::Column(x, y) => {
            for row in 0..rect.height {
                let colour = canvas.pixels[(y + row) * canvas.width + x];
                let start = (rect.y + row) * canvas.width + rect.x;
                // Pixels less opaque than the plate are its rounded edge or outside it.
                for pixel in &mut canvas.pixels[start..start + rect.width] {
                    if pixel[3] >= colour[3] {
                        *pixel = colour;
                    }
                }
            }
        }
        Erase::Copy(x, y) => {
            for row in 0..rect.height {
                for col in 0..rect.width {
                    canvas.pixels[(rect.y + row) * canvas.width + rect.x + col] =
                        canvas.pixels[(y + row) * canvas.width + x + col];
                }
            }
        }
    }
}

fn fill(canvas: &mut Rgba, rect: Rect, colour: [u8; 4]) {
    for row in rect.y..rect.y + rect.height {
        canvas.pixels[row * canvas.width + rect.x..row * canvas.width + rect.x + rect.width]
            .fill(colour);
    }
}

fn premultiply(pixel: [u8; 4]) -> Premultiplied {
    let alpha = f32::from(pixel[3]) / 255.0;
    [
        f32::from(pixel[0]) / 255.0 * alpha,
        f32::from(pixel[1]) / 255.0 * alpha,
        f32::from(pixel[2]) / 255.0 * alpha,
        alpha,
    ]
}

fn unpremultiply(value: Premultiplied) -> [u8; 4] {
    let alpha = value[3].clamp(0.0, 1.0);
    if alpha <= 1e-4 {
        return [0; 4];
    }
    [
        unit_to_u8(value[0] / alpha),
        unit_to_u8(value[1] / alpha),
        unit_to_u8(value[2] / alpha),
        unit_to_u8(alpha),
    ]
}

/// The pixel at `(x, y)` when it lies in the canvas.
fn outside(canvas: &Rgba, x: Option<usize>, y: Option<usize>) -> Option<Premultiplied> {
    let (x, y) = (x?, y?);
    (x < canvas.width && y < canvas.height)
        .then(|| premultiply(canvas.pixels[y * canvas.width + x]))
}

fn lerp(a: Premultiplied, b: Premultiplied, t: f32) -> Premultiplied {
    std::array::from_fn(|channel| (b[channel] - a[channel]).mul_add(t, a[channel]))
}

/// Blends across each row (or column) between the pixels just outside the rectangle.
fn lines(canvas: &Rgba, rect: Rect, rows: bool) -> Vec<Premultiplied> {
    let mut out = vec![[0.0; 4]; rect.width * rect.height];
    let (count, length) = if rows {
        (rect.height, rect.width)
    } else {
        (rect.width, rect.height)
    };
    for line in 0..count {
        let (before, after) = if rows {
            let y = Some(rect.y + line);
            (
                outside(canvas, rect.x.checked_sub(1), y),
                outside(canvas, Some(rect.x + rect.width), y),
            )
        } else {
            let x = Some(rect.x + line);
            (
                outside(canvas, x, rect.y.checked_sub(1)),
                outside(canvas, x, Some(rect.y + rect.height)),
            )
        };
        let (start, end) = match (before, after) {
            (Some(start), Some(end)) => (start, end),
            (Some(only), None) | (None, Some(only)) => (only, only),
            (None, None) => ([0.0; 4], [0.0; 4]),
        };
        for step in 0..length {
            let t = (to_f32(step) + 1.0) / (to_f32(length) + 1.0);
            let index = if rows {
                line * rect.width + step
            } else {
                step * rect.width + line
            };
            out[index] = lerp(start, end, t);
        }
    }
    out
}

/// Solves Laplace's equation inside the rectangle with the surrounding pixels as the boundary,
/// by successive over-relaxation from the average of the row and column blends.
fn smooth(canvas: &Rgba, rect: Rect) -> Vec<Premultiplied> {
    let (width, height) = (rect.width, rect.height);
    let across = lines(canvas, rect, true);
    let down = lines(canvas, rect, false);
    let mut values: Vec<Premultiplied> = across
        .iter()
        .zip(&down)
        .map(|(a, b)| lerp(*a, *b, 0.5))
        .collect();
    let longest = to_f32(width.max(height)).max(2.0);
    let omega = 2.0 / (1.0 + (std::f32::consts::PI / longest).sin());
    let iterations = width.max(height) * 2;
    for _ in 0..iterations {
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0.0_f32; 4];
                let mut count = 0.0;
                for (dx, dy) in [(-1_i64, 0_i64), (1, 0), (0, -1), (0, 1)] {
                    let nx = to_i64(x) + dx;
                    let ny = to_i64(y) + dy;
                    let neighbour =
                        if (0..to_i64(width)).contains(&nx) && (0..to_i64(height)).contains(&ny) {
                            Some(values[to_index(ny) * width + to_index(nx)])
                        } else {
                            let cx = usize::try_from(to_i64(rect.x) + nx).ok();
                            let cy = usize::try_from(to_i64(rect.y) + ny).ok();
                            outside(canvas, cx, cy)
                        };
                    if let Some(value) = neighbour {
                        for channel in 0..4 {
                            sum[channel] += value[channel];
                        }
                        count += 1.0;
                    }
                }
                if count == 0.0 {
                    continue;
                }
                let cell = &mut values[y * width + x];
                for channel in 0..4 {
                    let target = sum[channel] / count;
                    cell[channel] = (target - cell[channel]).mul_add(omega, cell[channel]);
                }
            }
        }
    }
    values
}

/// Ink: pixels whose brightness differs from the median of their 21×21 neighbourhood by more
/// than the tolerance, grown by two pixels.
fn ink_mask(canvas: &Rgba, rect: Rect, tolerance: u8) -> Vec<bool> {
    const RADIUS: usize = 10;
    let (width, height) = (rect.width, rect.height);
    let brightness = |x: usize, y: usize| {
        let pixel = canvas.pixels[y * canvas.width + x];
        (u16::from(pixel[0]) + u16::from(pixel[1]) + u16::from(pixel[2])) / 3 * u16::from(pixel[3])
            / 255
    };
    let mut ink = vec![false; width * height];
    let mut window = Vec::with_capacity((2 * RADIUS + 1).pow(2));
    for y in 0..height {
        for x in 0..width {
            let (cx, cy) = (rect.x + x, rect.y + y);
            window.clear();
            for wy in cy.saturating_sub(RADIUS)..(cy + RADIUS + 1).min(canvas.height) {
                for wx in cx.saturating_sub(RADIUS)..(cx + RADIUS + 1).min(canvas.width) {
                    window.push(brightness(wx, wy));
                }
            }
            let middle = window.len() / 2;
            let median = *window.select_nth_unstable(middle).1;
            ink[y * width + x] = brightness(cx, cy).abs_diff(median) > u16::from(tolerance);
        }
    }
    let mut grown = ink.clone();
    for y in 0..height {
        for x in 0..width {
            if !ink[y * width + x] {
                continue;
            }
            for gy in y.saturating_sub(2)..(y + 3).min(height) {
                for gx in x.saturating_sub(2)..(x + 3).min(width) {
                    grown[gy * width + gx] = true;
                }
            }
        }
    }
    grown
}

/// Fills the masked pixels with a smooth surface that meets the unmasked pixels around them.
fn inpaint(canvas: &mut Rgba, rect: Rect, mask: &[bool]) {
    let width = rect.width;
    let mut values: Vec<Premultiplied> = (0..rect.height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| premultiply(canvas.pixels[(rect.y + y) * canvas.width + rect.x + x]))
        .collect();
    let masked: Vec<usize> = (0..mask.len()).filter(|&index| mask[index]).collect();
    if masked.is_empty() {
        return;
    }
    for _ in 0..400 {
        for &index in &masked {
            let (x, y) = (index % width, index / width);
            let mut sum = [0.0_f32; 4];
            let mut count = 0.0;
            let neighbours = [
                x.checked_sub(1).map(|nx| (nx, y)),
                (x + 1 < width).then_some((x + 1, y)),
                y.checked_sub(1).map(|ny| (x, ny)),
                (y + 1 < rect.height).then_some((x, y + 1)),
            ];
            for (nx, ny) in neighbours.into_iter().flatten() {
                let value = values[ny * width + nx];
                for channel in 0..4 {
                    sum[channel] += value[channel];
                }
                count += 1.0;
            }
            for channel in 0..4 {
                values[index][channel] = sum[channel] / count;
            }
        }
    }
    for &index in &masked {
        let (x, y) = (index % width, index / width);
        canvas.pixels[(rect.y + y) * canvas.width + rect.x + x] = unpremultiply(values[index]);
    }
}

fn store(canvas: &mut Rgba, rect: Rect, values: &[Premultiplied]) {
    for y in 0..rect.height {
        for x in 0..rect.width {
            let index = y * rect.width + x;
            canvas.pixels[(rect.y + y) * canvas.width + rect.x + x] = unpremultiply(values[index]);
        }
    }
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn to_index(value: i64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}
