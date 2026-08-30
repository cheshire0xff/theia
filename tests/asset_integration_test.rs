use std::path::Path;

use theia::assets::AssetScanner;
use theia::color::ColorProfile;
use theia::decoder::{BitDepth, load_image_from_path};

fn test_assets_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("test_assets")
}

#[test]
fn discovers_and_decodes_checked_in_assets() {
    let assets = AssetScanner::discover_local_assets(&test_assets_dir());
    assert!(
        assets.len() >= 8,
        "expected the checked-in sample image set"
    );

    let extensions = assets
        .iter()
        .filter_map(|path| path.extension().and_then(|extension| extension.to_str()))
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>();
    assert!(extensions.iter().any(|extension| extension == "png"));
    assert!(extensions.iter().any(|extension| extension == "jpg"));

    for path in assets {
        let image = load_image_from_path(&path).expect("sample image should decode");
        assert!(image.width > 0);
        assert!(image.height > 0);
        assert!((1..=4).contains(&image.channels));
        assert_eq!(
            image.pixels.len(),
            (image.width * image.height * 4) as usize
        );
        assert_eq!(image.encoded_pixels.len(), image.pixels.len());
        assert!(image.pixels.iter().all(|sample| sample.is_finite()));
    }
}

#[test]
fn preserves_sixteen_bit_sample_metadata() {
    let image = load_image_from_path(&test_assets_dir().join("tbgn2c16.png"))
        .expect("16-bit PNG should decode");
    assert_eq!(image.bit_depth, BitDepth::Sixteen);
    assert_eq!(
        image.pixels.len(),
        (image.width * image.height * 4) as usize
    );
}

#[test]
fn parses_adobe_rgb_colorant_tags() {
    let image = load_image_from_path(&test_assets_dir().join("Shoes-AdobeRGB.jpg"))
        .expect("Adobe RGB JPEG should decode");
    assert!(image.embedded_profile);
    assert!(image.icc_profile_parsed);
    assert_eq!(image.color_profile, ColorProfile::AdobeRgb);
    assert!((image.primaries.red.x - 0.6400).abs() <= 0.002);
    assert!((image.primaries.red.y - 0.3300).abs() <= 0.002);
}

#[test]
fn parses_display_p3_colorant_tags() {
    let image = load_image_from_path(&test_assets_dir().join("P3-sRGB-color-ring.png"))
        .expect("Display P3 PNG should decode");
    assert!(image.embedded_profile);
    assert!(image.icc_profile_parsed);
    assert_eq!(image.color_profile, ColorProfile::DisplayP3);
    assert!((image.primaries.red.x - 0.6800).abs() <= 0.002);
    assert!((image.primaries.red.y - 0.3200).abs() <= 0.002);
}

#[test]
fn creates_a_matrix_for_every_supported_profile() {
    for profile in ColorProfile::ALL {
        let matrix = profile.matrix_to_scrgb();
        let transformed = matrix.multiply_vector([1.0, 0.0, 0.0]);
        assert!(transformed.iter().all(|value| value.is_finite()));
        assert!(profile.transfer_function().is_finite());
    }
}
