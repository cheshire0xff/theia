//! JPEG XR (FR-1.1) through the pure-Rust `jxr` crate, the decoder hdrshot
//! uses. Windows and the NVIDIA app save HDR captures as half or full float
//! scRGB; JPEG XR defines its float pixel formats as linear scRGB, so those
//! files need no color metadata. 8-bit RGB is supported too. Fixed-point,
//! 16-bit integer, gray and RGBE files are reported as unsupported.

use std::path::Path;

use half::f16;
use jxr::{
    AlphaMode, ChannelLayout, DecodeRequest, DecodedSamples, JxrError, JxrErrorKind, JxrView,
    PixelFormat, SampleFormat,
};
use rayon::prelude::*;
use theia_core::color::{ColorDescription, ColorOrigin, Primaries, Transfer};

use super::{DecodedImage, EngineError, Samples, SourceFormat, SourceInfo, color_from_icc};
use crate::exif;

type Result<T> = std::result::Result<T, EngineError>;

pub fn load_jxr_from_path(path: &Path) -> Result<DecodedImage> {
    let bytes = std::fs::read(path)?;
    decode(path, &bytes)
}

fn decode(path: &Path, bytes: &[u8]) -> Result<DecodedImage> {
    let view = JxrView::parse(bytes).map_err(jxr_error)?;
    let info = view.info().clone();
    let sample_format = info.primary.sample_format;
    // The decoder offers only layouts that match the file.
    let layout = if matches!(info.alpha_mode, AlphaMode::None) {
        ChannelLayout::Rgb
    } else {
        ChannelLayout::Rgba
    };
    let channels = if layout == ChannelLayout::Rgb { 3 } else { 4 };
    // Pixels come out turned as the file's orientation says, so a rotated
    // file has its width and height swapped.
    let mut width = info.width;
    let mut height = info.height;
    let mut decode_as = |format: PixelFormat| {
        let image = view
            .decoder()
            .decode_oriented(&DecodeRequest::new(format))
            .map_err(jxr_error)?;
        width = image.decoded_region.w;
        height = image.decoded_region.h;
        Ok::<_, EngineError>(image.samples)
    };

    let (samples, bit_depth, color, evidence) = match sample_format {
        SampleFormat::Float16 | SampleFormat::Float32 => {
            let rgba = match sample_format {
                // Half floats decode as they are stored, without a detour
                // through 32-bit floats.
                SampleFormat::Float16 => match decode_as(PixelFormat::F16(layout))? {
                    DecodedSamples::F16(values) => {
                        to_rgba(&values, channels, f16::from_bits, f16::ONE)
                    }
                    _ => return Err(unsupported(sample_format)),
                },
                _ => match decode_as(PixelFormat::F32(layout))? {
                    DecodedSamples::F32(values) => {
                        to_rgba(&values, channels, narrow_to_f16, f16::ONE)
                    }
                    _ => return Err(unsupported(sample_format)),
                },
            };
            let bit_depth = if sample_format == SampleFormat::Float16 {
                16
            } else {
                32
            };
            let color = ColorDescription::embedded(Some(Primaries::SRGB), Transfer::LinearScrgb);
            let evidence = format!(
                "JPEG XR {} pixel format (linear scRGB)",
                label(sample_format)
            );
            (Samples::F16(rgba), bit_depth, color, evidence)
        }
        SampleFormat::Unsigned { bits: 8 } => {
            let DecodedSamples::U8(values) = decode_as(PixelFormat::U8(layout))? else {
                return Err(unsupported(sample_format));
            };
            let rgba = to_rgba(&values, channels, |value| value, u8::MAX);
            let profile = info
                .metadata
                .icc_profile
                .and_then(|range| bytes.get(range.offset..range.offset.checked_add(range.length)?));
            let (color, evidence) = match profile {
                Some(profile) => color_from_icc(profile),
                None => (
                    ColorDescription::srgb(ColorOrigin::FormatDefault),
                    "no color metadata; sRGB is the JPEG XR default".to_owned(),
                ),
            };
            (Samples::U8(rgba), 8, color, evidence)
        }
        other => return Err(unsupported(other)),
    };

    if samples.len() != width as usize * height as usize * 4 {
        return Err(EngineError::Decode(format!(
            "the JPEG XR decoder returned {} values for {width} × {height} pixels",
            samples.len()
        )));
    }
    let mut samples = samples;
    if info.premultiplied_alpha {
        unpremultiply(&mut samples);
    }
    let mut source = SourceInfo::new(SourceFormat::JpegXr, bit_depth);
    // Game Bar captures carry an alpha plane that is always opaque.
    source.has_alpha = channels == 4 && !is_opaque(&samples);
    source.icc_profile = info
        .metadata
        .icc_profile
        .and_then(|range| bytes.get(range.offset..range.offset.checked_add(range.length)?))
        .map(<[u8]>::to_vec);
    source.color_evidence = evidence;
    source.exif = exif::in_jxr(bytes);
    Ok(DecodedImage {
        path: path.to_path_buf(),
        width,
        height,
        samples,
        color,
        gain_map: None,
        source,
    })
}

