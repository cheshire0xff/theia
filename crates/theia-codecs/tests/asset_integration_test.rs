use std::path::{Path, PathBuf};

use theia_codecs::analysis::LUMINANCE;
use theia_codecs::{
    CicpMetadata, DecodedImage, Samples, SourceFormat, analyze, load_image_from_path,
};
use theia_core::color::{
    ColorOrigin, Primaries, SCRGB_WHITE_NITS, SdrLook, Transfer, sdr_look_peak,
};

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

/// Theia's SDR look (FR-3.8) on the PQ chart matches the SDR JPEG
/// plugin's JPEG of it, at SDR white 203 and quality 100, 4:4:4. The plugin
/// decodes with hdrshot and computes in numpy; here Theia decodes the chart
/// itself, finds the peak in its statistics and applies theia-core's look.
#[test]
fn the_sdr_look_matches_the_plugins_jpeg() {
    const WHITE: f32 = 203.0;
    let chart = load("hdr-chart-pq.png");
    let reference = load("hdr-chart-pq-sdr-look.jpg");
    assert_eq!(
        (reference.width, reference.height),
        (chart.width, chart.height)
    );
    let top = analyze(&chart, &chart.color)
        .sdr_look_top()
        .expect("the chart has pixels");
    let look = SdrLook::new(sdr_look_peak(top * SCRGB_WHITE_NITS, WHITE, 0.0));
    let to_scrgb = chart.color.to_scrgb_matrix();
    let srgb = |light: f32| {
        if light <= 0.003_130_8 {
            light * 12.92
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        }
    };
    let (mut squares, mut worst, mut samples) = (0.0f64, 0.0f32, 0usize);
    for y in 0..chart.height {
        for x in 0..chart.width {
            let [r, g, b, _] = chart.pixel(x, y).expect("inside the chart");
            let light = to_scrgb
                .multiply_vector_f32(chart.color.linearize([r, g, b]))
                .map(|channel| channel * SCRGB_WHITE_NITS / WHITE);
            let ours = look.apply(light).map(|channel| srgb(channel) * 255.0);
            let [r, g, b, _] = reference.pixel(x, y).expect("inside the JPEG");
            for (ours, theirs) in ours.into_iter().zip([r, g, b]) {
                let difference = ours - theirs * 255.0;
                squares += f64::from(difference * difference);
                worst = worst.max(difference.abs());
                samples += 1;
            }
        }
    }
    let rms = (squares / samples as f64).sqrt();
    // JPEG at quality 100 rounds and blurs a little at the text's edges:
    // 0.38 codes RMS and at most 1.5 codes on 2026-12-11.
    assert!(rms < 0.5, "RMS {rms:.3} codes");
    assert!(worst <= 2.0, "a sample is {worst:.1} codes off");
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

const FORZA_JXR: &str = "Forza Horizon 6 Screenshot 2026.06.13 - 15.16.16.24.jxr";

/// The NVIDIA app's capture decodes as Windows' own codec decodes it
/// (FR-1.1): pixels sampled from WIC's decode, with
/// docs/research/scripts/jxr_dump_wic.ps1 and jxr_sample_wic.py, match within
/// half-float rounding, and so does the mean luminance.
#[test]
fn jpeg_xr_capture_matches_windows_decode() {
    let image = load(FORZA_JXR);
    assert_eq!(image.source.format, SourceFormat::JpegXr);
    assert!(matches!(image.samples, Samples::F16(_)));
    assert_eq!(image.color.primaries, Some(Primaries::SRGB));
    assert_eq!(image.color.transfer, Transfer::LinearScrgb);
    assert_eq!(image.color.origin, ColorOrigin::Embedded);
    assert!(!image.source.has_alpha);

    let reference = std::fs::read_to_string(test_asset("forza-jxr-wic-samples.txt")).unwrap();
    let nits_at = |x: u32, y: u32| image.pixel(x, y).unwrap().map(|value| value * 80.0);
    let mut compared = 0;
    for line in reference.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        match fields[0] {
            "size" => assert_eq!(
                [image.width, image.height],
                [
                    fields[1].parse().unwrap(),
                    fields[2].parse::<u32>().unwrap()
                ]
            ),
            "mean_luminance" => {
                let expected: f64 = fields[1].parse().unwrap();
                let total: f64 = (0..image.height)
                    .flat_map(|y| (0..image.width).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let [r, g, b, _] = nits_at(x, y);
                        f64::from(0.2126 * r + 0.7152 * g + 0.0722 * b)
                    })
                    .sum();
                let mean = total / f64::from(image.width * image.height);
                assert!(
                    (mean - expected).abs() < expected * 1e-3,
                    "mean {mean} vs {expected}"
                );
            }
            _ => {
                let [x, y]: [u32; 2] = [fields[0].parse().unwrap(), fields[1].parse().unwrap()];
                let expected: Vec<f32> = fields[2..5].iter().map(|v| v.parse().unwrap()).collect();
                let actual = nits_at(x, y);
                for channel in 0..3 {
                    let (a, e) = (actual[channel], expected[channel]);
                    assert!(
                        (a - e).abs() <= e.abs() * 2e-3 + 0.01,
                        "pixel {x},{y}: {actual:?} vs WIC {expected:?}"
                    );
                }
                compared += 1;
            }
        }
    }
    assert_eq!(compared, 32 * 18 + 1);
}

