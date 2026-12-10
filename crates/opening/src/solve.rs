//! Rebuilding what lies under the kanji from the frames around them.
//!
//! Within one row of a card's band, every layer moves sideways at a steady speed, so each frame
//! is the sum of the layers' row images, each shifted by its own offset and scaled by its
//! strength in that frame. The kanji hold still, so the layer pixels they cover in one frame lie
//! uncovered in others. A least-squares fit over the uncovered pixels of every frame recovers the
//! layers' row images, and with them the band as it would look without kanji.
//!
//! The fit alternates: the row images for given strengths, solved row by row with
//! preconditioned conjugate gradients, then the strengths of the fading layers per frame, shared
//! by all rows. Sub-pixel shifts sample the row images with Keys' cubic.

use std::thread;

use crate::cards::{Layer, Speed};

/// Fixed-point unit of offsets: 1/65536 pixel.
const UNIT: i64 = 1 << 16;
/// Conjugate-gradient iterations per solve. The fit converges well before.
const ITERATIONS: usize = 40;
/// Fit rounds that alternate the row images and the strengths.
const ROUNDS: usize = 3;
/// Every this many rows take part in measuring the strengths.
const STRENGTH_ROWS: usize = 4;
/// Pulls row images of pixels no frame shows towards zero, and empty lettering towards nothing.
const RIDGE: f64 = 1e-3;
const OVERLAY_RIDGE: f64 = 0.5;

/// One frame's offset of one layer: the whole-pixel shift and the cubic's four taps.
#[derive(Debug, Clone, Copy)]
struct Shift {
    whole: i64,
    taps: [f64; 4],
}

impl Shift {
    /// Sampling a layer moved by `offset` (in 1/65536 pixel) at column `x` reads its row image
    /// at `x - offset`.
    fn new(offset: i64) -> Self {
        let back = -offset;
        let whole = back.div_euclid(UNIT);
        let fraction = f64::from(i32::try_from(back.rem_euclid(UNIT)).unwrap_or_default())
            / f64::from(i32::try_from(UNIT).unwrap_or(1));
        Self {
            whole,
            taps: keys(fraction),
        }
    }
}

/// Keys' cubic convolution weights for the four samples around a point `fraction` past the
/// second one.
fn keys(fraction: f64) -> [f64; 4] {
    const A: f64 = -0.5;
    let weight = |distance: f64| {
        let d = distance.abs();
        if d <= 1.0 {
            (A + 2.0).mul_add(d, -(A + 3.0)).mul_add(d * d, 1.0)
        } else {
            A.mul_add(d, -5.0 * A)
                .mul_add(d, 8.0 * A)
                .mul_add(d, -4.0 * A)
        }
    };
    [
        weight(1.0 + fraction),
        weight(fraction),
        weight(1.0 - fraction),
        weight(2.0 - fraction),
    ]
}

/// The geometry of one plane's fit: frames, columns, and where each layer sits in each frame.
#[derive(Debug, Clone)]
pub struct Geometry {
    pub width: usize,
    layers: Vec<LayerGeometry>,
}

#[derive(Debug, Clone)]
struct LayerGeometry {
    shifts: Vec<Shift>,
    /// The row-image index of column 0 at whole shift 0, so indices stay non-negative.
    origin: i64,
    len: usize,
    ridge: f64,
    /// Every column reads the same single value.
    flat: bool,
}

impl Geometry {
    /// `frames` frames of a plane `width` wide, whose pixels are `scale` luma pixels wide.
    /// Frame 0 has every layer at offset 0.
    pub fn new(layers: &[Layer], width: usize, frames: usize, scale: i64) -> Self {
        let width_i = i64::try_from(width).unwrap_or(i64::MAX);
        let layers = layers
            .iter()
            .map(|layer| {
                if layer.flat {
                    return LayerGeometry {
                        shifts: vec![
                            Shift {
                                whole: 0,
                                taps: [1.0, 0.0, 0.0, 0.0]
                            };
                            frames
                        ],
                        origin: 0,
                        len: 4,
                        ridge: RIDGE,
                        flat: true,
                    };
                }
                let shifts: Vec<Shift> = (0..frames)
                    .map(|frame| Shift::new(offset(layer.speed, frame) / scale))
                    .collect();
                let lowest = shifts.iter().map(|shift| shift.whole).min().unwrap_or(0);
                let highest = shifts.iter().map(|shift| shift.whole).max().unwrap_or(0);
                let origin = 1 - lowest;
                let len = usize::try_from(highest + width_i + 2 + origin).unwrap_or(0);
                LayerGeometry {
                    shifts,
                    origin,
                    len,
                    ridge: if layer.overlay { OVERLAY_RIDGE } else { RIDGE },
                    flat: false,
                }
            })
            .collect();
        Self { width, layers }
    }

