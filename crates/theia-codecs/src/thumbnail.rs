//! Thumbnails for the library grid. An image is averaged down in linear
//! light, then stored as 10-bit PQ in Rec.2020 primaries, packed as
//! RGB10A2: four bytes a pixel that keep the whole HDR range, and a texture
//! format GPUs sample directly. See docs/ARCHITECTURE.md, Caches.

use std::ops::Range;

use rayon::prelude::*;
use theia_core::color::{
    ColorDescription, Luminance, Primaries, SCRGB_WHITE_NITS, pq_inverse_eotf,
};

use crate::decoder::DecodedImage;
use crate::light::{LightReader, dot};

/// The largest thumbnail: a 16:9 tile's cell at about 1.5 times its widest.
pub const THUMBNAIL_MAX: [u32; 2] = [512, 288];

/// Where relative content's white is stored, in nits. Drawing a relative
/// thumbnail moves it to the viewer's SDR white.
pub const RELATIVE_WHITE_NITS: f32 = 203.0;

/// An image's thumbnail and what the library needs to know about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    /// Rows top to bottom. Each pixel has red in its low 10 bits, then green
    /// and blue, and alpha in the top 2: PQ code values in Rec.2020.
    pub pixels: Vec<u32>,
    /// The brightest pixel's luminance, as the statistics measure it: nits
    /// for absolute content, a share of SDR white for relative content.
    pub peak: f32,
    /// Whether the image's light is relative to SDR white.
    pub relative: bool,
}

impl Thumbnail {
    /// The brightest pixel in nits, at `sdr_white_nits` for relative
    /// content.
    pub fn peak_nits(&self, sdr_white_nits: f32) -> f32 {
        if self.relative {
            self.peak * sdr_white_nits
        } else {
            self.peak
        }
    }
}

/// The size a `size` image is shown at within `max`: as large as fits,
/// never enlarged, at least one pixel each way.
pub fn thumbnail_size(size: [u32; 2], max: [u32; 2]) -> [u32; 2] {
    let scale = (max[0] as f64 / size[0].max(1) as f64)
        .min(max[1] as f64 / size[1].max(1) as f64)
        .min(1.0);
    size.map(|side| ((side as f64 * scale).round() as u32).max(1))
}

/// The rows, or the columns, of an image `whole` high or wide that one of
/// the `small` ones of its thumbnail stands for.
pub(crate) fn covered(at: u32, small: u32, whole: u32) -> Range<usize> {
    let [at, small, whole] = [at, small, whole].map(|value| value as usize);
    let start = at * whole / small;
    start..((at + 1) * whole / small).max(start + 1)
}

/// Make `image`'s thumbnail, reading it as `color` describes it, no larger
/// than `max`. Each thumbnail pixel is the average of the image pixels it
/// covers, in linear light; samples that aren't finite are left out.
pub fn make_thumbnail(image: &DecodedImage, color: &ColorDescription, max: [u32; 2]) -> Thumbnail {
    let [width, height] = thumbnail_size([image.width, image.height], max);
    let reader = LightReader::new(image, color);
    let writer = Writer::new(color);
    let rows: Vec<(Vec<u32>, f32)> = (0..height)
        .into_par_iter()
        .map(|row| {
            let mut pixels = Vec::with_capacity(width as usize);
            let mut peak = f32::NEG_INFINITY;
            for column in 0..width {
                let mut sum = [0.0f64; 4];
                let mut count = 0u32;
                for y in covered(row, height, image.height) {
                    for x in covered(column, width, image.width) {
                        let (linear, alpha) = reader.read(x as u32, y as u32);
                        if linear.iter().any(|value| !value.is_finite()) {
                            continue;
                        }
                        peak = peak.max(writer.luminance(linear));
                        for channel in 0..3 {
                            sum[channel] += f64::from(linear[channel]);
                        }
                        sum[3] += f64::from(alpha);
                        count += 1;
                    }
                }
                let average = if count == 0 {
                    [0.0; 4]
                } else {
                    sum.map(|value| (value / f64::from(count)) as f32)
                };
                pixels.push(writer.pack(average));
            }
            (pixels, peak)
        })
        .collect();
    let peak = rows
        .iter()
        .map(|(_, peak)| *peak)
        .fold(f32::NEG_INFINITY, f32::max);
    let relative = color.luminance() == Luminance::Relative;
    let peak = if peak.is_finite() { peak.max(0.0) } else { 0.0 };
    Thumbnail {
        width,
        height,
        pixels: rows.into_iter().flat_map(|(pixels, _)| pixels).collect(),
        peak: if relative {
            peak
        } else {
            peak * SCRGB_WHITE_NITS
        },
        relative,
    }
}

