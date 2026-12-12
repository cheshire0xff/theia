//! Statistics and histograms over a whole image (FR-5.3, FR-5.4), reading
//! every pixel as the pixel inspector reads one: through a color
//! description, to linear light in the image's own primaries.
//!
//! Values are in the transfer's units, so the result doesn't depend on SDR
//! white: 1.0 is 80 nits for absolute content (PQ, scRGB) and SDR white
//! for relative content. Multiply by the unit's nits to read nits.
//!
//! A gain-map image is read as its HDR rendition in full, whatever the
//! display shows, so the numbers don't change between displays.

use half::f16;
use rayon::prelude::*;
use theia_core::color::{ColorDescription, Primaries, SDR_LOOK_PEAK_QUANTILE, Transfer};

use crate::{DecodedImage, Samples};

/// The index of luminance in the per-channel arrays, after R, G and B.
pub const LUMINANCE: usize = 3;

/// A scRGB channel below this counts as outside sRGB. Converting a gray
/// between primaries leaves rounding of about 1e-7; this is 0.008 nits for
/// absolute content.
const OUTSIDE_SRGB_TOLERANCE: f32 = 1.0e-4;

/// Pixels per work item.
const CHUNK_PIXELS: usize = 1 << 16;

#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    /// The color the pixels were read as.
    pub color: ColorDescription,
    pub pixels: u64,
    /// Pixels whose R, G and B are all finite: everything below counts only
    /// these.
    pub finite_pixels: u64,
    /// NaN or infinite R, G or B samples. Only floating-point images have
    /// them.
    pub non_finite_samples: u64,
    /// R, G, B and luminance, as linear light in the image's primaries.
    /// NaN when no pixel is finite.
    pub minimum: [f32; 4],
    pub mean: [f32; 4],
    pub maximum: [f32; 4],
    /// Pixels with a channel below zero in scRGB: colors outside sRGB.
    pub outside_srgb: u64,
    /// R, G, B and luminance.
    pub histograms: [Histogram; 4],
    /// Each pixel's mean R, G and B in Rec. 2020 primaries: what drives
    /// Theia's SDR look, whose white is near the top of it (FR-3.8).
    pub mean_rec2020: Histogram,
}

/// Luminance within this share of a level counts as at it, not above it,
/// so content mastered at exactly SDR white isn't reported above it. The
/// histogram's bins are finer than this.
pub const LEVEL_TOLERANCE: f32 = 0.01;

impl Analysis {
    /// The share of finite pixels whose luminance is above `value`, by more
    /// than [`LEVEL_TOLERANCE`].
    pub fn share_above(&self, value: f32) -> f64 {
        self.histograms[LUMINANCE].share_above(value * (1.0 + LEVEL_TOLERANCE))
    }

    /// The light that sets the SDR look's white: the
    /// [`SDR_LOOK_PEAK_QUANTILE`] of each pixel's mean RGB in Rec. 2020, in
    /// the transfer's units. `None` when no pixel is finite.
    pub fn sdr_look_top(&self) -> Option<f32> {
        self.mean_rec2020.quantile(SDR_LOOK_PEAK_QUANTILE)
    }
}

/// Read every pixel of `image` as `color` describes it.
pub fn analyze(image: &DecodedImage, color: &ColorDescription) -> Analysis {
    let reader = Reader::new(color, image);
    let partial = match &image.samples {
        Samples::U8(values) => {
            let tables = reader.tables(256, |code| f32::from(code as u8) / 255.0);
            reader.run(values, &tables, usize::from, |_| true)
        }
        Samples::U16(values) => {
            let tables = reader.tables(65536, |code| f32::from(code as u16) / 65535.0);
            reader.run(values, &tables, usize::from, |_| true)
        }
        Samples::F16(values) => {
            let tables = reader.tables(65536, |bits| f16::from_bits(bits as u16).to_f32());
            reader.run(
                values,
                &tables,
                |value: f16| usize::from(value.to_bits()),
                |value: f16| value.is_finite(),
            )
        }
    };
    partial.finish(
        color.clone(),
        u64::from(image.width) * u64::from(image.height),
    )
}

struct Reader<'a> {
    transfer: &'a Transfer,
    weights: [f32; 3],
    to_scrgb: [[f32; 3]; 3],
    to_rec2020: [[f32; 3]; 3],
    scrgb_weights: [f32; 3],
    /// The image, for its gain map and size.
    image: &'a DecodedImage,
}

