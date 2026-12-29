use std::fmt::{Display, Formatter};
use std::path::{Path, PathBuf};

use half::f16;

use theia_core::color::{ColorDescription, PixelGain, Primaries, Transfer};

pub mod avif;
pub mod gain_map;
pub mod icc;
mod jpeg_xr;
mod orientation;
mod raster;

use self::gain_map::GainMap;
use self::icc::parse_icc_colorimetry;
pub(crate) use self::orientation::Orientation;
use crate::exif::Exif;

#[derive(Debug)]
pub enum EngineError {
    Io(std::io::Error),
    Image(image::ImageError),
    Unsupported(String),
    /// The file is damaged or not what it claims to be.
    Decode(String),
}

impl Display for EngineError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
            Self::Image(error) => write!(formatter, "image decoding error: {error}"),
            Self::Unsupported(message) => write!(formatter, "unsupported image: {message}"),
            Self::Decode(message) => write!(formatter, "decoding error: {message}"),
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

/// RGBA samples at native depth, row-major and tightly packed. Images without
/// alpha get an opaque alpha channel so every format uploads the same way.
#[derive(Clone, Debug)]
pub enum Samples {
    /// 8-bit sources.
    U8(Vec<u8>),
    /// 10 to 16-bit integer sources, scaled to the full 16-bit range so that
    /// 65535 is the maximum code value.
    U16(Vec<u16>),
    /// Floating-point sources such as JPEG XR scRGB, and its fixed-point
    /// samples.
    F16(Vec<f16>),
}

impl Samples {
    /// The number of channel values (four per pixel).
    pub fn len(&self) -> usize {
        match self {
            Self::U8(values) => values.len(),
            Self::U16(values) => values.len(),
            Self::F16(values) => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// One pixel's RGBA values: integers normalized to 0 to 1, floats as
    /// stored.
    pub fn rgba(&self, pixel_index: usize) -> [f32; 4] {
        let start = pixel_index * 4;
        match self {
            Self::U8(values) => {
                std::array::from_fn(|channel| f32::from(values[start + channel]) / 255.0)
            }
            Self::U16(values) => {
                std::array::from_fn(|channel| f32::from(values[start + channel]) / 65535.0)
            }
            Self::F16(values) => std::array::from_fn(|channel| values[start + channel].to_f32()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceFormat {
    Png,
    Jpeg,
    WebP,
    Avif,
    JpegXr,
}

impl SourceFormat {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Avif => "AVIF",
            Self::JpegXr => "JPEG XR",
        }
    }
}

/// ITU-T H.273 code points as stored in the file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CicpMetadata {
    pub color_primaries: u8,
    pub transfer_characteristics: u8,
    pub matrix_coefficients: u8,
    pub full_range: bool,
}

impl CicpMetadata {
    /// Nothing signaled: code 2 for each, limited range.
    pub const UNSPECIFIED: Self = Self {
        color_primaries: 2,
        transfer_characteristics: 2,
        matrix_coefficients: 2,
        full_range: false,
    };
}

impl Display for CicpMetadata {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}/{}/{} {} range",
            self.color_primaries,
            self.transfer_characteristics,
            self.matrix_coefficients,
            if self.full_range { "full" } else { "limited" }
        )
    }
}

/// How bright HDR content says it is (CTA-861.3): its brightest pixel and
/// its brightest frame average, in nits. Zero means not given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentLightLevel {
    pub max_cll_nits: f32,
    pub max_fall_nits: f32,
}

impl Display for ContentLightLevel {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "MaxCLL {}, MaxFALL {} nits",
            self.max_cll_nits, self.max_fall_nits
        )
    }
}

/// The display the content was graded on (SMPTE ST 2086).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasteringDisplay {
    pub primaries: Primaries,
    pub max_nits: f32,
    pub min_nits: f32,
}

impl Display for MasteringDisplay {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}, {} to {} nits",
            self.primaries.name().unwrap_or("custom primaries"),
            self.min_nits,
            self.max_nits
        )
    }
}

/// Facts about the file itself, for the metadata panel.
#[derive(Clone, Debug)]
pub struct SourceInfo {
    pub format: SourceFormat,
    /// Bits per channel in the file: 8, 10, 12 or 16 for integers, 16 or 32
    /// for floats.
    pub bit_depth: u8,
    pub has_alpha: bool,
    /// Chroma subsampling of YUV formats, such as "4:2:0".
    pub chroma: Option<&'static str>,
    pub cicp: Option<CicpMetadata>,
    pub icc_profile: Option<Vec<u8>>,
    pub content_light_level: Option<ContentLightLevel>,
    pub mastering_display: Option<MasteringDisplay>,
    /// Which part of the file the color description came from, such as
    /// "ICC profile" or "PNG sRGB chunk".
    pub color_evidence: String,
    /// Why a gain map the file announces isn't shown, such as "announced,
    /// but the file holds no gain map". The image shows as SDR.
    pub gain_map_problem: Option<String>,
    /// What the file says about how it was made. The pixels are turned as
    /// its orientation says already.
    pub exif: Option<Exif>,
}

