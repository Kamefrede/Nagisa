//! RGBA rasters and the premultiplied Lanczos resample.

use std::f64::consts::PI;

use num_traits::ToPrimitive;

/// Straight-alpha RGBA8, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

impl Rgba {
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0; 4]; width * height],
        }
    }

    #[must_use]
    pub fn from_bytes(width: usize, height: usize, bytes: &[u8]) -> Self {
        Self {
            width,
            height,
            pixels: bytes.as_chunks::<4>().0.to_vec(),
        }
    }

    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.pixels.iter().flatten().copied().collect()
    }

    /// The `width × height` region at `(x, y)`. Pixels outside `self` are transparent.
    #[must_use]
    pub fn crop_padded(&self, x: i64, y: i64, width: usize, height: usize) -> Self {
        let mut region = Self::new(width, height);
        for row in 0..height {
            let Some(source_y) = index_in(y, row, self.height) else {
                continue;
            };
            for col in 0..width {
                if let Some(source_x) = index_in(x, col, self.width) {
                    region.pixels[row * width + col] =
                        self.pixels[source_y * self.width + source_x];
                }
            }
        }
        region
    }

    /// Copies `piece` with its top-left corner at `(x, y)`, overwriting. `piece` must fit.
    pub fn paste(&mut self, piece: &Self, x: usize, y: usize) {
        for row in 0..piece.height {
            let start = (y + row) * self.width + x;
            self.pixels[start..start + piece.width]
                .copy_from_slice(&piece.pixels[row * piece.width..(row + 1) * piece.width]);
        }
    }

    /// The smallest rectangle holding every pixel with non-zero alpha, as `(x, y, width,
    /// height)`, or `None` when the raster is fully transparent.
    #[must_use]
    pub fn opaque_bounds(&self) -> Option<(usize, usize, usize, usize)> {
        let mut bounds: Option<(usize, usize, usize, usize)> = None;
        for (index, pixel) in self.pixels.iter().enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let (x, y) = (index % self.width, index / self.width);
            let (left, top, right, bottom) = bounds.unwrap_or((x, y, x, y));
            bounds = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
        }
        bounds.map(|(left, top, right, bottom)| (left, top, right + 1 - left, bottom + 1 - top))
    }
}

/// `start + offset` when it lands inside `0..len`.
fn index_in(start: i64, offset: usize, len: usize) -> Option<usize> {
    let position = start + i64::try_from(offset).ok()?;
    usize::try_from(position)
        .ok()
        .filter(|&position| position < len)
}

