//! How different a copy looks from its original, over the whole image
//! (FR-6.4): the map and the numbers of Difference in the compare view
//! (docs/design/README.md, Difference in Compare).
//!
//! Both images are read as light in nits, a gain-map image as its HDR
//! rendition in full. Each pixel is averaged with its neighbors, 3 by 3,
//! before the two are compared: a conversion changes the noise of single
//! pixels, which nobody sees.

use std::ops::Range;

use rayon::prelude::*;
use theia_core::color::{
    BRIGHTEST_NITS, ColorDescription, DifferenceStep, Itp, MAP_NOTHING, Primaries,
    STRAY_LIGHT_NITS, comparable, map_pixel, map_together, pq_inverse_eotf,
};

use crate::DecodedImage;
use crate::light::{LightReader, dot};
use crate::thumbnail::{covered, thumbnail_size};

/// Rows per work item.
const BAND: usize = 16;

/// A copy and the original it is compared with.
#[derive(Clone, Copy, Debug)]
pub struct Pair<'a> {
    pub copy: &'a DecodedImage,
    pub original: &'a DecodedImage,
    /// The original's pixel, right and down, that the copy's first one lies
    /// on: 0 and 0 unless the images are aligned by hand.
    pub shift: [i32; 2],
    /// The white of images whose light is relative to it, in nits.
    pub sdr_white_nits: f32,
}

/// How different a copy is, over the pixels that its original has too.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Difference {
    /// How many of the pixels are in each step, in the order of
    /// [`DifferenceStep::ALL`].
    pub steps: [u64; 5],
    /// ΔE ITP: the mean over the pixels, and the most.
    pub average: f32,
    pub strongest: f32,
}

impl Difference {
    /// The share of the pixels that is clearly different, 0 to 1.
    pub fn clear_share(&self) -> f64 {
        let pixels: u64 = self.steps.iter().sum();
        if pixels == 0 {
            return 0.0;
        }
        let clear: u64 = DifferenceStep::ALL
            .iter()
            .zip(self.steps)
            .filter(|(step, _)| step.is_clear())
            .map(|(_, pixels)| pixels)
            .sum();
        clear as f64 / pixels as f64
    }
}

/// Where a copy is different: two bytes for each of its pixels, rows top to
/// bottom, as [`map_pixel`] gives them.
#[derive(Clone, Debug, PartialEq)]
pub struct DifferenceMap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 2]>,
}

impl DifferenceMap {
    /// A copy no larger than `max`, sized as a thumbnail is, which looks as
    /// the map does shrunk: for a preview, which would otherwise read
    /// thousands of the map's pixels for each of its own.
    pub fn small(&self, max: [u32; 2]) -> Self {
        let [width, height] = thumbnail_size([self.width, self.height], max);
        let row = |row: u32| {
            (0..width).map(move |column| {
                let columns = covered(column, width, self.width);
                let rows = covered(row, height, self.height).map(|y| y * self.width as usize);
                let pixels =
                    rows.flat_map(|row| &self.pixels[row + columns.start..row + columns.end]);
                map_together(pixels.copied())
            })
        };
        Self {
            width,
            height,
            pixels: (0..height).into_par_iter().flat_map_iter(row).collect(),
        }
    }
}

