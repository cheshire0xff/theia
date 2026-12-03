use std::path::{Path, PathBuf};

use theia_codecs::{CicpMetadata, DecodedImage, Samples, SourceFormat, load_image_from_path};
use theia_core::color::{ColorOrigin, Primaries, Transfer};

fn test_asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test_assets")
        .join(name)
}

fn load(name: &str) -> DecodedImage {
    load_image_from_path(&test_asset(name))
        .unwrap_or_else(|error| panic!("{name} should decode: {error}"))
}

#[test]
fn decodes_checked_in_assets() {
    for name in [
        "tbgn2c16.png",
        "basn6a08.png",
        "kodim07.png",
        "Shoes-AdobeRGB.jpg",
        "Shoes-sRGB.jpg",
        "P3-sRGB-color-ring.png",
        "R2020-sRGB-color-ring.jpg",
        "hdr_cosmos01650_cicp9-16-9_yuv420_limited_qp10.avif",
        "avif/fox.profile1.10bpc.yuv444.avif",
        "avif/star-8bpc.avif",
        "avif/star-10bpc-with-alpha.avif",
        "avif/star-12bpc-with-alpha.avif",
        "hdr-chart-pq.png",
        "hdr-chart-q98.avif",
        "hdr-chart-ultrahdr.jpg",
    ] {
        let image = load(name);
        assert!(image.width > 0 && image.height > 0, "{name}");
        assert_eq!(
            image.samples.len(),
            image.width as usize * image.height as usize * 4,
            "{name}"
        );
    }
}

#[test]
fn keeps_native_sample_depth() {
    assert!(matches!(load("kodim07.png").samples, Samples::U8(_)));
    assert!(matches!(load("Shoes-sRGB.jpg").samples, Samples::U8(_)));
    assert!(matches!(
        load("avif/star-8bpc.avif").samples,
        Samples::U8(_)
    ));

    let png16 = load("tbgn2c16.png");
    assert!(matches!(png16.samples, Samples::U16(_)));
    assert_eq!(png16.source.bit_depth, 16);

    let avif10 = load("avif/star-10bpc-with-alpha.avif");
    assert!(matches!(avif10.samples, Samples::U16(_)));
    assert_eq!(avif10.source.bit_depth, 10);
}

#[test]
fn decodes_hdr_avif_cicp_metadata() {
    let image = load("hdr_cosmos01650_cicp9-16-9_yuv420_limited_qp10.avif");
    assert_eq!(image.source.format, SourceFormat::Avif);
    assert_eq!(image.source.bit_depth, 10);
    assert_eq!(image.color.primaries, Some(Primaries::REC2020));
    assert_eq!(image.color.transfer, Transfer::Pq);
    assert_eq!(image.color.origin, ColorOrigin::Embedded);
    assert_eq!(
        image.source.cicp,
        Some(CicpMetadata {
            color_primaries: 9,
            transfer_characteristics: 16,
            matrix_coefficients: 9,
            full_range: false,
        })
    );
}

#[test]
fn parses_icc_profiles() {
    for (name, red) in [
        ("Shoes-AdobeRGB.jpg", (0.640, 0.330)),
        ("P3-sRGB-color-ring.png", (0.680, 0.320)),
    ] {
        let image = load(name);
        assert!(image.source.icc_profile.is_some(), "{name}");
        assert_eq!(image.color.origin, ColorOrigin::Embedded, "{name}");
        assert!(matches!(image.color.transfer, Transfer::Icc(_)), "{name}");
        let primaries = image
            .color
            .primaries
            .expect("ICC primaries should be parsed");
        assert!((primaries.red.x - red.0).abs() <= 0.002, "{name}");
        assert!((primaries.red.y - red.1).abs() <= 0.002, "{name}");
    }
}

#[test]
fn untagged_jpeg_is_assumed_srgb() {
    let image = load("Shoes-sRGB.jpg");
    assert_eq!(image.color.origin, ColorOrigin::FormatDefault);
    assert_eq!(image.color.transfer, Transfer::Srgb);
}

