use std::path::Path;

use rgb::{Rgb, Rgba};
use zenavif::{DecoderConfig, ImageInfo, ManagedAvifDecoder, PixelBuffer, Unstoppable};
use zenpixels::PixelDescriptor;

use theia_core::color::{
    EotfType, IccTransferLut, Primaries, ProfilePreset, TransferFunction, eotf_rgb, linearize_rgb,
};

use super::{
    BitDepth, CicpMetadata, DecodedImage, EncodedRgba, EngineError, LinearRgba, SourceColorState,
    detect_colorimetry,
};

const AVIF_DECODE_STACK_SIZE: usize = 8 * 1024 * 1024;

pub fn load_avif_from_path(path: &Path) -> Result<DecodedImage, EngineError> {
    let path = path.to_owned();
    std::thread::Builder::new()
        .name("theia-avif-decode".to_owned())
        .stack_size(AVIF_DECODE_STACK_SIZE)
        .spawn(move || load_avif_from_path_inner(&path))
        .map_err(|error| {
            EngineError::Unsupported(format!("could not start AVIF decoder: {error}"))
        })?
        .join()
        .map_err(|_| EngineError::Unsupported("AVIF decoder thread panicked".to_owned()))?
}

fn load_avif_from_path_inner(path: &Path) -> Result<DecodedImage, EngineError> {
    let data = std::fs::read(path)?;
    let mut decoder = ManagedAvifDecoder::new(&data, &DecoderConfig::default())
        .map_err(|error| EngineError::Unsupported(format!("AVIF decoder: {error}")))?;
    let (pixels, info) = decoder
        .decode_full(&Unstoppable)
        .map_err(|error| EngineError::Unsupported(format!("AVIF decode: {error}")))?;

    decode_pixels(path, pixels, &info)
}

fn decode_pixels(
    path: &Path,
    pixels: PixelBuffer,
    info: &ImageInfo,
) -> Result<DecodedImage, EngineError> {
    let bit_depth = match info.bit_depth {
        8 => BitDepth::Eight,
        10 => BitDepth::Ten,
        12 => BitDepth::Twelve,
        depth => {
            return Err(EngineError::Unsupported(format!(
                "AVIF uses unsupported {depth}-bit channels"
            )));
        }
    };
    let cicp = CicpMetadata {
        color_primaries: info.color_primaries.0,
        transfer_characteristics: info.transfer_characteristics.0,
        matrix_coefficients: info.matrix_coefficients.0,
        full_range: matches!(info.color_range, zenavif::ColorRange::Full),
    };
    let eotf = eotf_for_transfer(cicp.transfer_characteristics);
    let cicp_source_transfer = source_transfer_for_cicp(cicp.transfer_characteristics);
    let cicp_primaries = primaries_for_cicp(cicp.color_primaries);
    let (primaries, color_description, icc_profile_parsed, icc_transfer_lut) =
        if let Some(icc) = info.icc_profile.as_deref() {
            let detected = detect_colorimetry(None, None, bit_depth, Some(icc));
            if detected.primaries.is_some() {
                (
                    detected.primaries,
                    detected.color_description,
                    detected.icc_profile_parsed,
                    detected.transfer_lut,
                )
            } else if cicp_primaries.is_some() {
                (
                    cicp_primaries,
                    format!(
                        "{} (invalid ICC profile)",
                        cicp_primaries_label(cicp.color_primaries)
                    ),
                    false,
                    detected.transfer_lut,
                )
            } else {
                (
                    None,
                    detected.color_description,
                    false,
                    detected.transfer_lut,
                )
            }
        } else {
            (
                cicp_primaries,
                cicp_primaries_label(cicp.color_primaries).to_owned(),
                false,
                None,
            )
        };
    let (source_transfer, transfer_lut) = if eotf == EotfType::LinearSrgb {
        if let Some(transfer_lut) = icc_transfer_lut {
            (TransferFunction::Icc, Some(transfer_lut))
        } else {
            (cicp_source_transfer, None)
        }
    } else {
        (cicp_source_transfer, None)
    };

    let pixel_count = pixels.width() as usize * pixels.height() as usize;
    let mut encoded_pixels = Vec::with_capacity(pixel_count * 4);
    let mut linear_pixels = Vec::with_capacity(pixel_count * 4);
    append_pixel_buffer(
        &pixels,
        info.bit_depth,
        eotf,
        source_transfer,
        transfer_lut.as_ref(),
        &mut encoded_pixels,
        &mut linear_pixels,
    )?;

    Ok(DecodedImage {
        path: path.to_owned(),
        width: pixels.width() as u32,
        height: pixels.height() as u32,
        channels: 4,
        bit_depth,
        encoded: EncodedRgba::from_samples(encoded_pixels),
        linear: LinearRgba::from_samples(linear_pixels),
        color: SourceColorState {
            color_description: format!("{color_description} / {}", eotf.label()),
            primaries,
            eotf,
            source_transfer,
            transfer_lut,
            cicp: Some(cicp),
            embedded_profile: info.icc_profile.is_some(),
            icc_profile_parsed,
        },
    })
}