/// Downscales in premultiplied alpha with Pillow's Lanczos filter, so edges get no dark fringe.
///
/// This ports the spike's `palettise.downscale`: each premultiplied channel is resized as a
/// Pillow `F` image, horizontally first, and the result is unpremultiplied and rounded.
#[must_use]
pub fn downscale(source: &Rgba, width: usize, height: usize) -> Rgba {
    let horizontal = Coefficients::new(source.width, width);
    let vertical = Coefficients::new(source.height, height);
    let mut planes: [Vec<f32>; 4] = std::array::from_fn(|_| Vec::new());
    for (channel, plane) in planes.iter_mut().enumerate() {
        let premultiplied: Vec<f32> = source
            .pixels
            .iter()
            .map(|pixel| {
                let value = f32::from(pixel[channel]) / 255.0;
                if channel == 3 {
                    value
                } else {
                    value * (f32::from(pixel[3]) / 255.0)
                }
            })
            .collect();
        let rows = horizontal.resample_rows(&premultiplied, source.width, source.height);
        *plane = vertical.resample_columns(&rows, width, source.height);
    }

    let pixels = (0..width * height)
        .map(|index| {
            let alpha = planes[3][index].clamp(0.0, 1.0);
            let mut pixel = [0; 4];
            for (channel, value) in pixel.iter_mut().take(3).enumerate() {
                let colour = if alpha > 1e-4 {
                    (planes[channel][index].clamp(0.0, 1.0) / alpha.max(1e-4)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                *value = to_u8(f64::from(colour.mul_add(255.0, 0.5)));
            }
            pixel[3] = to_u8(f64::from(alpha.mul_add(255.0, 0.5)));
            pixel
        })
        .collect();
    Rgba {
        width,
        height,
        pixels,
    }
}

/// Pillow's resampling weights for one axis (`precompute_coeffs` in `Resample.c`).
struct Coefficients {
    /// First source index and normalised weights, per output index.
    taps: Vec<(usize, Vec<f64>)>,
}

impl Coefficients {
    const SUPPORT: f64 = 3.0;

    fn new(in_size: usize, out_size: usize) -> Self {
        let scale = to_f64(in_size) / to_f64(out_size);
        let filter_scale = scale.max(1.0);
        let support = Self::SUPPORT * filter_scale;
        let taps = (0..out_size)
            .map(|out| {
                let center = (to_f64(out) + 0.5) * scale;
                let first = floor_to_usize(center - support + 0.5);
                let end = floor_to_usize(center + support + 0.5).min(in_size);
                let mut weights: Vec<f64> = (first..end)
                    .map(|index| lanczos((to_f64(index) - center + 0.5) / filter_scale))
                    .collect();
                let total: f64 = weights.iter().sum();
                if total != 0.0 {
                    for weight in &mut weights {
                        *weight /= total;
                    }
                }
                (first, weights)
            })
            .collect();
        Self { taps }
    }

    fn resample_rows(&self, plane: &[f32], width: usize, height: usize) -> Vec<f32> {
        let out_width = self.taps.len();
        let mut out = vec![0.0; out_width * height];
        for (row, out_row) in plane
            .chunks_exact(width)
            .zip(out.chunks_exact_mut(out_width))
        {
            for ((first, weights), value) in self.taps.iter().zip(out_row.iter_mut()) {
                let sum: f64 = weights
                    .iter()
                    .zip(&row[*first..])
                    .map(|(weight, &sample)| weight * f64::from(sample))
                    .sum();
                *value = to_f32(sum);
            }
        }
        out
    }

    fn resample_columns(&self, plane: &[f32], width: usize, height: usize) -> Vec<f32> {
        debug_assert_eq!(plane.len(), width * height);
        let mut out = vec![0.0; width * self.taps.len()];
        let mut sums = vec![0.0_f64; width];
        for ((first, weights), out_row) in self.taps.iter().zip(out.chunks_exact_mut(width)) {
            sums.fill(0.0);
            for (offset, weight) in weights.iter().enumerate() {
                let row = &plane[(first + offset) * width..(first + offset + 1) * width];
                for (sum, &sample) in sums.iter_mut().zip(row) {
                    *sum += weight * f64::from(sample);
                }
            }
            for (value, &sum) in out_row.iter_mut().zip(&sums) {
                *value = to_f32(sum);
            }
        }
        out
    }
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (x * PI).sin() / (x * PI)
    }
}

/// Saturating conversion with truncation, as `NumPy`'s `astype(uint8)` after a clip.
#[must_use]
pub fn to_u8(value: f64) -> u8 {
    value.clamp(0.0, 255.0).to_u8().unwrap_or(0)
}

#[must_use]
pub fn to_f64(value: usize) -> f64 {
    value.to_f64().unwrap_or(f64::NAN)
}

/// C's `(int)` truncation, clamped at 0 as Pillow clamps the first tap.
fn floor_to_usize(value: f64) -> usize {
    value.max(0.0).to_usize().unwrap_or(usize::MAX)
}

/// Pillow stores each resampled value as a 32-bit float.
fn to_f32(value: f64) -> f32 {
    value.to_f32().unwrap_or(f32::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spike's `palettise.downscale` (Pillow 11) on [`pattern`], 12×9 to 8×6.
    const PILLOW_8X6: [u8; 192] = [
        20, 2, 1, 11, 67, 20, 4, 53, 115, 29, 11, 98, 203, 37, 23, 141, 140, 43, 40, 186, 19, 63,
        61, 232, 115, 82, 84, 29, 150, 77, 119, 55, 31, 157, 5, 30, 83, 156, 8, 73, 130, 161, 16,
        117, 225, 166, 27, 157, 167, 176, 46, 217, 3, 159, 61, 126, 172, 136, 104, 27, 157, 168,
        119, 80, 47, 139, 10, 50, 99, 151, 13, 93, 153, 155, 21, 138, 227, 163, 31, 173, 120, 175,
        51, 252, 14, 179, 62, 91, 192, 0, 117, 33, 171, 39, 122, 103, 63, 59, 14, 69, 115, 67, 17,
        112, 178, 98, 24, 153, 217, 109, 38, 212, 25, 91, 52, 206, 72, 67, 75, 44, 140, 159, 100,
        73, 193, 153, 129, 118, 79, 217, 19, 89, 129, 218, 22, 131, 202, 123, 29, 174, 173, 134,
        43, 230, 42, 204, 54, 119, 134, 128, 96, 27, 151, 144, 102, 99, 211, 154, 135, 137, 95,
        123, 23, 108, 141, 126, 26, 150, 230, 40, 34, 199, 73, 39, 46, 225, 0, 0, 66, 24, 129, 66,
        82, 69, 172, 66, 109, 113, 227, 73, 139, 156,
    ];

    fn pattern() -> Rgba {
        let (width, height) = (12, 9);
        let mut image = Rgba::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let channel = |value: usize| u8::try_from(value % 256).unwrap();
                image.pixels[y * width + x] = [
                    channel(x * 37 + y * 11),
                    channel(x * 5 + y * 71),
                    channel(x * x + y * 3),
                    channel(x * 29 + y * 13),
                ];
            }
        }
        image
    }

    #[test]
    fn downscale_matches_the_spike() {
        let ours = downscale(&pattern(), 8, 6);
        let expected = Rgba::from_bytes(8, 6, &PILLOW_8X6);
        let worst = ours
            .pixels
            .iter()
            .zip(&expected.pixels)
            .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)))
            .max();
        assert_eq!(worst, Some(0), "{:?}", ours.pixels);
    }
}