    fn unknowns(&self) -> usize {
        self.layers.iter().map(|layer| layer.len).sum()
    }

    /// The index of the first tap of `layer` at column `x` of `frame`, in the stacked unknowns.
    fn first_tap(&self, starts: &[usize], layer: usize, frame: usize, x: usize) -> usize {
        let geometry = &self.layers[layer];
        if geometry.flat {
            return starts[layer];
        }
        let index =
            i64::try_from(x).unwrap_or(0) + geometry.shifts[frame].whole + geometry.origin - 1;
        starts[layer] + usize::try_from(index).unwrap_or(0)
    }

    fn starts(&self) -> Vec<usize> {
        let mut starts = Vec::with_capacity(self.layers.len());
        let mut start = 0;
        for layer in &self.layers {
            starts.push(start);
            start += layer.len;
        }
        starts
    }
}

/// A layer's offset after `frames` frames, in 1/65536 pixel.
fn offset(speed: Speed, frames: usize) -> i64 {
    speed * i64::try_from(frames).unwrap_or(i64::MAX)
}

/// One row of one plane: a pixel value per frame and column, and whether the fit may use it.
pub struct Row {
    pub values: Vec<f64>,
    pub usable: Vec<bool>,
}

/// The fitted row images of one row, stacked layer after layer.
#[derive(Debug, Clone)]
pub struct Solved {
    images: Vec<f64>,
}

/// How strong each layer is in each frame, `[layer][frame]`.
pub type Strengths = Vec<Vec<f64>>;

impl Geometry {
    /// The row as the layers draw it in `frame`, each layer at its strength in `strengths`, for
    /// every column.
    pub fn predict(&self, solved: &Solved, strengths: &[f64], frame: usize, out: &mut [f64]) {
        let starts = self.starts();
        for (x, value) in out.iter_mut().enumerate().take(self.width) {
            let mut sum = 0.0;
            for layer in 0..self.layers.len() {
                let first = self.first_tap(&starts, layer, frame, x);
                let taps = &self.layers[layer].shifts[frame].taps;
                let sample = taps
                    .iter()
                    .zip(&solved.images[first..first + 4])
                    .fold(0.0, |acc, (tap, image)| tap.mul_add(*image, acc));
                sum = strengths[layer].mul_add(sample, sum);
            }
            *value = sum;
        }
    }

    /// Fits the row images of `row` for the given strengths.
    pub fn solve_row(&self, row: &Row, strengths: &Strengths) -> Solved {
        let starts = self.starts();
        let unknowns = self.unknowns();
        let frames = row.values.len() / self.width;
        // A x for x = row images, at usable pixels; then the transpose.
        let apply = |images: &[f64], out: &mut [f64]| {
            out.fill(0.0);
            for frame in 0..frames {
                for x in 0..self.width {
                    let pixel = frame * self.width + x;
                    if !row.usable[pixel] {
                        continue;
                    }
                    let mut predicted = 0.0;
                    for layer in 0..self.layers.len() {
                        let first = self.first_tap(&starts, layer, frame, x);
                        let taps = &self.layers[layer].shifts[frame].taps;
                        let strength = strengths[layer][frame];
                        for (tap, image) in taps.iter().zip(&images[first..first + 4]) {
                            predicted = (strength * tap).mul_add(*image, predicted);
                        }
                    }
                    for layer in 0..self.layers.len() {
                        let first = self.first_tap(&starts, layer, frame, x);
                        let taps = &self.layers[layer].shifts[frame].taps;
                        let strength = strengths[layer][frame];
                        for (tap, slot) in taps.iter().zip(&mut out[first..first + 4]) {
                            *slot = (strength * tap).mul_add(predicted, *slot);
                        }
                    }
                }
            }
            for (layer, geometry) in self.layers.iter().enumerate() {
                let range = starts[layer]..starts[layer] + geometry.len;
                for (slot, image) in out[range.clone()].iter_mut().zip(&images[range]) {
                    *slot = geometry.ridge.mul_add(*image, *slot);
                }
            }
        };
        let mut rhs = vec![0.0; unknowns];
        let mut diagonal = vec![0.0; unknowns];
        for frame in 0..frames {
            for x in 0..self.width {
                let pixel = frame * self.width + x;
                if !row.usable[pixel] {
                    continue;
                }
                for layer in 0..self.layers.len() {
                    let first = self.first_tap(&starts, layer, frame, x);
                    let taps = &self.layers[layer].shifts[frame].taps;
                    let strength = strengths[layer][frame];
                    for (offset, tap) in taps.iter().enumerate() {
                        let weight = strength * tap;
                        rhs[first + offset] =
                            weight.mul_add(row.values[pixel], rhs[first + offset]);
                        diagonal[first + offset] = weight.mul_add(weight, diagonal[first + offset]);
                    }
                }
            }
        }
        for (layer, geometry) in self.layers.iter().enumerate() {
            for slot in &mut diagonal[starts[layer]..starts[layer] + geometry.len] {
                *slot += geometry.ridge;
            }
        }
        Solved {
            images: conjugate_gradients(&apply, &rhs, &diagonal),
        }
    }

