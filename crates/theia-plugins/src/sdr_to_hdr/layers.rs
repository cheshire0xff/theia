//! What GMNet is built of, as PyTorch computes it: feature maps,
//! convolutions, pooling and the pixel shuffle. A convolution gathers
//! each pixel's neighborhood into a row and multiplies the rows by its
//! weights, a band of rows at a time on each thread.

use rayon::prelude::*;

/// Feature maps: `height` rows of `width` pixels, each pixel's `channels`
/// values together.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Map {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: Vec<f32>,
}

impl Map {
    pub fn new(width: usize, height: usize, channels: usize, data: Vec<f32>) -> Self {
        assert_eq!(
            data.len(),
            width * height * channels,
            "a value per pixel and channel"
        );
        Self {
            width,
            height,
            channels,
            data,
        }
    }

    pub fn zeros(width: usize, height: usize, channels: usize) -> Self {
        Self::new(
            width,
            height,
            channels,
            vec![0.0; width * height * channels],
        )
    }

    /// The map's rows in `rows`.
    pub fn rows(&self, rows: std::ops::Range<usize>) -> Self {
        let row = self.width * self.channels;
        let data = self.data[rows.start * row..rows.end * row].to_vec();
        Self::new(self.width, rows.len(), self.channels, data)
    }

    /// Pixel (`x`, `y`)'s values.
    pub fn pixel(&self, x: usize, y: usize) -> &[f32] {
        let at = (y * self.width + x) * self.channels;
        &self.data[at..at + self.channels]
    }
}

/// The output pixels a thread computes at once: about 1,500 makes a band
/// of a 3 × 3 convolution of 64 channels some 3.5 MB.
const BAND_PIXELS: usize = 1536;