/// Known levels in the HDR test chart (`docs/research/scripts/hdr_test_chart.py`),
/// as (x, y, nits). The chart is gray, so every channel carries the level.
const CHART_LEVELS: &[(u32, u32, f32)] = &[
    // Background.
    (40, 40, 5.0),
    // The band that hides the word, and the 1000-nit word itself.
    (300, 150, 203.0),
    // Circles in the highlight ladder.
    (120 + 2 * 170 + 75, 575, 400.0),
    (120 + 5 * 170 + 75, 575, 1000.0),
    (120 + 7 * 170 + 75, 575, 2000.0),
    (120 + 9 * 170 + 75, 575, 10_000.0),
    // Gray steps.
    (320 + 80, 880, 1.0),
    (320 + 2 * 160 + 80, 880, 5.0),
    (320 + 4 * 160 + 80, 880, 20.0),
    (320 + 6 * 160 + 80, 880, 100.0),
    (320 + 7 * 160 + 80, 880, 203.0),
];

fn assert_chart_levels(name: &str, tolerance: f32) {
    let image = load(name);
    assert_eq!((image.width, image.height), (1920, 1080), "{name}");
    assert_eq!(image.color.transfer, Transfer::Pq, "{name}");
    assert_eq!(image.color.primaries, Some(Primaries::REC2020), "{name}");
    for &(x, y, nits) in CHART_LEVELS {
        let [r, g, b, _] = image.pixel(x, y).expect("inside the chart");
        // The SDR white passed in must not matter for PQ.
        let reading = image.color.read([r, g, b], 480.0);
        let error = (reading.nits - nits).abs() / nits;
        assert!(
            error <= tolerance,
            "{name} at ({x}, {y}): {:.2} nits, expected {nits}",
            reading.nits
        );
    }
}

#[test]
fn pq_png_chart_reads_its_nits() {
    let image = load("hdr-chart-pq.png");
    assert!(matches!(image.samples, Samples::U16(_)));
    assert_eq!(image.source.color_evidence, "PNG CICP 9/16/0 full range");
    assert_chart_levels("hdr-chart-pq.png", 0.001);
}

fn pq_code(nits: f32) -> f32 {
    let y = (nits / 10_000.0).powf(2610.0 / 16384.0);
    ((0.835_937_5 + 18.851_562 * y) / (1.0 + 18.6875 * y)).powf(78.843_75)
}

/// Each level decodes to exactly its nearest 10-bit PQ code. Codes are about
/// 1% apart at these levels, so nits are checked within 1%.
#[test]
fn pq_avif_chart_reads_its_nits() {
    assert_chart_levels("hdr-chart-q98.avif", 0.01);
    let image = load("hdr-chart-q98.avif");
    for &(x, y, nits) in CHART_LEVELS {
        let [r, g, b, _] = image.pixel(x, y).expect("inside the chart");
        let nearest = (pq_code(nits) * 1023.0).round();
        for channel in [r, g, b] {
            assert!(
                (channel * 1023.0 - nearest).abs() < 0.01,
                "({x}, {y}): code {:.2}, expected {nearest}",
                channel * 1023.0
            );
        }
    }
}

#[test]
fn reads_avif_hdr_metadata() {
    let image = load("hdr-chart-q98.avif");
    let source = &image.source;
    assert_eq!(source.chroma, Some("4:4:4"));
    assert_eq!(source.color_evidence, "AVIF CICP 9/16/9 full range");
    let level = source.content_light_level.expect("hdrshot writes clli");
    assert_eq!((level.max_cll_nits, level.max_fall_nits), (10_000.0, 140.0));
    let display = source.mastering_display.expect("hdrshot writes mdcv");
    assert_eq!(display.primaries.name(), Some("Rec.2020"));

    let video = load("hdr_cosmos01650_cicp9-16-9_yuv420_limited_qp10.avif");
    assert_eq!(video.source.chroma, Some("4:2:0"));
}