    /// For each frame, the strengths of the fading layers that best match `rows` with their
    /// `solved` images. Layers that don't fade keep strength 1.
    pub fn measure_strengths(
        &self,
        layers: &[Layer],
        rows: &[(&Row, &Solved)],
        strengths: &mut Strengths,
    ) {
        let free: Vec<usize> = (0..layers.len())
            .filter(|&layer| layers[layer].fades)
            .collect();
        if free.is_empty() {
            return;
        }
        let mut samples = vec![0.0; layers.len()];
        let starts = self.starts();
        let frames = rows
            .first()
            .map_or(0, |(row, _)| row.values.len() / self.width);
        for frame in 0..frames {
            let size = free.len();
            let mut normal = vec![0.0; size * size];
            let mut rhs = vec![0.0; size];
            for (row, solved) in rows {
                for x in 0..self.width {
                    let pixel = frame * self.width + x;
                    if !row.usable[pixel] {
                        continue;
                    }
                    for (layer, sample) in samples.iter_mut().enumerate() {
                        let first = self.first_tap(&starts, layer, frame, x);
                        *sample = self.layers[layer].shifts[frame]
                            .taps
                            .iter()
                            .zip(&solved.images[first..first + 4])
                            .fold(0.0, |acc, (tap, image)| tap.mul_add(*image, acc));
                    }
                    let mut target = row.values[pixel];
                    for layer in (0..layers.len()).filter(|layer| !layers[*layer].fades) {
                        target = strengths[layer][frame].mul_add(-samples[layer], target);
                    }
                    for (i, &a) in free.iter().enumerate() {
                        rhs[i] = samples[a].mul_add(target, rhs[i]);
                        for (j, &b) in free.iter().enumerate() {
                            normal[i * size + j] =
                                samples[a].mul_add(samples[b], normal[i * size + j]);
                        }
                    }
                }
            }
            for i in 0..size {
                normal[i * size + i] += 1e-6;
            }
            if let Some(solution) = solve_dense(&mut normal, &mut rhs, size) {
                for (i, &layer) in free.iter().enumerate() {
                    strengths[layer][frame] = solution[i];
                }
            }
        }
        for &layer in &free {
            let peak = strengths[layer]
                .iter()
                .fold(0.0_f64, |peak, strength| peak.max(strength.abs()));
            if peak > 0.0 {
                strengths[layer]
                    .iter_mut()
                    .for_each(|strength| *strength /= peak);
            }
        }
    }
}

/// Solves `matrix · x = rhs` by Gaussian elimination with partial pivoting. `None` when the
/// matrix is singular.
fn solve_dense(matrix: &mut [f64], rhs: &mut [f64], size: usize) -> Option<Vec<f64>> {
    for column in 0..size {
        let pivot = (column..size).max_by(|&a, &b| {
            matrix[a * size + column]
                .abs()
                .total_cmp(&matrix[b * size + column].abs())
        })?;
        if matrix[pivot * size + column].abs() < 1e-12 {
            return None;
        }
        for k in 0..size {
            matrix.swap(column * size + k, pivot * size + k);
        }
        rhs.swap(column, pivot);
        for row in column + 1..size {
            let factor = matrix[row * size + column] / matrix[column * size + column];
            for k in column..size {
                matrix[row * size + k] =
                    factor.mul_add(-matrix[column * size + k], matrix[row * size + k]);
            }
            rhs[row] = factor.mul_add(-rhs[column], rhs[row]);
        }
    }
    let mut solution = vec![0.0; size];
    for row in (0..size).rev() {
        let mut sum = rhs[row];
        for k in row + 1..size {
            sum = matrix[row * size + k].mul_add(-solution[k], sum);
        }
        solution[row] = sum / matrix[row * size + row];
    }
    Some(solution)
}