impl<'a> Reader<'a> {
    fn new(color: &'a ColorDescription, image: &'a DecodedImage) -> Self {
        Self {
            image,
            transfer: &color.transfer,
            weights: color.luminance_weights(),
            to_scrgb: color.to_scrgb_matrix().to_f32_rows(),
            to_rec2020: Primaries::REC2020
                .to_scrgb_matrix()
                .inverse()
                .expect("Rec. 2020's primaries are independent")
                .multiply(color.to_scrgb_matrix())
                .to_f32_rows(),
            scrgb_weights: Primaries::SRGB
                .luminance_weights()
                .map(|weight| weight as f32),
        }
    }

    /// The transfer's per-channel part for every stored value.
    fn tables(&self, size: usize, value_of: impl Fn(usize) -> f32 + Sync) -> [Vec<f32>; 3] {
        [0, 1, 2].map(|channel| {
            (0..size)
                .into_par_iter()
                .map(|code| self.transfer.decode_channel(channel, value_of(code)))
                .collect()
        })
    }

    fn run<T: Copy + Send + Sync>(
        &self,
        values: &[T],
        tables: &[Vec<f32>; 3],
        index: impl Fn(T) -> usize + Sync,
        is_finite: impl Fn(T) -> bool + Sync,
    ) -> Partial {
        let separable = self.transfer.is_separable();
        let width = self.image.width.max(1) as usize;
        values
            .par_chunks(CHUNK_PIXELS * 4)
            .enumerate()
            .fold(Partial::new, |mut partial, (chunk_index, chunk)| {
                for (offset, pixel) in chunk.as_chunks::<4>().0.iter().enumerate() {
                    let stored = [pixel[0], pixel[1], pixel[2]];
                    let non_finite = stored.iter().filter(|value| !is_finite(**value)).count();
                    if non_finite > 0 {
                        partial.non_finite_samples += non_finite as u64;
                        continue;
                    }
                    let separate = [0, 1, 2].map(|channel| tables[channel][index(stored[channel])]);
                    let linear = if separable {
                        separate
                    } else {
                        self.transfer.combine(separate, self.weights)
                    };
                    let index = chunk_index * CHUNK_PIXELS + offset;
                    let (x, y) = ((index % width) as u32, (index / width) as u32);
                    let linear = match self.image.hdr_pixel_gain(x, y) {
                        Some(gain) => gain.apply(linear),
                        None => linear,
                    };
                    let scrgb = self.to_scrgb.map(|row| dot(row, linear));
                    if scrgb
                        .iter()
                        .any(|channel| *channel < -OUTSIDE_SRGB_TOLERANCE)
                    {
                        partial.outside_srgb += 1;
                    }
                    // As the inspector reads nits: from scRGB.
                    let luminance = dot(self.scrgb_weights, scrgb);
                    let rec2020 = self.to_rec2020.map(|row| dot(row, linear));
                    let mean_rec2020 = (rec2020[0] + rec2020[1] + rec2020[2]) / 3.0;
                    partial.add([linear[0], linear[1], linear[2], luminance], mean_rec2020);
                }
                partial
            })
            .reduce(Partial::new, Partial::merge)
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// What one share of the pixels adds up to.
struct Partial {
    counts: [Vec<u32>; 4],
    mean_rec2020: Vec<u32>,
    minimum: [f32; 4],
    maximum: [f32; 4],
    sum: [f64; 4],
    finite_pixels: u64,
    non_finite_samples: u64,
    outside_srgb: u64,
}

impl Partial {
    fn new() -> Self {
        Self {
            counts: std::array::from_fn(|_| vec![0; BINS]),
            mean_rec2020: vec![0; BINS],
            minimum: [f32::INFINITY; 4],
            maximum: [f32::NEG_INFINITY; 4],
            sum: [0.0; 4],
            finite_pixels: 0,
            non_finite_samples: 0,
            outside_srgb: 0,
        }
    }

    fn add(&mut self, values: [f32; 4], mean_rec2020: f32) {
        self.finite_pixels += 1;
        self.mean_rec2020[bin(mean_rec2020)] += 1;
        for (channel, value) in values.into_iter().enumerate() {
            self.counts[channel][bin(value)] += 1;
            self.minimum[channel] = self.minimum[channel].min(value);
            self.maximum[channel] = self.maximum[channel].max(value);
            self.sum[channel] += f64::from(value);
        }
    }

    fn merge(mut self, other: Self) -> Self {
        for (count, more) in self.mean_rec2020.iter_mut().zip(&other.mean_rec2020) {
            *count += more;
        }
        for channel in 0..4 {
            for (count, more) in self.counts[channel].iter_mut().zip(&other.counts[channel]) {
                *count += more;
            }
            self.minimum[channel] = self.minimum[channel].min(other.minimum[channel]);
            self.maximum[channel] = self.maximum[channel].max(other.maximum[channel]);
            self.sum[channel] += other.sum[channel];
        }
        self.finite_pixels += other.finite_pixels;
        self.non_finite_samples += other.non_finite_samples;
        self.outside_srgb += other.outside_srgb;
        self
    }

    fn finish(self, color: ColorDescription, pixels: u64) -> Analysis {
        let any = self.finite_pixels > 0;
        let or_nan = |value: f32| if any { value } else { f32::NAN };
        let count = self.finite_pixels as f64;
        Analysis {
            color,
            pixels,
            finite_pixels: self.finite_pixels,
            non_finite_samples: self.non_finite_samples,
            minimum: self.minimum.map(or_nan),
            mean: self.sum.map(|sum| or_nan((sum / count) as f32)),
            maximum: self.maximum.map(or_nan),
            outside_srgb: self.outside_srgb,
            histograms: self.counts.map(Histogram::new),
            mean_rec2020: Histogram::new(self.mean_rec2020),
        }
    }
}

/// Bins per doubling, as a power of two.
const SUB_BITS: u32 = 7;
const LOWEST_EXPONENT: i32 = -20;
const HIGHEST_EXPONENT: i32 = 14;
const FINE_BINS: usize = ((HIGHEST_EXPONENT - LOWEST_EXPONENT) as usize) << SUB_BITS;
/// The fine bins, with one below them and one above.
const BINS: usize = FINE_BINS + 2;
const LOWEST_BITS: u32 = ((127 + LOWEST_EXPONENT) as u32) << 23;
const SHIFT: u32 = 23 - SUB_BITS;

/// The lowest value with a bin of its own, about 1e-6.
pub const HISTOGRAM_LOWEST: f32 = f32::from_bits(LOWEST_BITS);
/// The value above the highest bin, 16,384.
pub const HISTOGRAM_HIGHEST: f32 = f32::from_bits(LOWEST_BITS + ((FINE_BINS as u32) << SHIFT));

/// Counts over a log scale: 128 bins per doubling from
/// [`HISTOGRAM_LOWEST`] to [`HISTOGRAM_HIGHEST`], read off the float's
/// bits. Everything lower, zero and negative values included, shares one
/// bin, and everything higher another.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    counts: Vec<u32>,
    /// The counts before each bin, and the total last.
    before: Vec<u64>,
}

fn bin(value: f32) -> usize {
    // NaN lands here too.
    if value.is_nan() || value < HISTOGRAM_LOWEST {
        0
    } else if value >= HISTOGRAM_HIGHEST {
        BINS - 1
    } else {
        ((value.to_bits() - LOWEST_BITS) >> SHIFT) as usize + 1
    }
}

/// The lowest value of fine bin `index`, 1 to `FINE_BINS + 1`.
fn lower_edge(index: usize) -> f32 {
    f32::from_bits(LOWEST_BITS + (((index - 1) as u32) << SHIFT))
}

impl Histogram {
    fn new(counts: Vec<u32>) -> Self {
        let mut before = Vec::with_capacity(counts.len() + 1);
        let mut total = 0u64;
        before.push(0);
        for count in &counts {
            total += u64::from(*count);
            before.push(total);
        }
        Self { counts, before }
    }