fn append_pixel_buffer(
    pixels: &PixelBuffer,
    bit_depth: u8,
    eotf: EotfType,
    source_transfer: TransferFunction,
    transfer_lut: Option<&IccTransferLut>,
    encoded_pixels: &mut Vec<f32>,
    linear_pixels: &mut Vec<f32>,
) -> Result<(), EngineError> {
    let descriptor = pixels.descriptor();
    if descriptor.layout_compatible(PixelDescriptor::RGB8) {
        let image = pixels
            .try_as_imgref::<Rgb<u8>>()
            .ok_or_else(|| EngineError::Unsupported("invalid RGB8 AVIF buffer".to_owned()))?;
        for pixel in image.buf().iter() {
            append_encoded_pixel(
                [
                    f32::from(pixel.r) / 255.0,
                    f32::from(pixel.g) / 255.0,
                    f32::from(pixel.b) / 255.0,
                    1.0,
                ],
                eotf,
                source_transfer,
                transfer_lut,
                encoded_pixels,
                linear_pixels,
            );
        }
        return Ok(());
    }
    if descriptor.layout_compatible(PixelDescriptor::RGBA8) {
        let image = pixels
            .try_as_imgref::<Rgba<u8>>()
            .ok_or_else(|| EngineError::Unsupported("invalid RGBA8 AVIF buffer".to_owned()))?;
        for pixel in image.buf().iter() {
            append_encoded_pixel(
                [
                    f32::from(pixel.r) / 255.0,
                    f32::from(pixel.g) / 255.0,
                    f32::from(pixel.b) / 255.0,
                    f32::from(pixel.a) / 255.0,
                ],
                eotf,
                source_transfer,
                transfer_lut,
                encoded_pixels,
                linear_pixels,
            );
        }
        return Ok(());
    }
    if descriptor.layout_compatible(PixelDescriptor::RGB16) {
        let image = pixels
            .try_as_imgref::<Rgb<u16>>()
            .ok_or_else(|| EngineError::Unsupported("invalid RGB16 AVIF buffer".to_owned()))?;
        for pixel in image.buf().iter() {
            append_encoded_pixel(
                [
                    normalize_high_depth_sample(pixel.r, bit_depth),
                    normalize_high_depth_sample(pixel.g, bit_depth),
                    normalize_high_depth_sample(pixel.b, bit_depth),
                    1.0,
                ],
                eotf,
                source_transfer,
                transfer_lut,
                encoded_pixels,
                linear_pixels,
            );
        }
        return Ok(());
    }
    if descriptor.layout_compatible(PixelDescriptor::RGBA16) {
        let image = pixels
            .try_as_imgref::<Rgba<u16>>()
            .ok_or_else(|| EngineError::Unsupported("invalid RGBA16 AVIF buffer".to_owned()))?;
        for pixel in image.buf().iter() {
            append_encoded_pixel(
                [
                    normalize_high_depth_sample(pixel.r, bit_depth),
                    normalize_high_depth_sample(pixel.g, bit_depth),
                    normalize_high_depth_sample(pixel.b, bit_depth),
                    normalize_high_depth_sample(pixel.a, bit_depth),
                ],
                eotf,
                source_transfer,
                transfer_lut,
                encoded_pixels,
                linear_pixels,
            );
        }
        return Ok(());
    }

    Err(EngineError::Unsupported(format!(
        "unsupported AVIF pixel layout: {descriptor:?}"
    )))
}