/// Jacobi-preconditioned conjugate gradients for the symmetric system `apply(x) = rhs`.
fn conjugate_gradients(
    apply: &dyn Fn(&[f64], &mut [f64]),
    rhs: &[f64],
    diagonal: &[f64],
) -> Vec<f64> {
    let n = rhs.len();
    let mut x = vec![0.0; n];
    let mut residual = rhs.to_vec();
    let mut z: Vec<f64> = residual.iter().zip(diagonal).map(|(r, d)| r / d).collect();
    let mut direction = z.clone();
    let mut product = vec![0.0; n];
    let mut rz = dot(&residual, &z);
    for _ in 0..ITERATIONS {
        apply(&direction, &mut product);
        let curvature = dot(&direction, &product);
        if curvature <= 0.0 {
            break;
        }
        let step = rz / curvature;
        for i in 0..n {
            x[i] = step.mul_add(direction[i], x[i]);
            residual[i] = (-step).mul_add(product[i], residual[i]);
        }
        for i in 0..n {
            z[i] = residual[i] / diagonal[i];
        }
        let next = dot(&residual, &z);
        if next <= 0.0 {
            break;
        }
        let beta = next / rz;
        rz = next;
        for i in 0..n {
            direction[i] = beta.mul_add(direction[i], z[i]);
        }
    }
    x
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).fold(0.0, |sum, (x, y)| x.mul_add(*y, sum))
}

/// Fits every row of a plane. Rows are independent, so they solve on all cores; the results
/// don't depend on how the rows are split.
pub fn solve_rows(geometry: &Geometry, rows: &[Row], strengths: &Strengths) -> Vec<Solved> {
    let workers = thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let chunk = rows.len().div_ceil(workers).max(1);
    thread::scope(|scope| {
        let mut handles = Vec::new();
        for part in rows.chunks(chunk) {
            handles.push(scope.spawn(move || {
                part.iter()
                    .map(|row| geometry.solve_row(row, strengths))
                    .collect::<Vec<_>>()
            }));
        }
        handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}

/// The strengths of the layers in each frame, measured on every [`STRENGTH_ROWS`]th row of the
/// luma plane. Every layer starts whole.
pub fn fit_strengths(geometry: &Geometry, layers: &[Layer], rows: &[Row]) -> Strengths {
    let frames = rows
        .first()
        .map_or(0, |row| row.values.len() / geometry.width);
    let mut strengths: Strengths = vec![vec![1.0; frames]; layers.len()];
    let sample: Vec<Row> = rows
        .iter()
        .step_by(STRENGTH_ROWS)
        .map(|row| Row {
            values: row.values.clone(),
            usable: row.usable.clone(),
        })
        .collect();
    for _ in 0..ROUNDS {
        let solved = solve_rows(geometry, &sample, &strengths);
        let pairs: Vec<(&Row, &Solved)> = sample.iter().zip(&solved).collect();
        geometry.measure_strengths(layers, &pairs, &mut strengths);
    }
    strengths
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{ROMAJI, shot};

    /// Two layers sliding apart over a static blot; the fit sees past the blot.
    #[test]
    fn recovers_what_a_still_blot_hides() {
        let width = 200;
        let frames = 40;
        let layers = [shot(1 << 16), ROMAJI];
        let geometry = Geometry::new(&layers, width, frames, 1);
        let background =
            |u: f64| 15.0f64.mul_add((u * 0.05).cos(), 40.0f64.mul_add((u * 0.21).sin(), 120.0));
        // Soft strokes every 30 pixels, as the outlined letters are after scaling.
        let lettering = |u: f64| {
            let stroke = u.rem_euclid(30.0) - 15.0;
            -35.0 * (-stroke * stroke / 8.0).exp()
        };
        let speed_lettering = f64::from(i32::try_from(ROMAJI.speed).unwrap_or(0)) / 65536.0;
        let truth = |frame: usize, x: usize| {
            let (t, x) = (images::to_f64(frame), images::to_f64(x));
            background(x - t) + lettering(speed_lettering.mul_add(-t, x))
        };
        let blot = 80..110;
        let mut values = Vec::new();
        let mut usable = Vec::new();
        for frame in 0..frames {
            for x in 0..width {
                let hidden = blot.contains(&x) && frame >= 10;
                values.push(if hidden { 0.0 } else { truth(frame, x) });
                usable.push(!hidden);
            }
        }
        let row = Row { values, usable };
        let strengths = vec![vec![1.0; frames]; 2];
        let solved = geometry.solve_row(&row, &strengths);
        let mut predicted = vec![0.0; width];
        geometry.predict(&solved, &[1.0, 1.0], 30, &mut predicted);
        for x in blot {
            assert!(
                (predicted[x] - truth(30, x)).abs() < 2.0,
                "column {x}: {} against {}",
                predicted[x],
                truth(30, x)
            );
        }
    }
}