impl SourceInfo {
    /// A file with nothing known beyond its format and depth.
    pub fn new(format: SourceFormat, bit_depth: u8) -> Self {
        Self {
            format,
            bit_depth,
            has_alpha: false,
            chroma: None,
            cicp: None,
            icc_profile: None,
            content_light_level: None,
            mastering_display: None,
            color_evidence: String::new(),
            gain_map_problem: None,
            exif: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub samples: Samples,
    pub color: ColorDescription,
    /// The gain map of an Ultra HDR or ISO 21496-1 JPEG, as stored
    /// (FR-1.7). The viewer applies it as the display allows; the
    /// statistics, the inspector's linear values and the thumbnail read the
    /// HDR rendition in full.
    pub gain_map: Option<GainMap>,
    pub source: SourceInfo,
}

impl DecodedImage {
    /// Whether the file is HDR: its transfer is, or it has a gain map
    /// (FR-1.7), whose base is SDR but whose picture isn't. A dim HDR
    /// capture is still one.
    pub fn is_hdr(&self) -> bool {
        self.color.transfer.is_hdr() || self.gain_map.is_some()
    }

    /// The RGBA sample values at a pixel, as [`Samples::rgba`] returns them.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[f32; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(
            self.samples
                .rgba(y as usize * self.width as usize + x as usize),
        )
    }

    /// The gain map's part in pixel (`x`, `y`), with `weight` of it
    /// applied, or `None` when the image has no gain map.
    pub fn pixel_gain(&self, x: u32, y: u32, weight: f32) -> Option<PixelGain<'_>> {
        let map = self.gain_map.as_ref()?;
        Some(PixelGain {
            params: &map.params,
            map: map.sample(x, y, self.width, self.height),
            weight,
        })
    }

    /// The gain map's part in pixel (`x`, `y`) of the HDR rendition in
    /// full, as the inspector and the statistics read it.
    pub fn hdr_pixel_gain(&self, x: u32, y: u32) -> Option<PixelGain<'_>> {
        let weight = self.gain_map.as_ref()?.params.hdr_weight();
        self.pixel_gain(x, y, weight)
    }
}

/// The file extensions [`load_image_from_path`] reads, in lower case.
pub const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "avif", "jxr", "wdp", "hdp"];

pub fn load_image_from_path(path: &Path) -> Result<DecodedImage, EngineError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "avif" => avif::load_avif_from_path(path),
        "jxr" | "wdp" | "hdp" => jpeg_xr::load_jxr_from_path(path),
        _ => raster::load(path),
    }
}

/// The color description an ICC profile gives, and how it was found.
fn color_from_icc(icc: &[u8]) -> (ColorDescription, String) {
    let Some(parsed) = parse_icc_colorimetry(icc) else {
        return (
            ColorDescription::unknown(),
            "ICC profile present but unreadable".to_owned(),
        );
    };
    let transfer = parsed
        .transfer_lut
        .map(|lut| Transfer::Icc(lut.into()))
        .unwrap_or(Transfer::Unknown);
    let color = ColorDescription::embedded(parsed.primaries, transfer);
    let evidence = match (
        color.primaries.is_some(),
        color.transfer != Transfer::Unknown,
    ) {
        (true, true) => "ICC profile",
        (true, false) => "ICC profile (no usable tone curves)",
        (false, true) => "ICC profile (no usable primaries)",
        (false, false) => "ICC profile (no usable RGB colorimetry)",
    };
    (color, evidence.to_owned())
}

/// The color description CICP code points give, and how they were found.
fn color_from_cicp(cicp: CicpMetadata, container: &str) -> (ColorDescription, String) {
    let primaries = Primaries::from_cicp(cicp.color_primaries);
    let transfer = Transfer::from_cicp(cicp.transfer_characteristics).unwrap_or(Transfer::Unknown);
    (
        ColorDescription::embedded(primaries, transfer),
        format!("{container} CICP {cicp}"),
    )
}

#[cfg(test)]
mod tests {
    use theia_core::color::ColorOrigin;

    use super::*;

    #[test]
    fn unspecified_cicp_is_unknown() {
        let cicp = CicpMetadata {
            full_range: true,
            ..CicpMetadata::UNSPECIFIED
        };
        let (color, evidence) = color_from_cicp(cicp, "AVIF");
        assert_eq!(color, ColorDescription::unknown());
        assert_eq!(evidence, "AVIF CICP 2/2/2 full range");
    }

    #[test]
    fn pq_cicp_is_tagged_rec2020_pq() {
        let cicp = CicpMetadata {
            color_primaries: 9,
            transfer_characteristics: 16,
            matrix_coefficients: 0,
            full_range: true,
        };
        let (color, _) = color_from_cicp(cicp, "PNG");
        assert_eq!(
            color,
            ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded)
        );
    }
}
