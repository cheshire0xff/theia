//! PNG, JPEG and WebP through the `image` crate, with color metadata read
//! from the file, turned upright as their EXIF says.

use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use theia_core::color::{Chromaticity, ColorDescription, ColorOrigin, Primaries, Transfer};

use super::{
    CicpMetadata, ContentLightLevel, DecodedImage, EngineError, MasteringDisplay, Orientation,
    Samples, SourceFormat, SourceInfo, color_from_cicp, color_from_icc,
};
use crate::exif::{self, Exif};

pub fn load(path: &Path) -> Result<DecodedImage, EngineError> {
    let bytes = std::fs::read(path)?;
    let reader = ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    let format = match reader.format() {
        Some(ImageFormat::Png) => SourceFormat::Png,
        Some(ImageFormat::Jpeg) => SourceFormat::Jpeg,
        Some(ImageFormat::WebP) => SourceFormat::WebP,
        other => {
            return Err(EngineError::Unsupported(format!(
                "format {other:?} is not supported"
            )));
        }
    };
    let png_chunks = match format {
        SourceFormat::Png => Some(read_png_chunks(path)?),
        _ => None,
    };
    let mut decoder = reader.into_decoder()?;
    let icc_profile = decoder.icc_profile()?;
    let image = DynamicImage::from_decoder(decoder)?;
    let color_type = image.color();
    let has_alpha = color_type.has_alpha();
    let decoded_depth = color_type.bits_per_pixel() / u16::from(color_type.channel_count());
    let (width, height) = (image.width(), image.height());
    let samples = match decoded_depth {
        8 => Samples::U8(image.into_rgba8().into_raw()),
        16 => Samples::U16(image.into_rgba16().into_raw()),
        bits => {
            return Err(EngineError::Unsupported(format!(
                "{bits}-bit {color_type:?} samples are not supported"
            )));
        }
    };

    // The `image` crate widens 1, 2 and 4-bit PNGs to 8 bits; report what
    // the file stores.
    let bit_depth = png_chunks
        .and_then(|chunks| chunks.bit_depth)
        .unwrap_or(decoded_depth as u8);
    let (color, color_evidence) =
        describe_color(format, png_chunks.as_ref(), icc_profile.as_deref());
    // The base decodes as any JPEG, through its ICC profile; the map is
    // applied to its linear light.
    let (mut gain_map, gain_map_problem) = match format {
        SourceFormat::Jpeg => match super::gain_map::read(&bytes, width, height) {
            Ok(map) => (map, None),
            Err(problem) => (None, Some(problem)),
        },
        _ => (None, None),
    };
    let exif = match format {
        SourceFormat::Png => exif::in_png(&bytes),
        SourceFormat::WebP => exif::in_webp(&bytes),
        _ => exif::in_jpeg(&bytes),
    };
    drop(bytes);
    let orientation = exif
        .as_ref()
        .map_or(Orientation::UPRIGHT, Exif::orientation);
    let (samples, [width, height]) = if orientation.is_upright() {
        (samples, [width, height])
    } else {
        // The gain map lies as its base does.
        if let Some(map) = &mut gain_map {
            map.turn(orientation);
        }
        (
            orientation.apply_to_samples(samples, width, height),
            orientation.size(width, height).into(),
        )
    };
    Ok(DecodedImage {
        path: path.to_owned(),
        width,
        height,
        samples,
        color,
        gain_map,
        source: SourceInfo {
            has_alpha,
            cicp: png_chunks.and_then(|chunks| chunks.cicp),
            icc_profile,
            content_light_level: png_chunks.and_then(|chunks| chunks.content_light_level),
            mastering_display: png_chunks.and_then(|chunks| chunks.mastering_display),
            color_evidence,
            gain_map_problem,
            exif,
            ..SourceInfo::new(format, bit_depth)
        },
    })
}

