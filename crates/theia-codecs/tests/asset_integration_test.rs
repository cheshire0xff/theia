use std::path::Path;

use theia_codecs::{BitDepth, CicpMetadata, load_image_from_path};
use theia_core::color::{EotfType, ProfilePreset, TransferFunction};

fn test_assets_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets")
}

#[test]
fn discovers_and_decodes_checked_in_assets() {
    let test_assets = test_assets_dir();
    let assets = [
        test_assets.join("tbgn2c16.png"),
        test_assets.join("Shoes-AdobeRGB.jpg"),
        test_assets.join("P3-sRGB-color-ring.png"),
        test_assets.join("hdr_cosmos01650_cicp9-16-9_yuv420_limited_qp10.avif"),
    ];

    for path in assets {
        let image = load_image_from_path(&path).expect("sample image should decode");
        assert!(image.width > 0);
        assert!(image.height > 0);
        assert!((1..=4).contains(&image.channels));
        assert_eq!(image.linear.len(), (image.width * image.height * 4) as usize);
        assert_eq!(image.encoded.len(), image.linear.len());
        assert!(image.linear.as_slice().iter().all(|sample| sample.is_finite()));
        assert!(image
            .encoded
            .as_slice()
            .iter()
            .all(|sample| sample.is_finite() && (0.0..=1.0).contains(sample)));
    }
}

#[test]
fn decodes_hdr_avif_cicp_metadata() {
    let image = load_image_from_path(
        &test_assets_dir().join("hdr_cosmos01650_cicp9-16-9_yuv420_limited_qp10.avif"),
    )
    .expect("HDR AVIF should decode");

    assert_eq!(image.bit_depth, BitDepth::Ten);
    assert_eq!(image.color.primaries, Some(ProfilePreset::Rec2020.definition()));
    assert_eq!(image.color.eotf, EotfType::Pq);
    assert_eq!(
        image.color.cicp,
        Some(CicpMetadata {
            color_primaries: 9,
            transfer_characteristics: 16,
            matrix_coefficients: 9,
            full_range: false,
        })
    );
    assert!(image.encoded.as_slice().iter().all(|sample| sample.is_finite()));
    assert!(image.linear.as_slice().iter().all(|sample| sample.is_finite()));
    assert!(image.color.color_description.contains("PQ"));
}

#[test]
fn preserves_sixteen_bit_sample_metadata() {
    let image = load_image_from_path(&test_assets_dir().join("tbgn2c16.png"))
        .expect("16-bit PNG should decode");
    assert_eq!(image.bit_depth, BitDepth::Sixteen);
    assert_eq!(image.linear.len(), (image.width * image.height * 4) as usize);
}

#[test]
fn parses_adobe_rgb_colorant_tags() {
    let image = load_image_from_path(&test_assets_dir().join("Shoes-AdobeRGB.jpg"))
        .expect("Adobe RGB JPEG should decode");
    assert!(image.color.embedded_profile);
    assert!(image.color.icc_profile_parsed);
    assert_eq!(image.color.source_transfer, TransferFunction::Icc);
    assert!(image.color.transfer_lut.is_some());
    let primaries = image.color.primaries.expect("ICC primaries should be parsed");
    assert!((primaries.red.x - 0.6400).abs() <= 0.002);
    assert!((primaries.red.y - 0.3300).abs() <= 0.002);
}

#[test]
fn parses_display_p3_colorant_tags() {
    let image = load_image_from_path(&test_assets_dir().join("P3-sRGB-color-ring.png"))
        .expect("Display P3 PNG should decode");
    assert!(image.color.embedded_profile);
    assert!(image.color.icc_profile_parsed);
    assert_eq!(image.color.source_transfer, TransferFunction::Icc);
    assert!(image.color.transfer_lut.is_some());
    let primaries = image.color.primaries.expect("ICC primaries should be parsed");
    assert!((primaries.red.x - 0.6800).abs() <= 0.002);
    assert!((primaries.red.y - 0.3200).abs() <= 0.002);
}

#[test]
fn creates_a_matrix_for_every_supported_profile() {
    for profile in ProfilePreset::ALL {
        let matrix = profile.matrix_to_scrgb();
        let transformed = matrix.multiply_vector([1.0, 0.0, 0.0]);
        assert!(transformed.iter().all(|value| value.is_finite()));
        assert!(profile.transfer_function().uniform_value().is_finite());
    }
}