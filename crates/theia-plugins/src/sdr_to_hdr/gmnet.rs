//! GMNet (Liao et al., "Learning Gain Map for Inverse Tone Mapping", ICLR
//! 2025): a network that predicts an SDR image's gain map, how many times
//! brighter each pixel is in the HDR version, with its real-world weights,
//! learned from phone photos: up to 5 times SDR white.
//!
//! Ported from GMNet's PyTorch code (github.com/qtlark/GMNet,
//! codes/models/modules/GMNet.py, at commit 97e8fab), under its MIT
//! License; see LICENSE-GMNET next to this file. The weights are its
//! checkpoints/G_realworld.pth, as scripts/gmnet_weights.py writes them.
//! It runs as GMNet's own test does: the image at half its size, and a
//! 256 × 256 thumbnail of it.

use std::ops::Range;
use std::sync::LazyLock;

use super::layers::{self, Conv, Map, sigmoid};
use super::resize;
use crate::{Error, Job};

/// The weights, 32-bit floats in the order [`Network::load`] reads them.
static WEIGHTS: &[u8] = include_bytes!("gmnet-realworld.bin");

/// The weights' count, from GMNet's own.
const PARAMETERS: usize = 1_921_827;

/// The most the gain map brightens a pixel by, in stops: the real-world
/// dataset's HDR peak, 1,015 nits, over its SDR white, 203.
pub const PEAK_STOPS: f32 = 2.321_928; // log2(5)

/// The global branch's thumbnail, square.
const THUMBNAIL: usize = 256;
const FEATURES: usize = 64;
const BLOCKS: usize = 5;

/// The rows of its output the network's last layers work out at once. At
/// twice the size of the features and 256 or 64 deep, their maps take 100
/// MB each for a 1536 × 1024 image when whole; a band of 64 rows takes
/// 13 MB, and its rows over at the edges add 1% to the time.
const TAIL_ROWS: usize = 64;

/// The network, built once, on first use.
static NETWORK: LazyLock<Network> = LazyLock::new(|| Network::load(WEIGHTS));

/// Halves the size: a convolution with stride 2, then two more, each
/// followed by ReLU.
struct DownConv([Conv; 3]);

impl DownConv {
    fn run(&self, input: &Map) -> Map {
        let [first, second, third] = &self.0;
        third.run(&second.run(&first.run(input, true), true), true)
    }
}

/// Two convolutions added to their input.
struct Residual {
    conv1: Conv,
    conv2: Conv,
}

fn residuals(blocks: &[Residual], mut x: Map, job: &Job) -> Result<Map, Error> {
    for block in blocks {
        job.check()?;
        let inner = block.conv1.run(&x, true);
        x = block.conv2.run_adding(&inner, x);
    }
    Ok(x)
}

/// Pools the features to size × size, then mixes their channels.
struct Squeeze {
    size: usize,
    convs: [Conv; 3],
}

impl Squeeze {
    fn run(&self, input: &Map) -> Map {
        let [first, second, third] = &self.convs;
        let pooled = layers::adaptive_average(input, self.size);
        third.run(&second.run(&first.run(&pooled, true), true), false)
    }
}

/// GMNet with its attributes' names, which the weights' names follow.
struct Network {
    // The global branch, which reads the thumbnail.
    down1: DownConv,
    down2: DownConv,
    res_y: Vec<Residual>,
    sq_ker: Squeeze,
    sq_chn: Squeeze,
    sq_qmax: Squeeze,
    mask_est: [Conv; 2],
    // The local branch, which reads the image.
    down_x: DownConv,
    res1: Vec<Residual>,
    res2: Vec<Residual>,
    res3: Vec<Residual>,
    upconv: Conv,
    hr_conv: Conv,
    conv_last: Conv,
}

/// Reads the weights in order.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Vec<f32> {
        let (taken, rest) = self.bytes.split_at(count * 4);
        self.bytes = rest;
        taken
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect()
    }

    fn conv(&mut self, inputs: usize, outputs: usize, size: usize, stride: usize) -> Conv {
        let weights = self.take(outputs * inputs * size * size);
        let bias = self.take(outputs);
        Conv::new(inputs, outputs, size, stride, &weights, &bias)
    }

    fn down(&mut self, inputs: usize, outputs: usize) -> DownConv {
        DownConv([
            self.conv(inputs, outputs, 3, 2),
            self.conv(outputs, outputs, 3, 1),
            self.conv(outputs, outputs, 3, 1),
        ])
    }

    fn blocks(&mut self) -> Vec<Residual> {
        (0..BLOCKS)
            .map(|_| Residual {
                conv1: self.conv(FEATURES, FEATURES, 3, 1),
                conv2: self.conv(FEATURES, FEATURES, 3, 1),
            })
            .collect()
    }

    fn squeeze(&mut self, size: usize, outputs: usize) -> Squeeze {
        Squeeze {
            size,
            convs: [
                self.conv(FEATURES, FEATURES * 2, 1, 1),
                self.conv(FEATURES * 2, FEATURES, 1, 1),
                self.conv(FEATURES, outputs, 1, 1),
            ],
        }
    }
}