fn append_encoded_pixel(
    encoded: [f32; 4],
    eotf: EotfType,
    source_transfer: TransferFunction,
    transfer_lut: Option<&IccTransferLut>,
    encoded_pixels: &mut Vec<f32>,
    linear_pixels: &mut Vec<f32>,
) {
    encoded_pixels.extend_from_slice(&encoded);
    let linear = if eotf == EotfType::LinearSrgb {
        transfer_lut
            .map(|lut| lut.linearize_rgb([encoded[0], encoded[1], encoded[2]]))
            .unwrap_or_else(|| linearize_rgb([encoded[0], encoded[1], encoded[2]], source_transfer))
    } else {
        eotf_rgb([encoded[0], encoded[1], encoded[2]], eotf)
    };
    linear_pixels.extend_from_slice(&[linear[0], linear[1], linear[2], encoded[3]]);
}

/// zenavif expands 10/12-bit output to u16 with LSB replication. Recovering
/// the native integer first makes the normalization denominator explicit:
/// 10-bit samples divide by 1023, and 12-bit samples divide by 4095.
fn normalize_high_depth_sample(expanded: u16, bit_depth: u8) -> f32 {
    let shift = 16 - bit_depth;
    let native = expanded >> shift;
    let maximum = (1u32 << bit_depth) - 1;
    f32::from(native) / maximum as f32
}

fn primaries_for_cicp(value: u8) -> Option<Primaries> {
    match value {
        9 => Some(ProfilePreset::Rec2020.definition()),
        12 => Some(ProfilePreset::DisplayP3.definition()),
        1 => Some(ProfilePreset::Srgb.definition()),
        _ => return None,
    }
}

fn cicp_primaries_label(value: u8) -> &'static str {
    match value {
        1 => "CICP sRGB / Rec.709",
        9 => "CICP Rec.2020",
        12 => "CICP Display P3",
        _ => "Unknown CICP primaries",
    }
}

fn eotf_for_transfer(value: u8) -> EotfType {
    match value {
        16 => EotfType::Pq,
        18 => EotfType::Hlg,
        _ => EotfType::LinearSrgb,
    }
}

fn source_transfer_for_cicp(value: u8) -> TransferFunction {
    match value {
        1 | 6 | 13 => TransferFunction::Srgb,
        8 => TransferFunction::Linear,
        14 | 15 => TransferFunction::Rec2020,
        _ => TransferFunction::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_native_high_depth_endpoints() {
        assert_eq!(normalize_high_depth_sample(0, 10), 0.0);
        assert_eq!(normalize_high_depth_sample(0xFFC0, 10), 1.0);
        assert_eq!(normalize_high_depth_sample(0, 12), 0.0);
        assert_eq!(normalize_high_depth_sample(0xFFF0, 12), 1.0);
    }

    #[test]
    fn maps_hdr_cicp_transfers() {
        assert_eq!(eotf_for_transfer(16), EotfType::Pq);
        assert_eq!(eotf_for_transfer(18), EotfType::Hlg);
        assert_eq!(eotf_for_transfer(13), EotfType::LinearSrgb);
    }
}
