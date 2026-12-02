use std::fmt::{Display, Formatter};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use theia_core::color::{
    EotfType, IccTransferLut, Primaries, ProfilePreset, TransferFunction, linearize_rgb,
};

pub mod avif;
pub mod icc;

use self::icc::parse_icc_colorimetry;

#[derive(Debug)]
pub enum EngineError {
    Io(std::io::Error),
    Image(image::ImageError),
    Unsupported(String),
}

impl Display for EngineError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
            Self::Image(error) => write!(formatter, "image decoding error: {error}"),
            Self::Unsupported(message) => write!(formatter, "unsupported image: {message}"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<std::io::Error> for EngineError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<image::ImageError> for EngineError {
    fn from(error: image::ImageError) -> Self {
        Self::Image(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BitDepth {
    Eight,
    Ten,
    Twelve,
    Sixteen,
}

impl BitDepth {
    pub const fn bits(self) -> u8 {
        match self {
            Self::Eight => 8,
            Self::Ten => 10,
            Self::Twelve => 12,
            Self::Sixteen => 16,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EncodedRgba {
    samples: Vec<f32>,
}

impl EncodedRgba {
    pub fn from_samples(samples: Vec<f32>) -> Self {
        Self { samples }
    }

    pub fn as_slice(&self) -> &[f32] {
        &self.samples
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// Tightly packed, row-major linear RGBA samples derived from the source
/// encoding. These values are for CPU-side color processing and inspection.
#[derive(Clone, Debug)]
pub struct LinearRgba {
    samples: Vec<f32>,
}

impl LinearRgba {
    pub fn from_samples(samples: Vec<f32>) -> Self {
        Self { samples }
    }

    pub fn as_slice(&self) -> &[f32] {
        &self.samples
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// The color interpretation required to turn encoded source samples into
/// linear values. Keeping it with the image prevents transfer and profile
/// metadata from being applied to an unrelated buffer.
#[derive(Clone, Debug)]
pub struct SourceColorState {
    pub color_description: String,
    pub primaries: Option<Primaries>,
    pub eotf: EotfType,
    pub source_transfer: TransferFunction,
    pub transfer_lut: Option<IccTransferLut>,
    pub cicp: Option<CicpMetadata>,
    pub embedded_profile: bool,
    pub icc_profile_parsed: bool,
}

#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub bit_depth: BitDepth,
    /// Normalized source samples retained for GPU-side transfer conversion.
    pub encoded: EncodedRgba,
    /// CPU-side linear samples derived from `encoded` using `color`.
    pub linear: LinearRgba,
    pub color: SourceColorState,
}

pub type LoadedImage = DecodedImage;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CicpMetadata {
    pub color_primaries: u8,
    pub transfer_characteristics: u8,
    pub matrix_coefficients: u8,
    pub full_range: bool,
}

impl DecodedImage {
    pub fn placeholder() -> Self {
        Self {
            path: PathBuf::from("generated placeholder"),
            width: 1,
            height: 1,
            channels: 4,
            bit_depth: BitDepth::Eight,
            encoded: EncodedRgba::from_samples(vec![0.0, 0.0, 0.0, 1.0]),
            linear: LinearRgba::from_samples(vec![0.0, 0.0, 0.0, 1.0]),
            color: SourceColorState {
                color_description: "Generated placeholder (sRGB)".to_owned(),
                primaries: Some(ProfilePreset::Srgb.definition()),
                eotf: EotfType::LinearSrgb,
                source_transfer: TransferFunction::Srgb,
                transfer_lut: None,
                cicp: None,
                embedded_profile: false,
                icc_profile_parsed: false,
            },
        }
    }

    pub fn sample_linear_rgb(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.linear.as_slice()[offset],
            self.linear.as_slice()[offset + 1],
            self.linear.as_slice()[offset + 2],
        ])
    }

    pub fn sample_source_rgb(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.encoded.as_slice()[offset],
            self.encoded.as_slice()[offset + 1],
            self.encoded.as_slice()[offset + 2],
        ])
    }
}

pub fn load_image_from_path(path: &Path) -> Result<DecodedImage, EngineError> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("avif"))
    {
        return avif::load_avif_from_path(path);
    }

    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader.format();
    let png_metadata = if format == Some(ImageFormat::Png) {
        Some(read_png_metadata(path)?)
    } else {
        None
    };
    let mut decoder = reader.into_decoder()?;
    let embedded_icc = decoder.icc_profile()?;
    let image = DynamicImage::from_decoder(decoder)?;
    let color_type = image.color();
    let channels = color_type.channel_count();
    let bits_per_channel = color_type.bits_per_pixel().checked_div(u16::from(channels));
    let bit_depth = match bits_per_channel {
        Some(8) => BitDepth::Eight,
        Some(16) => BitDepth::Sixteen,
        Some(bits) => {
            return Err(EngineError::Unsupported(format!(
                "{bits}-bit channels are not supported"
            )));
        }
        None => {
            return Err(EngineError::Unsupported(
                "image has no color channels".to_owned(),
            ));
        }
    };

    let detected = detect_colorimetry(format, png_metadata, bit_depth, embedded_icc.as_deref());
    let pixel_count = image.width() as usize * image.height() as usize;
    let mut encoded_pixels = Vec::with_capacity(pixel_count * 4);
    let mut pixels = Vec::with_capacity(pixel_count * 4);
    match bit_depth {
        BitDepth::Eight => {
            let raw = image.to_rgba8().into_raw();
            for pixel in raw.chunks_exact(4) {
                append_pixel(
                    &mut encoded_pixels,
                    &mut pixels,
                    [
                        pixel[0] as f32 / 255.0,
                        pixel[1] as f32 / 255.0,
                        pixel[2] as f32 / 255.0,
                        pixel[3] as f32 / 255.0,
                    ],
                    detected.source_transfer,
                    detected.transfer_lut.as_ref(),
                );
            }
        }
        BitDepth::Sixteen => {
            let raw = image.to_rgba16().into_raw();
            for pixel in raw.chunks_exact(4) {
                append_pixel(
                    &mut encoded_pixels,
                    &mut pixels,
                    [
                        pixel[0] as f32 / 65535.0,
                        pixel[1] as f32 / 65535.0,
                        pixel[2] as f32 / 65535.0,
                        pixel[3] as f32 / 65535.0,
                    ],
                    detected.source_transfer,
                    detected.transfer_lut.as_ref(),
                );
            }
        }
        BitDepth::Ten | BitDepth::Twelve => {
            return Err(EngineError::Unsupported(
                "non-AVIF 10/12-bit channels are not supported".to_owned(),
            ));
        }
    }

    Ok(LoadedImage {
        path: path.to_owned(),
        width: image.width(),
        height: image.height(),
        channels,
        bit_depth,
        encoded: EncodedRgba::from_samples(encoded_pixels),
        linear: LinearRgba::from_samples(pixels),
        color: SourceColorState {
            color_description: detected.color_description,
            primaries: detected.primaries,
            eotf: EotfType::LinearSrgb,
            source_transfer: detected.source_transfer,
            transfer_lut: detected.transfer_lut,
            cicp: None,
            embedded_profile: embedded_icc.is_some(),
            icc_profile_parsed: detected.icc_profile_parsed,
        },
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct PngMetadata {
    has_srgb: bool,
    has_gama: bool,
}

fn read_png_metadata(path: &Path) -> Result<PngMetadata, EngineError> {
    let decoder = png::Decoder::new(BufReader::new(File::open(path)?));
    let reader = decoder.read_info().map_err(|error| {
        EngineError::Unsupported(format!("could not read PNG color metadata: {error}"))
    })?;
    let info = reader.info();
    Ok(PngMetadata {
        has_srgb: info.srgb.is_some(),
        has_gama: info.gama_chunk.is_some(),
    })
}

fn append_pixel(
    encoded_pixels: &mut Vec<f32>,
    linear_pixels: &mut Vec<f32>,
    encoded: [f32; 4],
    transfer: TransferFunction,
    transfer_lut: Option<&IccTransferLut>,
) {
    encoded_pixels.extend_from_slice(&encoded);
    let linear = transfer_lut
        .map(|lut| lut.linearize_rgb([encoded[0], encoded[1], encoded[2]]))
        .unwrap_or_else(|| linearize_rgb([encoded[0], encoded[1], encoded[2]], transfer));
    linear_pixels.extend_from_slice(&[linear[0], linear[1], linear[2], encoded[3]]);
}

struct DetectedColorimetry {
    color_description: String,
    primaries: Option<Primaries>,
    source_transfer: TransferFunction,
    transfer_lut: Option<IccTransferLut>,
    icc_profile_parsed: bool,
}

fn detect_colorimetry(
    format: Option<ImageFormat>,
    png_metadata: Option<PngMetadata>,
    bit_depth: BitDepth,
    icc_profile: Option<&[u8]>,
) -> DetectedColorimetry {
    if let Some(icc_profile) = icc_profile {
        let Some(parsed) = parse_icc_colorimetry(icc_profile) else {
            return DetectedColorimetry {
                color_description: "Unknown color space (invalid ICC profile)".to_owned(),
                primaries: None,
                source_transfer: TransferFunction::Unknown,
                transfer_lut: None,
                icc_profile_parsed: false,
            };
        };

        let source_transfer = if parsed.transfer_lut.is_some() {
            TransferFunction::Icc
        } else {
            TransferFunction::Unknown
        };
        let color_description = match (parsed.primaries.is_some(), parsed.transfer_lut.is_some()) {
            (true, true) => "ICC profile primaries + tone curves",
            (true, false) => "ICC profile primaries (transfer curve unavailable)",
            (false, true) => "ICC profile tone curves (primaries unavailable)",
            (false, false) => "ICC profile parsed (RGB colorimetry unavailable)",
        };
        return DetectedColorimetry {
            color_description: color_description.to_owned(),
            primaries: parsed.primaries,
            source_transfer,
            transfer_lut: parsed.transfer_lut,
            icc_profile_parsed: true,
        };
    }

    if let Some(PngMetadata { has_srgb: true, .. }) = png_metadata {
        return DetectedColorimetry {
            color_description: "PNG sRGB chunk (sRGB)".to_owned(),
            primaries: Some(ProfilePreset::Srgb.definition()),
            source_transfer: TransferFunction::Srgb,
            transfer_lut: None,
            icc_profile_parsed: false,
        };
    }

    if let Some(PngMetadata { has_gama: true, .. }) = png_metadata {
        return DetectedColorimetry {
            color_description:
                "Unknown color space (PNG gAMA metadata; transfer curve unavailable)".to_owned(),
            primaries: None,
            source_transfer: TransferFunction::Unknown,
            transfer_lut: None,
            icc_profile_parsed: false,
        };
    }

    if format == Some(ImageFormat::Jpeg) && bit_depth == BitDepth::Eight {
        return DetectedColorimetry {
            color_description: "Implicit sRGB (untagged 8-bit JPEG default)".to_owned(),
            primaries: Some(ProfilePreset::Srgb.definition()),
            source_transfer: TransferFunction::Srgb,
            transfer_lut: None,
            icc_profile_parsed: false,
        };
    }

    if format == Some(ImageFormat::Png) {
        return DetectedColorimetry {
            color_description: "Implicit sRGB (PNG has no sRGB/gAMA/iCCP metadata)".to_owned(),
            primaries: Some(ProfilePreset::Srgb.definition()),
            source_transfer: TransferFunction::Srgb,
            transfer_lut: None,
            icc_profile_parsed: false,
        };
    }

    DetectedColorimetry {
        color_description: "Unknown color space (no embedded ICC profile)".to_owned(),
        primaries: None,
        source_transfer: TransferFunction::Unknown,
        transfer_lut: None,
        icc_profile_parsed: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use theia_core::color::linearize_channel;

    #[test]
    fn transfer_functions_map_black_and_white() {
        for transfer in [
            TransferFunction::Srgb,
            TransferFunction::AdobeRgb,
            TransferFunction::Rec2020,
        ] {
            assert_eq!(linearize_channel(0.0, transfer), 0.0);
            assert!((linearize_channel(1.0, transfer) - 1.0).abs() < 0.000_001);
        }
    }

    #[test]
    fn missing_profile_stays_unknown() {
        let detected = detect_colorimetry(None, None, BitDepth::Eight, None);
        assert_eq!(detected.primaries, None);
        assert_eq!(detected.source_transfer, TransferFunction::Unknown);
        assert!(!detected.icc_profile_parsed);
    }

    #[test]
    fn untagged_jpeg_uses_implicit_srgb() {
        let detected = detect_colorimetry(Some(ImageFormat::Jpeg), None, BitDepth::Eight, None);

        assert_eq!(detected.primaries, Some(ProfilePreset::Srgb.definition()));
        assert_eq!(detected.source_transfer, TransferFunction::Srgb);
        assert_eq!(
            detected.color_description,
            "Implicit sRGB (untagged 8-bit JPEG default)"
        );
    }

    #[test]
    fn metadata_free_png_uses_implicit_srgb() {
        let detected = detect_colorimetry(
            Some(ImageFormat::Png),
            Some(PngMetadata::default()),
            BitDepth::Eight,
            None,
        );

        assert_eq!(detected.primaries, Some(ProfilePreset::Srgb.definition()));
        assert_eq!(detected.source_transfer, TransferFunction::Srgb);
        assert_eq!(
            detected.color_description,
            "Implicit sRGB (PNG has no sRGB/gAMA/iCCP metadata)"
        );
    }

    #[test]
    fn png_gamma_metadata_does_not_use_implicit_srgb() {
        let detected = detect_colorimetry(
            Some(ImageFormat::Png),
            Some(PngMetadata {
                has_srgb: false,
                has_gama: true,
            }),
            BitDepth::Eight,
            None,
        );

        assert_eq!(detected.primaries, None);
        assert_eq!(detected.source_transfer, TransferFunction::Unknown);
        assert!(detected.color_description.contains("gAMA"));
    }
}