/// Interleaved RGB or RGBA values to RGBA, converting each value.
fn to_rgba<In: Copy + Sync, Out: Copy + Send + Sync>(
    values: &[In],
    channels: usize,
    convert: impl Fn(In) -> Out + Sync,
    opaque: Out,
) -> Vec<Out> {
    values
        .par_chunks_exact(channels)
        .flat_map_iter(|pixel| {
            let alpha = if channels == 4 {
                convert(pixel[3])
            } else {
                opaque
            };
            [
                convert(pixel[0]),
                convert(pixel[1]),
                convert(pixel[2]),
                alpha,
            ]
        })
        .collect()
}

fn is_opaque(samples: &Samples) -> bool {
    match samples {
        Samples::U8(values) => values.par_chunks_exact(4).all(|pixel| pixel[3] == u8::MAX),
        Samples::U16(values) => values.par_chunks_exact(4).all(|pixel| pixel[3] == u16::MAX),
        Samples::F16(values) => values.par_chunks_exact(4).all(|pixel| pixel[3] >= f16::ONE),
    }
}

/// Divide colors by alpha, as Theia keeps straight alpha.
fn unpremultiply(samples: &mut Samples) {
    match samples {
        Samples::U8(values) => values.par_chunks_exact_mut(4).for_each(|pixel| {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                // A transparent pixel keeps its color.
                if let Some(straight) = (u32::from(*channel) * 255 + alpha / 2).checked_div(alpha) {
                    *channel = straight.min(255) as u8;
                }
            }
        }),
        Samples::U16(_) => {}
        Samples::F16(values) => values.par_chunks_exact_mut(4).for_each(|pixel| {
            let alpha = pixel[3].to_f32();
            if alpha > 0.0 {
                for channel in &mut pixel[..3] {
                    *channel = f16::from_f32(channel.to_f32() / alpha);
                }
            }
        }),
    }
}

/// A 32-bit float to half float. Values beyond the half-float range become
/// its largest value, not infinity; NaN and infinity in the file stay.
fn narrow_to_f16(value: f32) -> f16 {
    let max = f16::MAX.to_f32();
    if value.is_finite() {
        f16::from_f32(value.clamp(-max, max))
    } else {
        f16::from_f32(value)
    }
}

fn label(format: SampleFormat) -> &'static str {
    match format {
        SampleFormat::Float16 => "half float",
        _ => "float",
    }
}

/// Tell a file Theia can't read yet from a damaged one.
fn jxr_error(error: JxrError) -> EngineError {
    match error.kind {
        JxrErrorKind::Unsupported | JxrErrorKind::LimitExceeded { .. } => {
            EngineError::Unsupported(format!("JPEG XR: {error}"))
        }
        _ => EngineError::Decode(format!("the JPEG XR data is damaged: {error}")),
    }
}

fn unsupported(format: SampleFormat) -> EngineError {
    EngineError::Unsupported(format!("JPEG XR samples of type {format:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_beyond_half_float_range_clamp_instead_of_turning_infinite() {
        assert_eq!(narrow_to_f16(1.0e6), f16::MAX);
        assert_eq!(narrow_to_f16(-1.0e6), f16::MIN);
        assert_eq!(narrow_to_f16(2.5), f16::from_f32(2.5));
        assert_eq!(narrow_to_f16(f32::INFINITY), f16::INFINITY);
        assert!(narrow_to_f16(f32::NAN).is_nan());
    }

    #[test]
    fn unsupported_files_are_not_called_damaged() {
        let unsupported = jxr_error(JxrError::new(JxrErrorKind::Unsupported, "test"));
        assert!(matches!(unsupported, EngineError::Unsupported(_)));
        let damaged = jxr_error(JxrError::new(JxrErrorKind::Truncated, "test"));
        assert!(matches!(damaged, EngineError::Decode(_)));
    }
}