/// Unpack one RGB10A2 pixel into its four codes.
pub fn unpack(pixel: u32) -> [u16; 4] {
    [
        (pixel & 0x3ff) as u16,
        ((pixel >> 10) & 0x3ff) as u16,
        ((pixel >> 20) & 0x3ff) as u16,
        (pixel >> 30) as u16,
    ]
}

/// Pack four codes, red, green and blue of 10 bits and alpha of 2, into one
/// RGB10A2 pixel.
pub fn pack(codes: [u16; 4]) -> u32 {
    u32::from(codes[0] & 0x3ff)
        | u32::from(codes[1] & 0x3ff) << 10
        | u32::from(codes[2] & 0x3ff) << 20
        | u32::from(codes[3] & 0x3) << 30
}

/// Writes linear light in an image's primaries as thumbnail pixels.
struct Writer {
    /// Linear light in the image's primaries to scRGB primaries, for the
    /// peak as the statistics measure it.
    to_scrgb: [[f32; 3]; 3],
    scrgb_weights: [f32; 3],
    /// Linear light in the image's primaries to Rec.2020's.
    to_rec2020: [[f32; 3]; 3],
    /// A linear value of 1.0 in nits, over 10,000 for PQ.
    unit: f32,
}

impl Writer {
    fn new(color: &ColorDescription) -> Self {
        let to_scrgb = color.to_scrgb_matrix();
        let to_rec2020 = Primaries::REC2020
            .to_scrgb_matrix()
            .inverse()
            .expect("Rec.2020 primaries form an invertible matrix")
            .multiply(to_scrgb);
        let unit_nits = match color.luminance() {
            Luminance::Absolute => SCRGB_WHITE_NITS,
            Luminance::Relative => RELATIVE_WHITE_NITS,
        };
        Self {
            to_scrgb: to_scrgb.to_f32_rows(),
            scrgb_weights: Primaries::SRGB
                .luminance_weights()
                .map(|weight| weight as f32),
            to_rec2020: to_rec2020.to_f32_rows(),
            unit: unit_nits / 10_000.0,
        }
    }

    /// Luminance as the statistics measure it: from scRGB.
    fn luminance(&self, linear: [f32; 3]) -> f32 {
        let scrgb = self.to_scrgb.map(|row| dot(row, linear));
        dot(self.scrgb_weights, scrgb)
    }