impl Pair<'_> {
    /// Compare every pixel.
    pub fn measure(&self) -> (Difference, DifferenceMap) {
        let columns = overlap(self.copy.width, self.original.width, self.shift[0]);
        let rows = overlap(self.copy.height, self.original.height, self.shift[1]);
        let width = self.copy.width as usize;
        let mut pixels = vec![MAP_NOTHING; width * self.copy.height as usize];
        let copy = Light::new(self.copy, self.sdr_white_nits);
        let original = Light::new(self.original, self.sdr_white_nits);
        let pq = PqTable::new();
        let luminance = Primaries::REC2020
            .luminance_weights()
            .map(|weight| weight as f32);
        let sums = pixels
            .par_chunks_mut((width * BAND).max(1))
            .enumerate()
            .map(|(band, pixels)| {
                let first = band * BAND;
                let last = first + pixels.len() / width;
                let mut sums = Sums::default();
                let compared = rows.start.max(first)..rows.end.min(last);
                if columns.is_empty() || compared.is_empty() {
                    return sums;
                }
                // The rows, and the ones above and below them.
                let near = compared.start.saturating_sub(1).max(rows.start)
                    ..(compared.end + 1).min(rows.end);
                let copy = Rows::read(&copy, columns.clone(), near.clone(), [0, 0]);
                let original = Rows::read(&original, columns.clone(), near.clone(), self.shift);
                let mut averages = [Vec::new(), Vec::new()];
                for y in compared {
                    let row = y - near.start;
                    copy.average(row, &mut averages[0]);
                    original.average(row, &mut averages[1]);
                    let pixels = &mut pixels[(y - first) * width..][columns.clone()];
                    for (x, pixel) in pixels.iter_mut().enumerate() {
                        let [one, other] = [averages[0][x], averages[1][x]]
                            .map(|nits| Itp::with_pq(nits, |nits| pq.code(nits)));
                        let difference = one.difference(other);
                        *pixel = map_pixel(difference, dot(luminance, copy.row(row)[x]));
                        sums.add(difference);
                    }
                }
                sums
            })
            .reduce(Sums::default, Sums::merge);
        (
            sums.finish(),
            DifferenceMap {
                width: self.copy.width,
                height: self.copy.height,
                pixels,
            },
        )
    }

    /// ΔE ITP at one of the copy's pixels, as [`Self::measure`] finds it, or
    /// `None` where the original has no pixel.
    pub fn at(&self, [x, y]: [u32; 2]) -> Option<f32> {
        let columns = overlap(self.copy.width, self.original.width, self.shift[0]);
        let rows = overlap(self.copy.height, self.original.height, self.shift[1]);
        let (x, y) = (x as usize, y as usize);
        if !columns.contains(&x) || !rows.contains(&y) {
            return None;
        }
        let around = |at: usize, all: &Range<usize>| {
            at.saturating_sub(1).max(all.start)..(at + 2).min(all.end)
        };
        let average = |image: &DecodedImage, shift: [i32; 2]| {
            let to_nits = to_nits(&image.color, self.sdr_white_nits);
            let mut sum = [0.0; 3];
            let mut count = 0.0;
            for y in around(y, &rows) {
                for x in around(x, &columns) {
                    let [x, y] = shifted([x, y], shift);
                    let [r, g, b, _] = image.pixel(x, y)?;
                    let gain = image.hdr_pixel_gain(x, y);
                    let light = image.color.linearize_with_gain([r, g, b], gain);
                    let nits = to_nits.map(|row| comparable(dot(row, light)));
                    for channel in 0..3 {
                        sum[channel] += nits[channel];
                    }
                    count += 1.0;
                }
            }
            Some(sum.map(|channel| channel / count))
        };
        let copy = average(self.copy, [0, 0])?;
        let original = average(self.original, self.shift)?;
        Some(Itp::new(copy).difference(Itp::new(original)))
    }
}

/// The copy's columns, or its rows, that the original has too. `shift` is
/// the original's column that the copy's first one lies on.
fn overlap(copy: u32, original: u32, shift: i32) -> Range<usize> {
    let [copy, original, shift] = [i64::from(copy), i64::from(original), i64::from(shift)];
    let start = (-shift).clamp(0, copy);
    let end = (original - shift).clamp(start, copy);
    start as usize..end as usize
}

/// The original's pixel that the copy's pixel at `at`, within the overlap,
/// lies on.
fn shifted(at: [usize; 2], shift: [i32; 2]) -> [u32; 2] {
    std::array::from_fn(|axis| (at[axis] as i64 + i64::from(shift[axis])) as u32)
}

/// The matrix from an image's linear light, in its own primaries, to nits
/// in Rec. 2020 primaries.
fn to_nits(color: &ColorDescription, sdr_white_nits: f32) -> [[f32; 3]; 3] {
    let unit = color.luminance().unit_nits(sdr_white_nits);
    Primaries::REC2020
        .to_scrgb_matrix()
        .inverse()
        .expect("Rec. 2020's primaries are independent")
        .multiply(color.to_scrgb_matrix())
        .to_f32_rows()
        .map(|row| row.map(|value| value * unit))
}

