//! Resizing as PyTorch's `interpolate` does it with `align_corners=False`,
//! as GMNet's test runs it: bicubic for the image at half its size,
//! bicubic with antialiasing (Pillow's filter) for the thumbnail, and
//! bilinear for the gain map back to the image's size. Each resizes the
//! rows first, then the columns, as PyTorch does.

use rayon::prelude::*;

use super::layers::Map;

/// Along one axis: the input positions each output position reads, and
/// their weights, `taps` of each.
struct Axis {
    taps: usize,
    indices: Vec<usize>,
    weights: Vec<f32>,
}

impl Axis {
    fn new(taps: usize) -> Self {
        Self {
            taps,
            indices: Vec::new(),
            weights: Vec::new(),
        }
    }

    /// The next output's inputs and weights; fewer than `taps` are
    /// padded with inputs of weight 0.
    fn push(&mut self, taps: impl IntoIterator<Item = (usize, f32)>) {
        let end = self.indices.len() + self.taps;
        for (index, weight) in taps {
            self.indices.push(index);
            self.weights.push(weight);
        }
        assert!(self.indices.len() <= end, "at most {} taps", self.taps);
        self.indices.resize(end, 0);
        self.weights.resize(end, 0.0);
    }

    fn output(&self, index: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        let at = index * self.taps;
        self.indices[at..at + self.taps]
            .iter()
            .copied()
            .zip(self.weights[at..at + self.taps].iter().copied())
    }
}

/// Keys' cubic, PyTorch's `cubic_convolution1` and `2`: within one
/// pixel and from one to two pixels away.
fn near(x: f32, a: f32) -> f32 {
    ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
}

fn far(x: f32, a: f32) -> f32 {
    ((a * x - 5.0 * a) * x + 8.0 * a) * x - 4.0 * a
}

/// PyTorch's bicubic without antialiasing: four inputs around each
/// output, a = -0.75, positions past the edge read the edge.
fn bicubic_axis(inputs: usize, outputs: usize) -> Axis {
    const A: f32 = -0.75;
    let scale = inputs as f32 / outputs as f32;
    let mut axis = Axis::new(4);
    for index in 0..outputs {
        let real = scale * (index as f32 + 0.5) - 0.5;
        let first = (real.floor() as i64).min(inputs as i64 - 1);
        let t = (real - first as f32).clamp(0.0, 1.0);
        // As PyTorch's get_cubic_upsample_coefficients, to the last bit.
        let rest = 1.0 - t;
        let weights = [
            far(t + 1.0, A),
            near(t, A),
            near(rest, A),
            far(rest + 1.0, A),
        ];
        let indices = (0..4).map(|tap| (first - 1 + tap).clamp(0, inputs as i64 - 1) as usize);
        axis.push(indices.zip(weights));
    }
    axis
}

/// PyTorch's bicubic with antialiasing, Pillow's: a = -0.5, and when it
/// shrinks, the filter widened to the shrink, its weights summing to 1
/// over the inputs that are there.
fn antialiased_axis(inputs: usize, outputs: usize) -> Axis {
    const A: f32 = -0.5;
    let filter = |x: f32| {
        let x = x.abs();
        if x < 1.0 {
            near(x, A)
        } else if x < 2.0 {
            far(x, A)
        } else {
            0.0
        }
    };
    let scale = inputs as f32 / outputs as f32;
    let (support, inverse) = if scale >= 1.0 {
        (2.0 * scale, 1.0 / scale)
    } else {
        (2.0, 1.0)
    };
    let taps = support.ceil() as usize * 2 + 1;
    let mut axis = Axis::new(taps);
    for index in 0..outputs {
        let center = scale * (index as f32 + 0.5);
        // As C++ casts: toward zero.
        let first = ((center - support + 0.5) as i64).max(0) as usize;
        let last = ((center + support + 0.5) as i64).min(inputs as i64) as usize;
        let count = last.saturating_sub(first).min(taps);
        let mut weights: Vec<f32> = (0..count)
            .map(|tap| filter(((tap + first) as f32 - center + 0.5) * inverse))
            .collect();
        let total: f32 = weights.iter().sum();
        if total != 0.0 {
            for weight in &mut weights {
                *weight /= total;
            }
        }
        axis.push((first..first + count).zip(weights));
    }
    axis
}

/// PyTorch's bilinear: the two inputs around each output, positions
/// before the first read the first.
fn bilinear_axis(inputs: usize, outputs: usize) -> Axis {
    let mut axis = Axis::new(2);
    let scale = inputs as f32 / outputs as f32;
    for index in 0..outputs {
        if inputs == outputs {
            axis.push([(index, 1.0)]);
            continue;
        }
        let real = (scale * (index as f32 + 0.5) - 0.5).max(0.0);
        let first = (real.floor() as usize).min(inputs - 1);
        let lambda = (real - first as f32).clamp(0.0, 1.0);
        let second = if first < inputs - 1 { first + 1 } else { first };
        axis.push([(first, 1.0 - lambda), (second, lambda)]);
    }
    axis
}