    pub fn total(&self) -> u64 {
        self.before[self.counts.len()]
    }

    /// How many values are below `value`, taking those in a bin as spread
    /// evenly across it. Values too low for a bin of their own count as
    /// lower than anything from [`HISTOGRAM_LOWEST`] up.
    pub fn below(&self, value: f32) -> f64 {
        if value.is_nan() || value <= HISTOGRAM_LOWEST {
            return 0.0;
        }
        if value >= HISTOGRAM_HIGHEST {
            return (self.total() - u64::from(self.counts[BINS - 1])) as f64;
        }
        let index = bin(value);
        let lower = lower_edge(index);
        let upper = lower_edge(index + 1);
        let fraction = f64::from((value - lower) / (upper - lower));
        self.before[index] as f64 + f64::from(self.counts[index]) * fraction
    }

    /// How many values lie from `low` to `high`.
    pub fn between(&self, low: f32, high: f32) -> f64 {
        (self.below(high) - self.below(low)).max(0.0)
    }

    /// The value that a `share` of the values (0 to 1) are below, taking
    /// those in a bin as spread evenly across it, as [`Self::below`] does.
    /// Values too low for a bin of their own read as 0, and those too high
    /// as [`HISTOGRAM_HIGHEST`]. `None` when there are no values.
    pub fn quantile(&self, share: f64) -> Option<f32> {
        let total = self.total();
        if total == 0 {
            return None;
        }
        let rank = share.clamp(0.0, 1.0) * total as f64;
        // The first bin whose values reach the rank.
        let index = self.before[1..].partition_point(|&reached| (reached as f64) < rank);
        if index == 0 {
            return Some(0.0);
        }
        if index >= BINS - 1 {
            return Some(HISTOGRAM_HIGHEST);
        }
        let lower = lower_edge(index);
        let upper = lower_edge(index + 1);
        let into = (rank - self.before[index] as f64) / f64::from(self.counts[index]);
        Some(lower + (upper - lower) * into.clamp(0.0, 1.0) as f32)
    }