/// The PNG chunks that describe color.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PngChunks {
    /// Bits per sample as stored: 1, 2, 4, 8 or 16.
    bit_depth: Option<u8>,
    cicp: Option<CicpMetadata>,
    srgb: bool,
    /// The stored gAMA value: the encoding exponent, such as 0.45455.
    gamma: Option<f32>,
    chromaticities: Option<Primaries>,
    content_light_level: Option<ContentLightLevel>,
    mastering_display: Option<MasteringDisplay>,
}

fn read_png_chunks(path: &Path) -> Result<PngChunks, EngineError> {
    let decoder = png::Decoder::new(BufReader::new(File::open(path)?));
    let reader = decoder.read_info().map_err(|error| {
        EngineError::Unsupported(format!("could not read PNG color metadata: {error}"))
    })?;
    let info = reader.info();
    let point = |(x, y): (png::ScaledFloat, png::ScaledFloat)| Chromaticity {
        x: f64::from(x.into_value()),
        y: f64::from(y.into_value()),
    };
    let primaries = |chunk: png::SourceChromaticities| {
        Primaries::new(
            point(chunk.red),
            point(chunk.green),
            point(chunk.blue),
            point(chunk.white),
        )
    };
    // cLLI and mDCV store luminance in units of 0.0001 nits.
    let nits = |value: u32| value as f32 / 10_000.0;
    Ok(PngChunks {
        bit_depth: Some(info.bit_depth as u8),
        cicp: info
            .coding_independent_code_points
            .map(|cicp| CicpMetadata {
                color_primaries: cicp.color_primaries,
                transfer_characteristics: cicp.transfer_function,
                matrix_coefficients: cicp.matrix_coefficients,
                full_range: cicp.is_video_full_range_image,
            }),
        srgb: info.srgb.is_some(),
        gamma: info.gama_chunk.map(png::ScaledFloat::into_value),
        chromaticities: info.chrm_chunk.map(primaries),
        content_light_level: info.content_light_level.map(|level| ContentLightLevel {
            max_cll_nits: nits(level.max_content_light_level),
            max_fall_nits: nits(level.max_frame_average_light_level),
        }),
        mastering_display: info
            .mastering_display_color_volume
            .map(|volume| MasteringDisplay {
                primaries: primaries(volume.chromaticities),
                max_nits: nits(volume.max_luminance),
                min_nits: nits(volume.min_luminance),
            }),
    })
}

