use std::fmt::{Display, Formatter};
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, ImageReader};

use crate::color::{EotfType, Primaries, ProfilePreset, TransferFunction, linearize_channel};

pub mod avif;
pub mod icc;

use self::icc::parse_icc_primaries;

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
pub struct DecodedImage {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub bit_depth: BitDepth,
    /// Pixels are tightly packed normalized RGBA values in row-major order.
    /// They are linear when the source transfer is known and otherwise retain
    /// the encoded source values.
    pub pixels: Vec<f32>,
    /// Encoded source values retained for GPU-side EOTF conversion.
    pub encoded_pixels: Vec<f32>,
    pub color_description: String,
    pub primaries: Option<Primaries>,
    pub eotf: EotfType,
    pub source_transfer: TransferFunction,
    pub cicp: Option<CicpMetadata>,
    pub embedded_profile: bool,
    pub icc_profile_parsed: bool,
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
            pixels: vec![0.0, 0.0, 0.0, 1.0],
            encoded_pixels: vec![0.0, 0.0, 0.0, 1.0],
            color_description: "Generated placeholder (sRGB)".to_owned(),
            primaries: Some(ProfilePreset::Srgb.definition()),
            eotf: EotfType::LinearSrgb,
            source_transfer: TransferFunction::Srgb,
            cicp: None,
            embedded_profile: false,
            icc_profile_parsed: false,
        }
    }

    pub fn sample_linear_rgb(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.pixels[offset],
            self.pixels[offset + 1],
            self.pixels[offset + 2],
        ])
    }

    pub fn sample_source_rgb(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.encoded_pixels[offset],
            self.encoded_pixels[offset + 1],
            self.encoded_pixels[offset + 2],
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

    let detected = detect_colorimetry(embedded_icc.as_deref());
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
        pixels,
        encoded_pixels,
        color_description: detected.color_description,
        primaries: detected.primaries,
        eotf: EotfType::LinearSrgb,
        source_transfer: detected.source_transfer,
        cicp: None,
        embedded_profile: embedded_icc.is_some(),
        icc_profile_parsed: detected.icc_profile_parsed,
    })
}

fn append_pixel(
    encoded_pixels: &mut Vec<f32>,
    linear_pixels: &mut Vec<f32>,
    encoded: [f32; 4],
    transfer: TransferFunction,
) {
    encoded_pixels.extend_from_slice(&encoded);
    linear_pixels.extend_from_slice(&[
        linearize_channel(encoded[0], transfer),
        linearize_channel(encoded[1], transfer),
        linearize_channel(encoded[2], transfer),
        encoded[3],
    ]);
}

struct DetectedColorimetry {
    color_description: String,
    primaries: Option<Primaries>,
    source_transfer: TransferFunction,
    icc_profile_parsed: bool,
}

fn detect_colorimetry(icc_profile: Option<&[u8]>) -> DetectedColorimetry {
    let Some(icc_profile) = icc_profile else {
        return DetectedColorimetry {
            color_description: "Unknown color space (no embedded ICC profile)".to_owned(),
            primaries: None,
            source_transfer: TransferFunction::Unknown,
            icc_profile_parsed: false,
        };
    };

    let Some(primaries) = parse_icc_primaries(icc_profile) else {
        return DetectedColorimetry {
            color_description: "Unknown color space (invalid ICC profile)".to_owned(),
            primaries: None,
            source_transfer: TransferFunction::Unknown,
            icc_profile_parsed: false,
        };
    };

    DetectedColorimetry {
        color_description: "ICC profile primaries (transfer curve unavailable)".to_owned(),
        primaries: Some(primaries),
        source_transfer: TransferFunction::Unknown,
        icc_profile_parsed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let detected = detect_colorimetry(None);
        assert_eq!(detected.primaries, None);
        assert_eq!(detected.source_transfer, TransferFunction::Unknown);
        assert!(!detected.icc_profile_parsed);
    }
}