    /// The share of values above `value`, 0 to 1.
    pub fn share_above(&self, value: f32) -> f64 {
        let total = self.total();
        if total == 0 {
            return 0.0;
        }
        (total as f64 - self.below(value)) / total as f64
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use theia_core::color::{ColorOrigin, SCRGB_WHITE_NITS};

    use super::*;
    use crate::{SourceFormat, SourceInfo};

    fn image(width: u32, height: u32, samples: Samples, color: ColorDescription) -> DecodedImage {
        DecodedImage {
            path: PathBuf::from("test"),
            width,
            height,
            samples,
            color,
            gain_map: None,
            source: SourceInfo::new(SourceFormat::JpegXr, 16),
        }
    }

    fn scrgb() -> ColorDescription {
        ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::Embedded,
        )
    }

    fn halves(values: &[f32]) -> Samples {
        Samples::F16(values.iter().copied().map(f16::from_f32).collect())
    }

    #[test]
    fn bins_cover_their_range_in_order() {
        assert_eq!(bin(0.0), 0);
        assert_eq!(bin(-1.0), 0);
        assert_eq!(bin(f32::NAN), 0);
        assert_eq!(bin(HISTOGRAM_LOWEST), 1);
        assert_eq!(bin(HISTOGRAM_HIGHEST), BINS - 1);
        assert_eq!(HISTOGRAM_HIGHEST, 16_384.0);
        assert_eq!(lower_edge(FINE_BINS + 1), HISTOGRAM_HIGHEST);
        for index in 1..=FINE_BINS {
            let lower = lower_edge(index);
            assert_eq!(bin(lower), index);
            assert_eq!(bin(lower_edge(index + 1).next_down()), index);
        }
    }