/// The chart's statistics (FR-5.4): its brightest level is the maximum, its
/// darkest step the minimum, and the shares above levels between its circles
/// are the pixels the inspector reads above them.
#[test]
fn chart_statistics_match_its_levels() {
    let image = load("hdr-chart-pq.png");
    let analysis = analyze(&image, &image.color);
    let nits = |units: f32| units * SCRGB_WHITE_NITS;
    let maximum = nits(analysis.maximum[LUMINANCE]);
    let minimum = nits(analysis.minimum[LUMINANCE]);
    assert!((maximum - 10_000.0).abs() < 10.0, "maximum {maximum}");
    assert!((minimum - 1.0).abs() < 0.01, "minimum {minimum}");
    assert_eq!(analysis.pixels, 1920 * 1080);
    assert_eq!(analysis.finite_pixels, analysis.pixels);
    assert_eq!(analysis.non_finite_samples, 0);
    // A gray chart in Rec.2020 is inside sRGB.
    assert_eq!(analysis.outside_srgb, 0);

    let mut read = Vec::with_capacity(1920 * 1080);
    for y in 0..image.height {
        for x in 0..image.width {
            let [r, g, b, _] = image.pixel(x, y).unwrap();
            read.push(image.color.read([r, g, b], 203.0).nits);
        }
    }
    // Between the 1000 and 1500, 2000 and 4000, and 4000 and 10,000-nit
    // circles: no pixel is near these levels.
    let mut previous = f64::INFINITY;
    for level in [1200.0, 3000.0, 5000.0] {
        let expected = read.iter().filter(|nits| **nits > level).count() as f64 / read.len() as f64;
        let share = analysis.share_above(level / SCRGB_WHITE_NITS);
        assert!(expected > 0.0 && expected < previous);
        assert!(
            (share - expected).abs() < 1e-9,
            "above {level} nits: {share} vs {expected}"
        );
        previous = expected;
    }
}

/// The capture's statistics agree with Windows' decode: the mean luminance
/// and the brightest pixel of docs/research/scripts/jxr_sample_wic.py.
#[test]
fn jpeg_xr_capture_statistics_match_windows_decode() {
    let image = load(FORZA_JXR);
    let start = std::time::Instant::now();
    let analysis = analyze(&image, &image.color);
    eprintln!("statistics of the 4K capture: {:?}", start.elapsed());

    let reference = std::fs::read_to_string(test_asset("forza-jxr-wic-samples.txt")).unwrap();
    let lines: Vec<&str> = reference
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let mean: f32 = lines
        .iter()
        .find_map(|line| line.strip_prefix("mean_luminance "))
        .unwrap()
        .parse()
        .unwrap();
    // The brightest pixel is written last.
    let brightest: Vec<f32> = lines
        .last()
        .unwrap()
        .split_whitespace()
        .skip(2)
        .map(|v| v.parse().unwrap())
        .collect();
    let peak = 0.2126 * brightest[0] + 0.7152 * brightest[1] + 0.0722 * brightest[2];

    let nits = |units: f32| units * SCRGB_WHITE_NITS;
    let mean_read = nits(analysis.mean[LUMINANCE]);
    let peak_read = nits(analysis.maximum[LUMINANCE]);
    assert!(
        (mean_read - mean).abs() < mean * 1e-3,
        "mean {mean_read} vs {mean}"
    );
    assert!(
        (peak_read - peak).abs() < peak * 2e-3,
        "peak {peak_read} vs {peak}"
    );
    assert_eq!(analysis.non_finite_samples, 0);
}

/// A pixel's luminance in nits, reading a gain-map image as its HDR
/// rendition in full, with relative content's white at `sdr_white`.
fn nits_at(image: &DecodedImage, x: u32, y: u32, sdr_white: f32) -> f32 {
    let [r, g, b, _] = image.pixel(x, y).expect("pixel inside the image");
    image
        .color
        .read_with_gain([r, g, b], image.hdr_pixel_gain(x, y), sdr_white)
        .nits
}

/// The median and 99th percentile of the per-pixel luminance error of
/// `image` against `reference`, over every `step`th pixel each way that the
/// reference shows at `from_nits` or more.
fn luminance_errors(
    image: &DecodedImage,
    reference: &DecodedImage,
    sdr_white: f32,
    step: u32,
    from_nits: f32,
) -> (f32, f32) {
    assert_eq!(
        (image.width, image.height),
        (reference.width, reference.height)
    );
    let mut errors = Vec::new();
    for y in (0..image.height).step_by(step as usize) {
        for x in (0..image.width).step_by(step as usize) {
            let expected = nits_at(reference, x, y, sdr_white);
            if expected >= from_nits {
                let read = nits_at(image, x, y, sdr_white);
                errors.push((read - expected).abs() / expected);
            }
        }
    }
    errors.sort_by(f32::total_cmp);
    let at = |share: f32| errors[((errors.len() - 1) as f32 * share) as usize];
    (at(0.5), at(0.99))
}