impl Network {
    /// The network with `weights`, in the order scripts/gmnet_weights.py
    /// writes them: this order.
    fn load(weights: &[u8]) -> Self {
        assert_eq!(weights.len(), PARAMETERS * 4, "GMNet's weights");
        let mut reader = Reader { bytes: weights };
        let network = Self {
            down1: reader.down(3, FEATURES / 4),
            down2: reader.down(FEATURES / 4, FEATURES),
            res_y: reader.blocks(),
            sq_ker: reader.squeeze(3, FEATURES),
            sq_chn: reader.squeeze(1, FEATURES),
            sq_qmax: reader.squeeze(1, 1),
            mask_est: [
                reader.conv(FEATURES, FEATURES, 3, 1),
                reader.conv(FEATURES, 1, 3, 1),
            ],
            down_x: reader.down(3, FEATURES),
            res1: reader.blocks(),
            res2: reader.blocks(),
            res3: reader.blocks(),
            upconv: reader.conv(FEATURES, 4 * FEATURES, 3, 1),
            hr_conv: reader.conv(FEATURES, FEATURES, 3, 1),
            conv_last: reader.conv(FEATURES, 1, 3, 1),
        };
        assert!(reader.bytes.is_empty(), "every weight read");
        network
    }

    /// The gain map of `image`, at half its size, from it and `thumbnail`:
    /// in stops over the peak, so 1 is a gain of 5. Odd sizes come back a
    /// pixel larger.
    fn run(&self, image: &Map, thumbnail: &Map, job: &Job) -> Result<Map, Error> {
        let y = self.down2.run(&self.down1.run(thumbnail));
        let y = residuals(&self.res_y, y, job)?;
        let kernels = self.sq_ker.run(&y);
        let attention = self.sq_chn.run(&y);
        let qmax = self.sq_qmax.run(&y).data[0];

        job.check()?;
        let x = self.down_x.run(image);
        let mut x = residuals(&self.res1, x, job)?;
        // A 3 × 3 kernel per feature, from the thumbnail, makes a mask.
        let mask = layers::depthwise(&x, &kernels);
        job.check()?;
        let mask = self.mask_est[1].run(&self.mask_est[0].run(&mask, true), false);
        for (pixel, mask) in x
            .data
            .as_chunks_mut::<FEATURES>()
            .0
            .iter_mut()
            .zip(&mask.data)
        {
            let mask = sigmoid(*mask);
            for value in pixel {
                *value *= mask;
            }
        }
        let mut x = residuals(&self.res2, x, job)?;
        let attention: Vec<f32> = attention.data.iter().map(|&value| sigmoid(value)).collect();
        for pixel in x.data.as_chunks_mut::<FEATURES>().0 {
            for (value, attention) in pixel.iter_mut().zip(&attention) {
                *value *= attention;
            }
        }
        let x = residuals(&self.res3, x, job)?;
        let mut out = self.tail(&x, job)?;
        for value in &mut out.data {
            *value *= qmax;
        }
        Ok(out)
    }

    /// The last layers: up to twice the size, then two convolutions down
    /// to a value a pixel. They run band by band, each layer on its band
    /// and a row more on each side for the 3 × 3 convolution after it, so
    /// the bands give what the whole map would.
    fn tail(&self, x: &Map, job: &Job) -> Result<Map, Error> {
        let (width, height) = (x.width * 2, x.height * 2);
        let mut out = Map::zeros(width, height, 1);
        for first in (0..height).step_by(TAIL_ROWS) {
            job.check()?;
            // The rows each layer gives, from the last back.
            let wanted = first..(first + TAIL_ROWS).min(height);
            let sharpened = grow(&wanted, height);
            let shuffled = grow(&sharpened, height);
            let upconv = shuffled.start / 2..shuffled.end.div_ceil(2);
            let read = grow(&upconv, x.height);

            let up = self.upconv.run(&x.rows(read.clone()), false);
            let up = up.rows(within(&upconv, &read));
            let mut big = layers::pixel_shuffle(&up);
            drop(up);
            layers::relu_in_place(&mut big.data);
            let doubled = 2 * upconv.start..2 * upconv.end;
            let big = big.rows(within(&shuffled, &doubled));
            let sharp = self.hr_conv.run(&big, true);
            drop(big);
            let sharp = sharp.rows(within(&sharpened, &shuffled));
            let last = self.conv_last.run(&sharp, false);
            let last = last.rows(within(&wanted, &sharpened));
            out.data[wanted.start * width..wanted.end * width].copy_from_slice(&last.data);
        }
        Ok(out)
    }
}

/// `rows` and a row more on each side, within the map's `height`: what a
/// 3 × 3 convolution reads to give `rows`. The rows it gives at the edge
/// of what it reads are wrong but where that is the map's own edge.
fn grow(rows: &Range<usize>, height: usize) -> Range<usize> {
    rows.start.saturating_sub(1)..(rows.end + 1).min(height)
}

/// Where `rows` are in a map of the rows `of`.
fn within(rows: &Range<usize>, of: &Range<usize>) -> Range<usize> {
    rows.start - of.start..rows.end - of.start
}