/// `input` resized by `rows`, along each row, then by `columns`, along
/// each column.
fn separable(input: &Map, width: usize, height: usize, rows: &Axis, columns: &Axis) -> Map {
    let channels = input.channels;
    let mut wide = Map::zeros(width, input.height, channels);
    wide.data
        .par_chunks_mut(width * channels)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, pixel) in row.chunks_exact_mut(channels).enumerate() {
                for (tap, (source, weight)) in rows.output(x).enumerate() {
                    let source = input.pixel(source, y);
                    for (value, source) in pixel.iter_mut().zip(source) {
                        if tap == 0 {
                            *value = source * weight;
                        } else {
                            *value += source * weight;
                        }
                    }
                }
            }
        });
    let mut out = Map::zeros(width, height, channels);
    out.data
        .par_chunks_mut(width * channels)
        .enumerate()
        .for_each(|(y, row)| {
            for (tap, (source, weight)) in columns.output(y).enumerate() {
                let source = &wide.data[source * width * channels..][..width * channels];
                for (value, source) in row.iter_mut().zip(source) {
                    if tap == 0 {
                        *value = source * weight;
                    } else {
                        *value += source * weight;
                    }
                }
            }
        });
    out
}

/// `input` at `width` × `height` by PyTorch's bicubic, without
/// antialiasing, as GMNet's test shrinks the image for the network.
pub(super) fn bicubic(input: &Map, width: usize, height: usize) -> Map {
    let rows = bicubic_axis(input.width, width);
    let columns = bicubic_axis(input.height, height);
    separable(input, width, height, &rows, &columns)
}

/// `input` at `width` × `height` by PyTorch's bicubic with antialiasing.
pub(super) fn bicubic_antialiased(input: &Map, width: usize, height: usize) -> Map {
    let rows = antialiased_axis(input.width, width);
    let columns = antialiased_axis(input.height, height);
    separable(input, width, height, &rows, &columns)
}

/// `input` at `width` × `height` by PyTorch's bilinear.
pub(super) fn bilinear(input: &Map, width: usize, height: usize) -> Map {
    let rows = bilinear_axis(input.width, width);
    let columns = bilinear_axis(input.height, height);
    separable(input, width, height, &rows, &columns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_output_s_weights_add_up_to_one() {
        for (inputs, outputs) in [
            (23, 12),
            (17, 8),
            (1536, 768),
            (5, 13),
            (300, 256),
            (100, 256),
            (1, 3),
            (3, 1),
        ] {
            for axis in [
                bicubic_axis(inputs, outputs),
                antialiased_axis(inputs, outputs),
                bilinear_axis(inputs, outputs),
            ] {
                for index in 0..outputs {
                    let sum: f32 = axis.output(index).map(|(_, weight)| weight).sum();
                    assert!((sum - 1.0).abs() < 1e-5, "{inputs} to {outputs}: {sum}");
                    assert!(axis.output(index).all(|(source, _)| source < inputs));
                }
            }
        }
    }

    /// PyTorch's resizes of the same made-up image, from
    /// scripts/gmnet_reference.py.
    #[test]
    fn resizes_match_pytorch_s() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets/gmnet/resize.f32");
        let bytes = std::fs::read(path).unwrap();
        let expected: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect();
        let (width, height) = (23, 17);
        let data = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| (0..3).map(move |c| (x, y, c))))
            .map(|(x, y, c)| ((x * 7 + y * 13 + c * 5) % 17) as f32 / 16.0)
            .collect();
        let image = Map::new(width, height, 3, data);
        let mut at = 0;
        for (name, out) in [
            ("bicubic", bicubic(&image, 12, 8)),
            ("smaller antialiased", bicubic_antialiased(&image, 9, 7)),
            ("larger antialiased", bicubic_antialiased(&image, 29, 21)),
            ("bilinear", bilinear(&image, 37, 29)),
        ] {
            let want = &expected[at..at + out.data.len()];
            at += out.data.len();
            let apart = out
                .data
                .iter()
                .zip(want)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(apart < 1e-6, "{name}: {apart} apart");
        }
        assert_eq!(at, expected.len(), "every resize checked");
    }

    #[test]
    fn halving_reads_four_pixels_around_each_pair() {
        // Each output sits between two inputs: t = 0.5.
        let axis = bicubic_axis(8, 4);
        let taps: Vec<(usize, f32)> = axis.output(1).collect();
        assert_eq!(
            taps,
            [(1, -0.093_75), (2, 0.593_75), (3, 0.593_75), (4, -0.093_75)]
        );
        // At the edge, the first input stands in for the one before it.
        assert_eq!(axis.output(0).next(), Some((0, -0.093_75)));
    }
}