/// FR-1.7: the chart's Ultra HDR file, made by hdrshot at SDR white 203,
/// gives back the PQ chart's nits when its gain map applies in full, up
/// to 10,000 nits.
#[test]
fn ultra_hdr_chart_matches_the_pq_chart() {
    let ultra = load("hdr-chart-ultrahdr.jpg");
    let pq = load("hdr-chart-pq.png");
    assert!(ultra.gain_map.is_some());
    assert_eq!(ultra.source.gain_map_problem, None);
    // An 8-bit SDR base holds dark levels to within a few percent: the
    // 5-nit background is 2% off.
    let (median, p99) = luminance_errors(&ultra, &pq, 203.0, 2, 1.0);
    eprintln!("chart from 1 nit: median error {median:.4}, 99th percentile {p99:.4}");
    assert!(median < 0.03, "median error {median}");
    assert!(p99 < 0.1, "99th percentile error {p99}");
    // Above SDR white the gain map carries the light. Its JPEG compression
    // smears the sharp edges of the word and circles, which make the
    // worst percent.
    let (median, p99) = luminance_errors(&ultra, &pq, 203.0, 2, 250.0);
    eprintln!("chart from 250 nits: median error {median:.4}, 99th percentile {p99:.4}");
    assert!(median < 0.01, "median error {median}");
    assert!(p99 < 0.15, "99th percentile error {p99}");

    // The statistics read the HDR rendition: the peak is the PQ chart's.
    let ultra_peak = analyze(&ultra, &ultra.color).maximum[LUMINANCE] * 203.0;
    let pq_peak = analyze(&pq, &pq.color).maximum[LUMINANCE] * SCRGB_WHITE_NITS;
    assert!(
        (ultra_peak - pq_peak).abs() < pq_peak * 0.02,
        "peak {ultra_peak} against {pq_peak}"
    );
}

/// FR-1.7: Zonerama's Ultra HDR made from an AVIF upload has a Rec.2020
/// base with the BT.709 curve in its ICC profile, which hdrshot 2.5.0
/// ignored. Read through it, the file matches its AVIF about as well as
/// hdrshot's own Ultra HDR of the same capture does.
///
/// The files are too large for the repository. Set
/// `THEIA_ULTRA_HDR_SAMPLES` to the folder holding `02a tlou2 Ultra HDR
/// white203.jpg`, `02b tlou2 AVIF q98.avif` and `02c tlou2 Zonerama Ultra
/// HDR from AVIF.jpg`, and run with `--ignored`.
#[test]
#[ignore = "needs THEIA_ULTRA_HDR_SAMPLES"]
fn zonerama_ultra_hdr_decodes_as_well_as_hdrshots() {
    let folder = PathBuf::from(
        std::env::var_os("THEIA_ULTRA_HDR_SAMPLES").expect("THEIA_ULTRA_HDR_SAMPLES is set"),
    );
    let open = |name: &str| {
        load_image_from_path(&folder.join(name))
            .unwrap_or_else(|error| panic!("{name} should decode: {error}"))
    };
    let avif = open("02b tlou2 AVIF q98.avif");
    let hdrshot = open("02a tlou2 Ultra HDR white203.jpg");
    let zonerama = open("02c tlou2 Zonerama Ultra HDR from AVIF.jpg");
    let primaries = zonerama
        .color
        .primaries
        .expect("the ICC profile has primaries");
    assert_eq!(primaries.name(), Some("Rec.2020"), "{primaries:?}");
    assert!(matches!(zonerama.color.transfer, Transfer::Icc(_)));
    let map = zonerama
        .gain_map
        .as_ref()
        .expect("Zonerama's file has a map");
    assert_eq!(map.channels, 3);

    let (hdrshot_median, hdrshot_p99) = luminance_errors(&hdrshot, &avif, 203.0, 3, 1.0);
    let (zonerama_median, zonerama_p99) = luminance_errors(&zonerama, &avif, 203.0, 3, 1.0);
    eprintln!(
        "against the AVIF: hdrshot median {hdrshot_median:.4}, 99th {hdrshot_p99:.4}; \
         Zonerama median {zonerama_median:.4}, 99th {zonerama_p99:.4}"
    );
    assert!(zonerama_median < 0.05, "Zonerama median {zonerama_median}");
    assert!(
        zonerama_median < hdrshot_median * 1.5,
        "Zonerama median {zonerama_median} against hdrshot's {hdrshot_median}"
    );
}