/// An image's light, in nits, as two images are compared.
struct Light<'a> {
    reader: LightReader<'a>,
    to_nits: [[f32; 3]; 3],
}

impl<'a> Light<'a> {
    fn new(image: &'a DecodedImage, sdr_white_nits: f32) -> Self {
        Self {
            reader: LightReader::new(image, &image.color),
            to_nits: to_nits(&image.color, sdr_white_nits),
        }
    }

    fn read(&self, [x, y]: [u32; 2]) -> [f32; 3] {
        let (light, _) = self.reader.read(x, y);
        self.to_nits.map(|row| comparable(dot(row, light)))
    }
}

/// Some rows of an image's light.
struct Rows {
    width: usize,
    light: Vec<[f32; 3]>,
}

impl Rows {
    /// The light of the copy's `columns` and `rows`, or of the original's
    /// pixels they lie on.
    fn read(light: &Light<'_>, columns: Range<usize>, rows: Range<usize>, shift: [i32; 2]) -> Self {
        Self {
            width: columns.len(),
            light: rows
                .flat_map(|y| {
                    columns
                        .clone()
                        .map(move |x| light.read(shifted([x, y], shift)))
                })
                .collect(),
        }
    }

    fn row(&self, row: usize) -> &[[f32; 3]] {
        &self.light[row * self.width..][..self.width]
    }

    /// A row with each pixel averaged with its neighbors, 3 by 3, or with
    /// those there are at an edge.
    fn average(&self, row: usize, average: &mut Vec<[f32; 3]>) {
        let near = row.saturating_sub(1)..(row + 2).min(self.light.len() / self.width);
        let rows = near.len();
        let mut columns = vec![[0.0; 3]; self.width];
        for row in near {
            for (column, light) in columns.iter_mut().zip(self.row(row)) {
                for channel in 0..3 {
                    column[channel] += light[channel];
                }
            }
        }
        average.clear();
        average.extend((0..self.width).map(|x| {
            let near = &columns[x.saturating_sub(1)..(x + 2).min(self.width)];
            let count = (near.len() * rows) as f32;
            [0, 1, 2].map(|channel| near.iter().map(|column| column[channel]).sum::<f32>() / count)
        }));
    }
}

/// PQ codes to look up, as working one out takes most of the time: a
/// 3840 × 2160 pair needs 50 million. The table has 256 a doubling, from
/// [`STRAY_LIGHT_NITS`], which every light has at least, to beyond
/// [`BRIGHTEST_NITS`], and codes between them are read off a straight line.
/// That moves ΔE ITP by a thousandth at most.
struct PqTable {
    codes: Vec<f32>,
}

impl PqTable {
    /// The bits of a float below those that number the table's entries.
    const SHIFT: u32 = 23 - 8;
    const FIRST: u32 = STRAY_LIGHT_NITS.to_bits() >> Self::SHIFT;
    const LAST: u32 = (2.0 * BRIGHTEST_NITS).to_bits() >> Self::SHIFT;

    fn new() -> Self {
        Self {
            codes: (Self::FIRST..=Self::LAST)
                .map(|entry| f32::from_bits(entry << Self::SHIFT))
                .map(|nits| pq_inverse_eotf(nits / BRIGHTEST_NITS))
                .collect(),
        }
    }

    /// The PQ code of a light in nits.
    fn code(&self, nits: f32) -> f32 {
        let bits = nits.max(STRAY_LIGHT_NITS).to_bits();
        let entry = ((bits >> Self::SHIFT) - Self::FIRST) as usize;
        let above = (bits & ((1 << Self::SHIFT) - 1)) as f32 / (1 << Self::SHIFT) as f32;
        let (low, high) = (self.codes[entry], self.codes[entry + 1]);
        low + (high - low) * above
    }
}

/// What some of the pixels add up to.
#[derive(Clone, Copy, Default)]
struct Sums {
    steps: [u64; 5],
    sum: f64,
    strongest: f32,
}

impl Sums {
    fn add(&mut self, difference: f32) {
        self.steps[DifferenceStep::of(difference) as usize] += 1;
        self.sum += f64::from(difference);
        self.strongest = self.strongest.max(difference);
    }