    #[test]
    fn counts_nan_and_infinity_and_leaves_them_out() {
        let samples = halves(&[
            1.0,
            2.0,
            3.0,
            1.0, // a finite pixel
            f32::NAN,
            0.5,
            f32::INFINITY,
            1.0, // two bad samples
            -0.25,
            0.5,
            0.5,
            1.0, // outside sRGB
            f32::NEG_INFINITY,
            0.0,
            0.0,
            1.0, // one bad sample
        ]);
        let image = image(4, 1, samples, scrgb());
        let analysis = analyze(&image, &image.color);
        assert_eq!(analysis.non_finite_samples, 3);
        assert_eq!(analysis.finite_pixels, 2);
        assert_eq!(analysis.pixels, 4);
        assert_eq!(analysis.outside_srgb, 1);
        assert_eq!(analysis.minimum[..3], [-0.25, 0.5, 0.5]);
        assert_eq!(analysis.maximum[..3], [1.0, 2.0, 3.0]);
        assert_eq!(analysis.mean[..3], [0.375, 1.25, 1.75]);
        assert!(analysis.mean.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn luminance_matches_the_inspector() {
        let values = [0.2, 0.7, 0.1, 1.0, 12.5, 12.5, 12.5, 1.0];
        let image = image(2, 1, halves(&values), scrgb());
        let analysis = analyze(&image, &image.color);
        for (pixel, expected) in [(0, analysis.minimum), (1, analysis.maximum)] {
            let [r, g, b, _] = image.pixel(pixel, 0).unwrap();
            let nits = image.color.read([r, g, b], 203.0).nits;
            assert!((expected[LUMINANCE] * SCRGB_WHITE_NITS - nits).abs() < 1e-3);
        }
        // 12.5 is 1000 nits: one of two pixels is above 500 nits.
        assert_eq!(analysis.share_above(500.0 / SCRGB_WHITE_NITS), 0.5);
        assert_eq!(analysis.share_above(2000.0 / SCRGB_WHITE_NITS), 0.0);
    }

    #[test]
    fn eight_bit_srgb_reads_relative_light() {
        let samples = Samples::U8(vec![0, 0, 0, 255, 255, 255, 255, 255]);
        let color = ColorDescription::srgb(ColorOrigin::FormatDefault);
        let image = image(2, 1, samples, color.clone());
        let analysis = analyze(&image, &color);
        assert_eq!(analysis.minimum, [0.0; 4]);
        assert!(
            analysis
                .maximum
                .iter()
                .all(|value| (value - 1.0).abs() < 1e-5)
        );
        assert_eq!(analysis.outside_srgb, 0);
        // Black is below every bin; white is SDR white.
        assert_eq!(analysis.share_above(0.5), 0.5);
        assert_eq!(analysis.share_above(1.0), 0.0);
    }

    #[test]
    fn hlg_reads_as_the_inspector_does() {
        let color = ColorDescription::new(Primaries::REC2020, Transfer::Hlg, ColorOrigin::Embedded);
        let codes: [u16; 4] = [52_000, 30_000, 10_000, 65_535];
        let image = image(1, 1, Samples::U16(codes.to_vec()), color.clone());
        let analysis = analyze(&image, &color);
        let [r, g, b, _] = image.pixel(0, 0).unwrap();
        let linear = color.linearize([r, g, b]);
        for channel in 0..3 {
            assert!((analysis.mean[channel] - linear[channel]).abs() < 1e-6);
        }
    }

    #[test]
    fn quantile_reads_below_backwards() {
        let mut counts = vec![0; BINS];
        counts[0] = 10;
        counts[bin(1.0)] = 80;
        counts[bin(100.0)] = 10;
        let histogram = Histogram::new(counts);
        assert_eq!(histogram.quantile(0.05), Some(0.0));
        for share in [0.2, 0.5, 0.85, 0.95, 0.999] {
            let value = histogram.quantile(share).unwrap();
            assert!(
                (histogram.below(value) / 100.0 - share).abs() < 1e-6,
                "{share}"
            );
        }
        assert!((histogram.quantile(0.95).unwrap() / 100.0 - 1.0).abs() < 0.006);
        assert_eq!(Histogram::new(vec![0; BINS]).quantile(0.5), None);
    }

    #[test]
    fn the_sdr_looks_white_reads_mean_rgb_in_rec2020() {
        // 999 dim grey pixels and one at 25 (2,000 nits): the 99.9th
        // percentile is near the grey's top, not the bright pixel.
        let mut values = Vec::new();
        for _ in 0..999 {
            values.extend([0.5, 0.5, 0.5, 1.0]);
        }
        values.extend([25.0, 25.0, 25.0, 1.0]);
        let grey = image(1000, 1, halves(&values), scrgb());
        let top = analyze(&grey, &grey.color).sdr_look_top().unwrap();
        assert!((0.5..0.51).contains(&top), "{top}");
        // A pure sRGB red's mean in Rec. 2020 is a third of its channels'
        // sum there, not of its sRGB ones.
        let red = image(1, 1, halves(&[1.0, 0.0, 0.0, 1.0]), scrgb());
        let top = analyze(&red, &red.color).sdr_look_top().unwrap();
        let rec2020 = (0.627_404 + 0.069_097 + 0.016_391) / 3.0;
        assert!(
            (top / rec2020 - 1.0).abs() < 0.006,
            "{top} against {rec2020}"
        );
    }

    #[test]
    fn histogram_spreads_a_bin_evenly() {
        let mut counts = vec![0; BINS];
        counts[bin(1.0)] = 100;
        let histogram = Histogram::new(counts);
        let upper = lower_edge(bin(1.0) + 1);
        let middle = (1.0 + upper) / 2.0;
        assert!((histogram.below(middle) - 50.0).abs() < 1e-3);
        assert_eq!(histogram.between(0.5, 2.0), 100.0);
        assert_eq!(histogram.share_above(0.5), 1.0);
    }
}