/// PNG follows its specification's precedence: cICP, then iCCP, then sRGB,
/// then cHRM and gAMA. A cICP chunk whose primaries and transfer are both
/// unknown gives way to the next. Other formats use their ICC profile.
/// Without any of these, JPEG, PNG and WebP all define sRGB as the default.
fn describe_color(
    format: SourceFormat,
    png_chunks: Option<&PngChunks>,
    icc_profile: Option<&[u8]>,
) -> (ColorDescription, String) {
    let cicp = png_chunks.and_then(|chunks| chunks.cicp);
    if let Some(cicp) = cicp {
        let (color, mut evidence) = color_from_cicp(cicp, "PNG");
        if color.primaries.is_some() || color.transfer != Transfer::Unknown {
            if !cicp.full_range {
                evidence.push_str(" (limited range is not expanded)");
            }
            return (color, evidence);
        }
    }
    // Says why a cICP chunk was passed over.
    let skipped = |(color, mut evidence): (ColorDescription, String)| {
        if let Some(cicp) = cicp {
            evidence.push_str(&format!("; PNG cICP {cicp} not recognized"));
        }
        (color, evidence)
    };
    if let Some(icc_profile) = icc_profile {
        return skipped(color_from_icc(icc_profile));
    }
    if let Some(chunks) = png_chunks {
        if chunks.srgb {
            return skipped((
                ColorDescription::srgb(ColorOrigin::Embedded),
                "PNG sRGB chunk".to_owned(),
            ));
        }
        if let Some(gamma) = chunks.gamma.filter(|gamma| *gamma > 0.0) {
            let color =
                ColorDescription::embedded(chunks.chromaticities, Transfer::Gamma(1.0 / gamma));
            let evidence = match (chunks.chromaticities, color.primaries) {
                (Some(_), Some(_)) => "PNG gAMA and cHRM chunks",
                (Some(_), None) => "PNG gAMA chunk (cHRM unusable)",
                (None, _) => "PNG gAMA chunk (no primaries)",
            };
            return skipped((color, evidence.to_owned()));
        }
    }
    skipped((
        ColorDescription::srgb(ColorOrigin::FormatDefault),
        format!("no color metadata; sRGB is the {} default", format.label()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untagged_files_assume_srgb() {
        for format in [SourceFormat::Jpeg, SourceFormat::Png, SourceFormat::WebP] {
            let (color, evidence) = describe_color(format, Some(&PngChunks::default()), None);
            assert_eq!(color, ColorDescription::srgb(ColorOrigin::FormatDefault));
            assert!(evidence.contains(format.label()));
        }
    }

    #[test]
    fn unknown_cicp_gives_way_to_the_icc_profile() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets/Shoes-AdobeRGB.jpg");
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let mut jpeg = image::codecs::jpeg::JpegDecoder::new(file).unwrap();
        let profile = jpeg.icc_profile().unwrap().expect("the JPEG has a profile");
        let chunks = PngChunks {
            cicp: Some(CicpMetadata {
                full_range: true,
                ..CicpMetadata::UNSPECIFIED
            }),
            ..PngChunks::default()
        };
        let (color, evidence) = describe_color(SourceFormat::Png, Some(&chunks), Some(&profile));
        assert!(color.primaries.is_some(), "{evidence}");
        assert!(evidence.starts_with("ICC profile"), "{evidence}");
        assert!(evidence.contains("cICP 2/2/2"), "{evidence}");
    }

    #[test]
    fn png_gamma_chunk_gives_a_power_curve() {
        let chunks = PngChunks {
            gamma: Some(0.45455),
            ..PngChunks::default()
        };
        let (color, evidence) = describe_color(SourceFormat::Png, Some(&chunks), None);
        assert_eq!(color.primaries, None);
        assert!(matches!(color.transfer, Transfer::Gamma(gamma) if (gamma - 2.2).abs() < 0.001));
        assert!(evidence.contains("gAMA"));
    }

    /// A 1-bit PNG decodes to 8-bit samples but reports its stored depth.
    #[test]
    fn low_bit_depth_png_reports_stored_depth() {
        let path = std::env::temp_dir().join(format!("theia-1bit-{}.png", std::process::id()));
        {
            let file = File::create(&path).expect("temp file");
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 8, 2);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::One);
            let mut writer = encoder.write_header().expect("PNG header");
            writer
                .write_image_data(&[0b1010_1010, 0b0101_0101])
                .expect("PNG data");
        }
        let image = load(&path);
        std::fs::remove_file(&path).ok();
        let image = image.expect("1-bit PNG decodes");
        assert_eq!(image.source.bit_depth, 1);
        assert!(matches!(image.samples, Samples::U8(_)));
        assert_eq!(image.pixel(0, 0), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(image.pixel(1, 0), Some([0.0, 0.0, 0.0, 1.0]));
    }

    #[test]
    fn png_cicp_wins_over_srgb_chunk() {
        let chunks = PngChunks {
            cicp: Some(CicpMetadata {
                color_primaries: 9,
                transfer_characteristics: 16,
                matrix_coefficients: 0,
                full_range: true,
            }),
            srgb: true,
            ..PngChunks::default()
        };
        let (color, _) = describe_color(SourceFormat::Png, Some(&chunks), None);
        assert_eq!(color.transfer, Transfer::Pq);
        assert_eq!(color.primaries, Some(Primaries::REC2020));
    }
}