    fn merge(mut self, other: Self) -> Self {
        for (count, more) in self.steps.iter_mut().zip(other.steps) {
            *count += more;
        }
        self.sum += other.sum;
        self.strongest = self.strongest.max(other.strongest);
        self
    }

    fn finish(self) -> Difference {
        let pixels: u64 = self.steps.iter().sum();
        Difference {
            steps: self.steps,
            average: (self.sum / pixels.max(1) as f64) as f32,
            strongest: self.strongest,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use half::f16;
    use theia_core::color::{
        ColorOrigin, GainMapParams, MAP_DOUBLING, MAP_ONE, SCRGB_WHITE_NITS, Transfer, map_light,
    };

    use super::*;
    use crate::{GainMap, GainMapMetadata, Samples, SourceFormat, SourceInfo};

    fn image(size: [u32; 2], samples: Samples, color: ColorDescription) -> DecodedImage {
        DecodedImage {
            path: PathBuf::from("test"),
            width: size[0],
            height: size[1],
            samples,
            color,
            gain_map: None,
            source: SourceInfo::new(SourceFormat::JpegXr, 16),
        }
    }

    /// Gray scRGB light, `nits(x, y)` at each pixel.
    fn gray(size: [u32; 2], nits: impl Fn(u32, u32) -> f32) -> DecodedImage {
        let mut samples = Vec::new();
        for y in 0..size[1] {
            for x in 0..size[0] {
                let value = f16::from_f32(nits(x, y) / SCRGB_WHITE_NITS);
                samples.extend([value, value, value, f16::ONE]);
            }
        }
        let scrgb = ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::FormatDefault,
        );
        image(size, Samples::F16(samples), scrgb)
    }

    fn pair<'a>(copy: &'a DecodedImage, original: &'a DecodedImage) -> Pair<'a> {
        Pair {
            copy,
            original,
            shift: [0, 0],
            sdr_white_nits: 203.0,
        }
    }

    /// The step of a map's pixel, or `None` where nothing is compared.
    fn step(pixel: [u8; 2]) -> Option<DifferenceStep> {
        let difference = ((f32::from(pixel[1]) - MAP_ONE) / MAP_DOUBLING).exp2();
        (pixel != MAP_NOTHING).then(|| DifferenceStep::of(difference))
    }

    /// [`Pair::at`], which reads single pixels, gives what the map holds.
    fn check_every_pixel(pair: &Pair<'_>) {
        let (_, map) = pair.measure();
        for y in 0..map.height {
            for x in 0..map.width {
                let pixel = map.pixels[(y * map.width + x) as usize];
                let at = pair.at([x, y]).map(DifferenceStep::of);
                assert_eq!(at, step(pixel), "at {x}, {y}");
            }
        }
        assert_eq!(pair.at([map.width, 0]), None);
    }

    /// ΔE ITP by the table and by the curve itself, over colors of every
    /// brightness.
    #[test]
    fn the_pq_table_follows_the_curve() {
        let table = PqTable::new();
        let mut nits = 0.0;
        while nits <= BRIGHTEST_NITS {
            let one = [nits, nits * 0.8, nits * 0.3];
            let other = [nits * 0.4, nits * 0.9, nits];
            let [by_table, by_curve] = [
                [one, other].map(|light| Itp::with_pq(light, |nits| table.code(nits))),
                [one, other].map(Itp::new),
            ]
            .map(|[one, other]| one.difference(other));
            assert!(
                (by_table - by_curve).abs() < 0.02 + by_curve / 1000.0,
                "{nits} nits: {by_table} against {by_curve}"
            );
            nits = nits * 1.003 + 0.001;
        }
    }

    #[test]
    fn the_same_picture_has_no_difference() {
        let picture = gray([40, 40], |x, y| (x * y) as f32);
        let (difference, map) = pair(&picture, &picture).measure();
        assert_eq!(difference.steps, [1600, 0, 0, 0, 0]);
        assert_eq!([difference.average, difference.strongest], [0.0; 2]);
        assert_eq!(difference.clear_share(), 0.0);
        // The map shows the picture: lighter where it is.
        assert_eq!(map.pixels[0], [1, 0]);
        assert!(map.pixels[1599][0] > map.pixels[820][0]);
    }

    /// A changed pixel is spread over its neighbors: nine pixels, or six at
    /// an edge and four in a corner.
    #[test]
    fn a_pixel_is_averaged_with_its_neighbors() {
        let original = gray([20, 40], |_, _| 100.0);
        for (at, pixels) in [([9, 17], 9), ([0, 17], 6), ([19, 39], 4)] {
            let copy = gray([20, 40], |x, y| if [x, y] == at { 400.0 } else { 100.0 });
            let pair = pair(&copy, &original);
            let (difference, map) = pair.measure();
            assert_eq!(difference.steps[0], 800 - pixels, "{at:?}");
            let same = Some(DifferenceStep::Same);
            let changed = map.pixels.iter().filter(|pixel| step(**pixel) != same);
            assert_eq!(changed.count() as u64, pixels, "{at:?}");
            check_every_pixel(&pair);
        }
    }

    /// Moved by hand to line up, only what both images have counts.
    #[test]
    fn a_moved_copy_is_compared_where_both_have_pixels() {
        let picture = |x: u32, y: u32| 10.0 + ((x * 7 + y * 13) % 50) as f32 * 8.0;
        // The copy starts at the original's column 4, and 3 rows above it.
        let original = gray([30, 20], |x, y| picture(x, y + 3));
        let copy = gray([30, 20], |x, y| picture(x + 4, y));
        let moved = Pair {
            shift: [4, -3],
            ..pair(&copy, &original)
        };
        let (difference, map) = moved.measure();
        assert_eq!(difference.steps, [26 * 17, 0, 0, 0, 0]);
        for (at, pixel) in map.pixels.iter().enumerate() {
            let (x, y) = (at % 30, at / 30);
            assert_eq!(*pixel == MAP_NOTHING, x >= 26 || y < 3, "at {x}, {y}");
        }
        check_every_pixel(&moved);

        let apart = Pair {
            shift: [0, 5000],
            ..moved
        };
        let (nothing, map) = apart.measure();
        assert_eq!(nothing, Difference::default());
        assert_eq!(nothing.clear_share(), 0.0);
        assert!(map.pixels.iter().all(|pixel| *pixel == MAP_NOTHING));
    }

    /// Every way an image can hold light reads as that light. Relative
    /// light does at the white it was made for, and only there.
    #[test]
    fn one_light_in_every_kind_of_file_is_the_same() {
        let size = [16, 8];
        let nits = |x: u32| 1.0 + x as f32 * 12.0;
        let original = gray(size, |x, _| nits(x));
        let values = |code: &dyn Fn(f32) -> f32| -> Vec<f32> {
            (0..size[0] * size[1])
                .flat_map(|at| {
                    let code = code(nits(at % size[0]));
                    [code, code, code, 1.0]
                })
                .collect()
        };
        let sixteen = |values: Vec<f32>| {
            Samples::U16(
                values
                    .iter()
                    .map(|value| (value * 65535.0) as u16)
                    .collect(),
            )
        };
        let color =
            |primaries, transfer| ColorDescription::new(primaries, transfer, ColorOrigin::Embedded);

        let pq = image(
            size,
            sixteen(values(&|nits| pq_inverse_eotf(nits / 10_000.0))),
            color(Primaries::REC2020, Transfer::Pq),
        );
        let gamma = image(
            size,
            sixteen(values(&|nits| (nits / 203.0).powf(1.0 / 2.2))),
            color(Primaries::DISPLAY_P3, Transfer::Gamma(2.2)),
        );
        // An SDR base at an eighth of the light, and three stops of gain.
        let mut mapped = image(
            size,
            sixteen(values(&|nits| (nits / 203.0 / 8.0).powf(1.0 / 2.2))),
            color(Primaries::SRGB, Transfer::Gamma(2.2)),
        );
        mapped.gain_map = Some(GainMap {
            width: 2,
            height: 2,
            channels: 1,
            samples: vec![255; 4],
            params: GainMapParams {
                min_stops: [0.0; 3],
                max_stops: [3.0; 3],
                gamma: [1.0; 3],
                offset_base: [0.0; 3],
                offset_alternate: [0.0; 3],
                base_headroom: 0.0,
                alternate_headroom: 3.0,
            },
            metadata: GainMapMetadata::Iso,
        });
        for (name, copy, relative) in [
            ("PQ", &pq, false),
            ("gamma", &gamma, true),
            ("gain map", &mapped, true),
        ] {
            let pair = pair(copy, &original);
            let (difference, _) = pair.measure();
            assert_eq!(difference.steps[0], 128, "{name}: {difference:?}");
            check_every_pixel(&pair);
            let dimmer = Pair {
                sdr_white_nits: 80.0,
                ..pair
            };
            let (difference, _) = dimmer.measure();
            assert_eq!(difference.clear_share() > 0.5, relative, "{name}");
        }
    }

    /// HLG's system gamma mixes the channels, and the pass and the pointer
    /// both apply it.
    #[test]
    fn hlg_reads_alike_at_the_pointer() {
        let original = gray([16, 4], |_, _| 100.0);
        let codes = (0..16 * 4)
            .flat_map(|at| [at * 900, 30_000, 60_000 - at * 700, 65_535])
            .collect();
        let hlg = ColorDescription::new(Primaries::REC2020, Transfer::Hlg, ColorOrigin::Embedded);
        let copy = image([16, 4], Samples::U16(codes), hlg);
        check_every_pixel(&pair(&copy, &original));
    }

    /// NaN is black and infinity the brightest light, and neither spoils
    /// the average.
    #[test]
    fn broken_floats_still_compare() {
        let odd = |odd: f32| {
            gray([12, 12], move |x, y| match [x, y] {
                [3, 3] => odd,
                [8, 8] => -5.0,
                _ => 50.0,
            })
        };
        let black = gray([12, 12], |x, y| match [x, y] {
            [3, 3] | [8, 8] => 0.0,
            _ => 50.0,
        });
        let brightest = gray([12, 12], |x, y| match [x, y] {
            [3, 3] => 10_000.0,
            [8, 8] => 0.0,
            _ => 50.0,
        });
        for (odd, same) in [(odd(f32::NAN), &black), (odd(f32::INFINITY), &brightest)] {
            let (difference, _) = pair(&odd, same).measure();
            assert_eq!(difference.steps[0], 144);
            assert!(difference.average.is_finite());
            let (difference, _) = pair(&gray([12, 12], |_, _| 50.0), &odd).measure();
            assert_eq!(difference.steps[0], 144 - 18);
        }
    }

    /// A preview's map looks as the whole one does shrunk to its size.
    #[test]
    fn a_small_copy_looks_as_the_map_does_shrunk() {
        let original = gray([60, 40], |x, _| 50.0 + x as f32);
        let copy = gray([60, 40], |x, y| {
            let spot = [x / 6, y / 4] == [7, 2] || y > 30;
            50.0 + x as f32 + if spot { (x * y) as f32 } else { 0.0 }
        });
        let moved = Pair {
            shift: [12, 0],
            ..pair(&copy, &original)
        };
        let (_, map) = moved.measure();
        let small = map.small([10, 10]);
        assert_eq!([small.width, small.height], [10, 7]);
        assert_eq!(small.pixels.len(), 70);
        for row in 0..7 {
            for column in 0..10 {
                let pixel = small.pixels[(row * 10 + column) as usize];
                let covered: Vec<_> = (row * 40 / 7..(row + 1) * 40 / 7)
                    .flat_map(|y| (column * 6..(column + 1) * 6).map(move |x| y * 60 + x))
                    .map(|at| (map.pixels[at as usize], 1.0))
                    .collect();
                let step = |light: Option<[f32; 3]>| light.map(|[r, g, b]| r == g && g == b);
                let [one, all] = [map_light(&[(pixel, 1.0)]), map_light(&covered)];
                assert_eq!(step(one), step(all), "{column}, {row}");
                // The last two columns are past the original's edge.
                assert_eq!(pixel == MAP_NOTHING, column >= 8, "{column}, {row}");
            }
        }
        // One that is small already stays as it is.
        assert_eq!(map.small([60, 40]), map);
        assert_eq!(map.small([512, 288]), map);
    }

    #[test]
    fn the_share_counts_from_clear_up() {
        let difference = Difference {
            steps: [50, 34, 10, 5, 1],
            ..Difference::default()
        };
        assert_eq!(difference.clear_share(), 0.16);
    }
}