/// The size GMNet reads an image at: half, rounded as Python rounds,
/// halves to even.
fn half(length: usize) -> usize {
    ((length as f64 / 2.0).round_ties_even() as usize).max(1)
}

/// The gain map of an 8-bit sRGB image, `width` × `height`, three bytes a
/// pixel, row by row: for each pixel, the stops it brightens by in the
/// HDR version, from 0 to [`PEAK_STOPS`].
pub fn stops(pixels: &[u8], width: usize, height: usize, job: &Job) -> Result<Vec<f32>, Error> {
    let normalized = predict(pixels, width, height, job)?;
    job.check()?;
    let full = resize::bilinear(&normalized, width, height);
    Ok(full
        .data
        .into_iter()
        .map(|value| value.clamp(0.0, 1.0) * PEAK_STOPS)
        .collect())
}

/// What GMNet predicts for the image: its gain map at half its size, in
/// stops over the peak.
fn predict(pixels: &[u8], width: usize, height: usize, job: &Job) -> Result<Map, Error> {
    assert_eq!(pixels.len(), width * height * 3, "three bytes a pixel");
    let image = Map::new(
        width,
        height,
        3,
        pixels
            .iter()
            .map(|&value| f32::from(value) / 255.0)
            .collect(),
    );
    let (small_width, small_height) = (half(width), half(height));
    let mut small = resize::bicubic(&image, small_width, small_height);
    let mut thumbnail = resize::bicubic_antialiased(&image, THUMBNAIL, THUMBNAIL);
    drop(image);
    for value in small.data.iter_mut().chain(&mut thumbnail.data) {
        *value = value.clamp(0.0, 1.0);
    }
    job.check()?;
    let normalized = NETWORK.run(&small, &thumbnail, job)?;
    Ok(crop(&normalized, small_width, small_height))
}

/// The top left `width` × `height` of `map`.
fn crop(map: &Map, width: usize, height: usize) -> Map {
    let channels = map.channels;
    let data = (0..height)
        .flat_map(|y| &map.data[y * map.width * channels..][..width * channels])
        .copied()
        .collect();
    Map::new(width, height, channels, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_are_gmnet_s() {
        assert_eq!(WEIGHTS.len(), PARAMETERS * 4);
        assert!((PEAK_STOPS - 5f32.log2()).abs() < 1e-6);
        // Building it reads every weight.
        let network = Network::load(WEIGHTS);
        assert_eq!(network.res3.len(), BLOCKS);
    }

    #[test]
    fn halves_round_as_python_does() {
        assert_eq!(half(1536), 768);
        assert_eq!(half(1023), 512, "511.5 to the even 512");
        assert_eq!(half(1025), 512, "512.5 to the even 512");
        assert_eq!(half(1), 1, "never 0");
        assert_eq!(half(3), 2);
    }

    #[test]
    fn tiny_images_get_a_gain_map_too() {
        let stop = std::sync::atomic::AtomicBool::new(false);
        let job = Job::new(&|_| {}, &stop);
        for (width, height) in [(1, 1), (2, 3), (5, 2)] {
            let pixels = vec![200u8; width * height * 3];
            let stops = stops(&pixels, width, height, &job).unwrap();
            assert_eq!(stops.len(), width * height);
            assert!(stops.iter().all(|&stop| (0.0..=PEAK_STOPS).contains(&stop)));
        }
    }

    /// What GMNet's own PyTorch code predicts for a crop of a test image,
    /// from scripts/gmnet_reference.py.
    #[test]
    fn predicts_what_gmnet_s_own_code_does() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets");
        let image = theia_codecs::load_image_from_path(&assets.join("kodim23.png")).unwrap();
        let (left, top, width, height) = (96, 16, 320, 288);
        let pixels: Vec<u8> = (top..top + height)
            .flat_map(|y| (left..left + width).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let [r, g, b, _] = image.pixel(x as u32, y as u32).unwrap();
                [r, g, b].map(|value| (value * 255.0).round() as u8)
            })
            .collect();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let job = Job::new(&|_| {}, &stop);
        let predicted = predict(&pixels, width, height, &job).unwrap();
        assert_eq!((predicted.width, predicted.height), (160, 144));
        let expected = floats(&std::fs::read(assets.join("gmnet/kodim23-crop.f32")).unwrap());
        let apart = predicted
            .data
            .iter()
            .zip(&expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert_eq!(predicted.data.len(), expected.len());
        // Only rounding apart: 5e-7 here. A gain map value is a 255th.
        assert!(apart < 1e-5, "{apart} apart");
        // GMNet finds highlights in it: the white flowers behind.
        let most = expected.iter().copied().fold(0.0, f32::max);
        assert!(most > 0.5, "the most is {most}");
    }

    fn floats(bytes: &[u8]) -> Vec<f32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect()
    }

    #[test]
    fn it_stops_when_asked() {
        let stop = std::sync::atomic::AtomicBool::new(true);
        let job = Job::new(&|_| {}, &stop);
        assert_eq!(stops(&[0; 12], 2, 2, &job), Err(Error::Stopped));
    }
}