/// A 2D convolution with zero padding of half its size, as PyTorch's
/// `Conv2d(inputs, outputs, size, stride, size / 2)`.
pub(super) struct Conv {
    inputs: usize,
    outputs: usize,
    size: usize,
    stride: usize,
    /// A row per neighborhood value, by kernel row, column and input
    /// channel, and a column per output channel.
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Conv {
    /// From PyTorch's weights, by output channel, input channel, kernel
    /// row and column, and its biases.
    pub fn new(
        inputs: usize,
        outputs: usize,
        size: usize,
        stride: usize,
        weights: &[f32],
        bias: &[f32],
    ) -> Self {
        assert_eq!(weights.len(), outputs * inputs * size * size);
        assert_eq!(bias.len(), outputs);
        let mut rows = vec![0.0; weights.len()];
        for output in 0..outputs {
            for input in 0..inputs {
                for ky in 0..size {
                    for kx in 0..size {
                        let row = (ky * size + kx) * inputs + input;
                        rows[row * outputs + output] =
                            weights[((output * inputs + input) * size + ky) * size + kx];
                    }
                }
            }
        }
        Self {
            inputs,
            outputs,
            size,
            stride,
            weights: rows,
            bias: bias.to_vec(),
        }
    }

    /// The convolution of `input`, with ReLU after it when `relu`.
    pub fn run(&self, input: &Map, relu: bool) -> Map {
        self.apply(input, relu, None)
    }

    /// The convolution of `input` added to `residual`, as a residual
    /// block ends: in `residual`'s own memory.
    pub fn run_adding(&self, input: &Map, residual: Map) -> Map {
        self.apply(input, false, Some(residual))
    }

    fn apply(&self, input: &Map, relu: bool, residual: Option<Map>) -> Map {
        assert_eq!(input.channels, self.inputs, "the channels it was made for");
        let (size, stride, inputs, outputs) = (self.size, self.stride, self.inputs, self.outputs);
        let pad = size / 2;
        let width = (input.width + 2 * pad - size) / stride + 1;
        let height = (input.height + 2 * pad - size) / stride + 1;
        let adding = residual.is_some();
        let mut out = match residual {
            Some(residual) => {
                assert_eq!(
                    (residual.width, residual.height, residual.channels),
                    (width, height, outputs)
                );
                residual
            }
            None => Map::zeros(width, height, outputs),
        };
        let neighborhood = size * size * inputs;
        let band_rows = (BAND_PIXELS / width.max(1)).max(1);
        out.data
            .par_chunks_mut(band_rows * width * outputs)
            .enumerate()
            .for_each(|(band, out)| {
                let first = band * band_rows;
                let pixels = out.len() / outputs;
                // The biases, on the residual where there is one, then the
                // products on top.
                for pixel in out.chunks_exact_mut(outputs) {
                    if adding {
                        for (value, bias) in pixel.iter_mut().zip(&self.bias) {
                            *value += bias;
                        }
                    } else {
                        pixel.copy_from_slice(&self.bias);
                    }
                }
                if size == 1 && stride == 1 {
                    // Each pixel is its own neighborhood.
                    let at = first * width * inputs;
                    multiply_add(
                        &input.data[at..at + pixels * inputs],
                        &self.weights,
                        out,
                        (pixels, neighborhood, outputs),
                    );
                } else {
                    let mut rows = vec![0.0; pixels * neighborhood];
                    for (index, row) in rows.chunks_exact_mut(neighborhood).enumerate() {
                        let (x, y) = (index % width, first + index / width);
                        for ky in 0..size {
                            let sy = (y * stride + ky).checked_sub(pad);
                            for kx in 0..size {
                                let sx = (x * stride + kx).checked_sub(pad);
                                let to = &mut row[(ky * size + kx) * inputs..][..inputs];
                                match (sx, sy) {
                                    (Some(sx), Some(sy))
                                        if sx < input.width && sy < input.height =>
                                    {
                                        to.copy_from_slice(input.pixel(sx, sy));
                                    }
                                    // Zero padding: the row starts at zero.
                                    _ => {}
                                }
                            }
                        }
                    }
                    multiply_add(&rows, &self.weights, out, (pixels, neighborhood, outputs));
                }
                if relu {
                    relu_in_place(out);
                }
            });
        out
    }
}

/// `c += a × b`, for `a` of m rows and k columns, `b` of k rows and n
/// columns, and `c` of m rows and n columns, each row after row.
fn multiply_add(a: &[f32], b: &[f32], c: &mut [f32], (m, k, n): (usize, usize, usize)) {
    assert_eq!(a.len(), m * k);
    assert_eq!(b.len(), k * n);
    assert_eq!(c.len(), m * n);
    if m == 0 || k == 0 || n == 0 {
        return;
    }
    // SAFETY: with the strides given, sgemm reads a[i * k + l], b[l * n +
    // j] and writes c[i * n + j] for i < m, l < k and j < n, which the
    // lengths checked above keep inside the three slices. `c` is borrowed
    // mutably, so it overlaps neither of the others. The sizes and strides
    // are a band's, far below isize::MAX.
    unsafe {
        matrixmultiply::sgemm(
            m,
            k,
            n,
            1.0,
            a.as_ptr(),
            k as isize,
            1,
            b.as_ptr(),
            n as isize,
            1,
            1.0,
            c.as_mut_ptr(),
            n as isize,
            1,
        );
    }
}

pub(super) fn relu_in_place(values: &mut [f32]) {
    for value in values {
        *value = value.max(0.0);
    }
}

pub(super) fn sigmoid(value: f32) -> f32 {
    1.0 / (1.0 + (-value).exp())
}

/// PyTorch's `AdaptiveAvgPool2d(size)`: the mean of each of size × size
/// windows, which overlap where the map doesn't divide evenly.
pub(super) fn adaptive_average(input: &Map, size: usize) -> Map {
    let window = |index: usize, length: usize| {
        let start = index * length / size;
        let end = ((index + 1) * length).div_ceil(size);
        start..end
    };
    let mut out = Map::zeros(size, size, input.channels);
    for oy in 0..size {
        for ox in 0..size {
            let (rows, columns) = (window(oy, input.height), window(ox, input.width));
            let count = (rows.len() * columns.len()) as f32;
            let at = (oy * size + ox) * input.channels;
            let sums = &mut out.data[at..at + input.channels];
            for y in rows {
                for x in columns.clone() {
                    for (sum, value) in sums.iter_mut().zip(input.pixel(x, y)) {
                        *sum += value;
                    }
                }
            }
            for sum in sums {
                *sum /= count;
            }
        }
    }
    out
}

/// PyTorch's `PixelShuffle(2)`: each pixel's channels in fours become
/// 2 × 2 pixels, the first of each four at the top left, then the top
/// right, the bottom left and the bottom right.
pub(super) fn pixel_shuffle(input: &Map) -> Map {
    assert_eq!(input.channels % 4, 0);
    let channels = input.channels / 4;
    let width = input.width * 2;
    let mut out = Map::zeros(width, input.height * 2, channels);
    out.data
        .par_chunks_mut(width * channels)
        .enumerate()
        .for_each(|(y, row)| {
            let (sy, i) = (y / 2, y % 2);
            for (x, pixel) in row.chunks_exact_mut(channels).enumerate() {
                let (sx, j) = (x / 2, x % 2);
                let source = input.pixel(sx, sy);
                for (channel, value) in pixel.iter_mut().enumerate() {
                    *value = source[channel * 4 + i * 2 + j];
                }
            }
        });
    out
}

/// Each channel of `input` convolved with its own 3 × 3 kernel from
/// `kernels`, a 3 × 3 map with a channel per input channel, with zero
/// padding: PyTorch's `conv2d(input, kernels, padding=1, groups=channels)`.
pub(super) fn depthwise(input: &Map, kernels: &Map) -> Map {
    assert_eq!((kernels.width, kernels.height), (3, 3));
    assert_eq!(kernels.channels, input.channels);
    let (width, height, channels) = (input.width, input.height, input.channels);
    let mut out = Map::zeros(width, height, channels);
    out.data
        .par_chunks_mut(width * channels)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, pixel) in row.chunks_exact_mut(channels).enumerate() {
                for ky in 0..3 {
                    let Some(sy) = (y + ky).checked_sub(1).filter(|&sy| sy < height) else {
                        continue;
                    };
                    for kx in 0..3 {
                        let Some(sx) = (x + kx).checked_sub(1).filter(|&sx| sx < width) else {
                            continue;
                        };
                        let kernel = kernels.pixel(kx, ky);
                        for ((value, source), weight) in
                            pixel.iter_mut().zip(input.pixel(sx, sy)).zip(kernel)
                        {
                            *value += source * weight;
                        }
                    }
                }
            }
        });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random, the same each run.
    pub(crate) fn values(count: usize, seed: u32) -> Vec<f32> {
        let mut state = seed.wrapping_mul(2_654_435_761).max(1);
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state % 2001) as f32 / 1000.0 - 1.0
            })
            .collect()
    }

    /// The convolution as its definition says, one product at a time.
    fn direct(
        input: &Map,
        (inputs, outputs, size, stride): (usize, usize, usize, usize),
        weights: &[f32],
        bias: &[f32],
    ) -> Map {
        let pad = size / 2;
        let width = (input.width + 2 * pad - size) / stride + 1;
        let height = (input.height + 2 * pad - size) / stride + 1;
        let mut out = Map::zeros(width, height, outputs);
        for y in 0..height {
            for x in 0..width {
                for output in 0..outputs {
                    let mut sum = f64::from(bias[output]);
                    for ky in 0..size {
                        for kx in 0..size {
                            let sy = (y * stride + ky) as isize - pad as isize;
                            let sx = (x * stride + kx) as isize - pad as isize;
                            if sy < 0
                                || sx < 0
                                || sy >= input.height as isize
                                || sx >= input.width as isize
                            {
                                continue;
                            }
                            for input_channel in 0..inputs {
                                let weight = weights
                                    [((output * inputs + input_channel) * size + ky) * size + kx];
                                let value = input.pixel(sx as usize, sy as usize)[input_channel];
                                sum += f64::from(weight) * f64::from(value);
                            }
                        }
                    }
                    out.data[(y * width + x) * outputs + output] = sum as f32;
                }
            }
        }
        out
    }

    fn assert_close(a: &[f32], b: &[f32], tolerance: f32) {
        assert_eq!(a.len(), b.len());
        let apart = a
            .iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(apart <= tolerance, "{apart} apart");
    }

    #[test]
    fn convolutions_agree_with_their_definition() {
        // Odd sizes, both strides, both kernel sizes, and maps wider than
        // a band.
        for (width, height, inputs, outputs, size, stride) in [
            (7, 5, 3, 4, 3, 1),
            (7, 5, 3, 4, 3, 2),
            (8, 6, 5, 3, 1, 1),
            (1, 1, 2, 3, 3, 1),
            (1, 1, 2, 3, 3, 2),
            (1700, 3, 2, 2, 3, 1),
            (9, 400, 4, 2, 3, 2),
        ] {
            let input = Map::new(width, height, inputs, values(width * height * inputs, 1));
            let weights = values(outputs * inputs * size * size, 2);
            let bias = values(outputs, 3);
            let conv = Conv::new(inputs, outputs, size, stride, &weights, &bias);
            let expected = direct(&input, (inputs, outputs, size, stride), &weights, &bias);
            let out = conv.run(&input, false);
            assert_eq!((out.width, out.height), (expected.width, expected.height));
            assert_close(&out.data, &expected.data, 1e-5);
            let mut rectified = expected.data.clone();
            relu_in_place(&mut rectified);
            assert_close(&conv.run(&input, true).data, &rectified, 1e-5);
            let residual = Map::new(
                expected.width,
                expected.height,
                outputs,
                values(expected.data.len(), 4),
            );
            let added: Vec<f32> = expected
                .data
                .iter()
                .zip(&residual.data)
                .map(|(a, b)| a + b)
                .collect();
            assert_close(&conv.run_adding(&input, residual).data, &added, 1e-5);
        }
    }

    #[test]
    fn pooling_windows_are_pytorch_s() {
        // 64 to 3 is windows of 22, 21 apart: 0..22, 21..43, 42..64.
        let input = Map::new(64, 64, 1, (0..64 * 64).map(|i| (i % 64) as f32).collect());
        let out = adaptive_average(&input, 3);
        let mean = |range: std::ops::Range<usize>| {
            range.clone().sum::<usize>() as f32 / range.len() as f32
        };
        assert_eq!(out.pixel(0, 1), [mean(0..22)]);
        assert_eq!(out.pixel(1, 0), [mean(21..43)]);
        assert_eq!(out.pixel(2, 2), [mean(42..64)]);
        let all = adaptive_average(&input, 1);
        assert_eq!(all.data, [31.5]);
    }

    #[test]
    fn the_pixel_shuffle_spreads_each_four_channels() {
        // One pixel with two groups of four: channel c * 4 + i * 2 + j
        // goes to row i, column j of channel c.
        let input = Map::new(1, 1, 8, (0..8).map(|i| i as f32).collect());
        let out = pixel_shuffle(&input);
        assert_eq!((out.width, out.height, out.channels), (2, 2, 2));
        assert_eq!(out.pixel(0, 0), [0.0, 4.0]);
        assert_eq!(out.pixel(1, 0), [1.0, 5.0]);
        assert_eq!(out.pixel(0, 1), [2.0, 6.0]);
        assert_eq!(out.pixel(1, 1), [3.0, 7.0]);
    }

    #[test]
    fn depthwise_is_a_convolution_per_channel() {
        let (width, height, channels) = (5, 4, 3);
        let input = Map::new(
            width,
            height,
            channels,
            values(width * height * channels, 5),
        );
        let kernels = Map::new(3, 3, channels, values(9 * channels, 6));
        let out = depthwise(&input, &kernels);
        for channel in 0..channels {
            // The same as a convolution of that channel alone.
            let alone = Map::new(
                width,
                height,
                1,
                input
                    .data
                    .iter()
                    .skip(channel)
                    .step_by(channels)
                    .copied()
                    .collect(),
            );
            let weights: Vec<f32> = (0..9)
                .map(|k| kernels.data[k * channels + channel])
                .collect();
            let expected = direct(&alone, (1, 1, 3, 1), &weights, &[0.0]);
            let got: Vec<f32> = out
                .data
                .iter()
                .skip(channel)
                .step_by(channels)
                .copied()
                .collect();
            assert_close(&got, &expected.data, 1e-6);
        }
    }
}