    /// Linear light in the image's primaries, and alpha, as one pixel.
    fn pack(&self, [red, green, blue, alpha]: [f32; 4]) -> u32 {
        let rec2020 = self.to_rec2020.map(|row| dot(row, [red, green, blue]));
        let code = |light: f32| (pq_inverse_eotf(light * self.unit) * 1023.0).round() as u16;
        pack([
            code(rec2020[0]),
            code(rec2020[1]),
            code(rec2020[2]),
            (alpha.clamp(0.0, 1.0) * 3.0).round() as u16,
        ])
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use half::f16;
    use theia_core::color::{ColorOrigin, Transfer, pq_eotf};

    use super::*;
    use crate::decoder::{SourceFormat, SourceInfo};
    use crate::{Samples, analyze, load_image_from_path};

    fn asset(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets")
            .join(name)
    }

    /// The nits a thumbnail pixel's green shows: for gray, its luminance.
    fn nits(pixel: u32) -> f32 {
        pq_eotf(f32::from(unpack(pixel)[1]) / 1023.0) * 10_000.0
    }

    #[test]
    fn sizes_fit_without_enlarging() {
        assert_eq!(thumbnail_size([3840, 2160], THUMBNAIL_MAX), [512, 288]);
        // 21:9 leaves room above and below; portrait, at the sides.
        assert_eq!(thumbnail_size([5120, 2160], THUMBNAIL_MAX), [512, 216]);
        assert_eq!(thumbnail_size([1080, 1920], THUMBNAIL_MAX), [162, 288]);
        assert_eq!(thumbnail_size([100, 50], THUMBNAIL_MAX), [100, 50]);
        assert_eq!(thumbnail_size([10_000, 1], THUMBNAIL_MAX), [512, 1]);
    }

    #[test]
    fn packing_keeps_each_code() {
        let codes = [1023, 0, 512, 3];
        assert_eq!(unpack(pack(codes)), codes);
        assert_eq!(unpack(pack([1, 2, 3, 0])), [1, 2, 3, 0]);
    }

    /// The HDR chart's peak is its brightest level, as the statistics
    /// find it, and its pixels keep their nits.
    #[test]
    fn the_chart_keeps_its_nits_and_peak() {
        let image = load_image_from_path(&asset("hdr-chart-pq.png")).expect("the chart decodes");
        let analysis = analyze(&image, &image.color);
        let thumbnail = make_thumbnail(&image, &image.color, THUMBNAIL_MAX);
        assert!(!thumbnail.relative);
        let measured = analysis.maximum[3] * SCRGB_WHITE_NITS;
        assert!(
            (thumbnail.peak - measured).abs() <= measured * 1.0e-5,
            "{} against {measured}",
            thumbnail.peak
        );
        let [width, height] = thumbnail_size([image.width, image.height], THUMBNAIL_MAX);
        assert_eq!([thumbnail.width, thumbnail.height], [width, height]);
        assert_eq!(thumbnail.pixels.len(), (width * height) as usize);
        // The brightest thumbnail pixel is near the peak, as it averages a
        // patch of one level.
        let brightest = thumbnail
            .pixels
            .iter()
            .copied()
            .map(nits)
            .fold(0.0, f32::max);
        assert!(
            (brightest - thumbnail.peak).abs() < thumbnail.peak * 0.02,
            "{brightest} against {}",
            thumbnail.peak
        );
    }

    /// One gray, as 8-bit sRGB and as linear scRGB, lands where its light
    /// is: relative white at 203 nits, absolute light at its nits.
    #[test]
    fn relative_and_absolute_light_land_at_their_nits() {
        let gray = |samples: Samples, color: ColorDescription| DecodedImage {
            path: PathBuf::from("gray"),
            width: 8,
            height: 4,
            samples,
            color,
            gain_map: None,
            source: SourceInfo::new(SourceFormat::Png, 8),
        };
        let white = gray(
            Samples::U8(vec![255; 8 * 4 * 4]),
            ColorDescription::srgb(ColorOrigin::FormatDefault),
        );
        let thumbnail = make_thumbnail(&white, &white.color, [4, 4]);
        assert_eq!([thumbnail.width, thumbnail.height], [4, 2]);
        assert!(thumbnail.relative);
        assert!((thumbnail.peak - 1.0).abs() < 1.0e-5);
        assert!((thumbnail.peak_nits(240.0) - 240.0).abs() < 1.0e-3);
        assert!((nits(thumbnail.pixels[0]) - RELATIVE_WHITE_NITS).abs() < 2.0);
        assert_eq!(unpack(thumbnail.pixels[0])[3], 3);

        // 12.5 in scRGB is 1000 nits; one NaN pixel is left out.
        let mut samples = vec![f16::from_f32(12.5); 8 * 4 * 4];
        samples[0] = f16::NAN;
        let scrgb = gray(
            Samples::F16(samples),
            ColorDescription::new(
                Primaries::SRGB,
                Transfer::LinearScrgb,
                ColorOrigin::Embedded,
            ),
        );
        let thumbnail = make_thumbnail(&scrgb, &scrgb.color, [4, 4]);
        assert!(!thumbnail.relative);
        assert!((thumbnail.peak - 1000.0).abs() < 0.5, "{}", thumbnail.peak);
        assert!((nits(thumbnail.pixels[0]) - 1000.0).abs() < 10.0);
        assert!((nits(thumbnail.pixels[7]) - 1000.0).abs() < 10.0);
    }
}
