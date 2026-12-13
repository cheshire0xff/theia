//! The Ultra HDR plugin on the test images, read back with Theia's own
//! decoder: its base is the SDR JPEG, its gain map brings back the HDR
//! picture, and an SDR image is refused.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use theia_codecs::{DecodedImage, GainMapMetadata, load_image_from_path};
use theia_plugins::ultra_hdr::{self, Settings};
use theia_plugins::{Error, Job, sdr_jpeg};

fn test_asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test_assets")
        .join(name)
}

fn load(path: &Path) -> DecodedImage {
    load_image_from_path(path)
        .unwrap_or_else(|error| panic!("{} should decode: {error}", path.display()))
}

/// A folder of its own for each test.
fn scratch(test: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("theia ultra hdr {test} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Convert `input` into `folder`, with the lines it said.
fn convert(
    input: &Path,
    folder: &Path,
    settings: &Settings,
) -> (Result<PathBuf, Error>, Vec<String>) {
    let output = ultra_hdr::output(input, Some(folder), theia_plugins::DEFAULT_NAME, settings);
    let said = Mutex::new(Vec::new());
    let progress = |line: &str| said.lock().unwrap().push(line.to_owned());
    let stop = AtomicBool::new(false);
    let result = ultra_hdr::convert(input, &output, settings, &Job::new(&progress, &stop));
    (result.map(|()| output), said.into_inner().unwrap())
}

/// The light of a pixel in sRGB primaries, as multiples of `white` nits:
/// of the HDR picture, for a file with a gain map.
fn light(image: &DecodedImage, x: u32, y: u32, white: f32) -> [f32; 3] {
    let color = &image.color;
    let [r, g, b, _] = image.pixel(x, y).unwrap();
    let linear = color.linearize_with_gain([r, g, b], image.hdr_pixel_gain(x, y));
    let scale = color.luminance().unit_nits(white) / white;
    color
        .to_scrgb_matrix()
        .multiply_vector_f32(linear)
        .map(|channel| channel * scale)
}

/// How far the HDR picture read back from `written` is from `original`'s,
/// in stops, per channel: the mean, and what 99% of the samples are
/// within. Light outside sRGB, which the base can't hold, counts as
/// clipped to it, and black is lifted by the gain map's offset.
fn hdr_error(written: &DecodedImage, original: &DecodedImage, white: f32) -> (f32, f32) {
    let most = 10_000.0 / white;
    let mut errors = Vec::new();
    for y in 0..original.height {
        for x in 0..original.width {
            let back = light(written, x, y, white);
            let wanted = light(original, x, y, white);
            for (back, wanted) in back.into_iter().zip(wanted) {
                let wanted = wanted.clamp(0.0, most);
                errors.push(((back + 1.0 / 64.0) / (wanted + 1.0 / 64.0)).log2().abs());
            }
        }
    }
    let mean = errors.iter().sum::<f32>() / errors.len() as f32;
    errors.sort_by(f32::total_cmp);
    (mean, errors[errors.len() * 99 / 100])
}

/// A copy of `asset` in `folder`, modified at a known time, and that time
/// as EXIF writes it: the local time and its offset.
fn dated_copy(asset: &str, folder: &Path) -> (PathBuf, String, String) {
    let input = folder.join(asset);
    std::fs::copy(test_asset(asset), &input).unwrap();
    // 2025-08-31 17:49:52 UTC.
    let taken = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_756_662_592);
    let file = std::fs::File::options().write(true).open(&input).unwrap();
    file.set_modified(taken).unwrap();
    let (stamp, offset) = theia_plugins::exif::local_time(taken).unwrap();
    (input, stamp, offset)
}

/// Where `needle` first is in `bytes`.
fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes
        .windows(needle.len())
        .position(|window| window == needle)
}

/// The base carries the capture date in EXIF, before the XMP and the MPF
/// index, and the gain map is still found: MPF's offsets count the EXIF.
#[test]
fn the_base_carries_the_capture_date_in_exif() {
    let folder = scratch("exif");
    let (input, stamp, offset) = dated_copy("hdr-chart-pq.png", &folder);
    let (written, _) = convert(&input, &folder, &Settings::default());
    let written = written.expect("the chart converts");
    let bytes = std::fs::read(&written).unwrap();
    let exif = find(&bytes, b"Exif\0\0").expect("EXIF");
    let xmp = find(&bytes, b"http://ns.adobe.com/xap/1.0/").expect("XMP");
    let mpf = find(&bytes, b"MPF\0").expect("MPF");
    assert!(exif < xmp && xmp < mpf, "EXIF {exif}, XMP {xmp}, MPF {mpf}");
    let head = String::from_utf8_lossy(&bytes[..exif + 1000]);
    assert_eq!(head.matches(&stamp).count(), 3);
    assert_eq!(head.matches(&offset).count(), 3);
    let ultra = load(&written);
    let map = ultra.gain_map.as_ref().expect("a gain map");
    assert_eq!((map.width, map.height), (1920, 1080));
    let _ = std::fs::remove_dir_all(&folder);
}

/// The chart, read back: the base is the SDR JPEG's at the same settings,
/// pixel for pixel, and the gain map, three channels of it, brings the
/// HDR picture back within the error of an 8-bit map in a JPEG.
#[test]
fn the_base_is_the_sdr_jpeg_and_the_map_brings_back_the_hdr_picture() {
    let folder = scratch("chart");
    let chart = test_asset("hdr-chart-pq.png");
    let settings = Settings::default();
    let (written, said) = convert(&chart, &folder, &settings);
    let written = written.expect("the chart converts");
    assert_eq!(
        written.file_name().unwrap().to_string_lossy(),
        "hdr-chart-pq white203 peak800 q95 gm90 s1.jpg"
    );
    assert_eq!(
        said,
        [
            "Reading",
            "Measuring",
            "Tone mapping",
            "Encoding",
            "Writing"
        ]
    );
    let ultra = load(&written);
    let map = ultra.gain_map.as_ref().expect("a gain map");
    assert_eq!(
        (map.width, map.height, map.channels, map.metadata),
        (1920, 1080, 3, GainMapMetadata::Iso)
    );
    assert!(map.params.base_is_sdr());

    let sdr_output = sdr_jpeg::output(
        &chart,
        Some(&folder),
        theia_plugins::DEFAULT_NAME,
        &settings.base(),
    );
    let stop = AtomicBool::new(false);
    sdr_jpeg::convert(
        &chart,
        &sdr_output,
        &settings.base(),
        &Job::new(&|_| {}, &stop),
    )
    .unwrap();
    let sdr = load(&sdr_output);
    for y in 0..sdr.height {
        for x in 0..sdr.width {
            assert_eq!(ultra.pixel(x, y), sdr.pixel(x, y), "the base at {x}, {y}");
        }
    }

    let (mean, most) = hdr_error(&ultra, &load(&chart), 203.0);
    println!("{mean:.4} stops on average, 99% within {most:.4}");
    assert!(mean < 0.02, "{mean} stops on average");
    assert!(most < 0.1, "99% within {most} stops");
    let _ = std::fs::remove_dir_all(&folder);
}

/// At scale 4 the map is a quarter of the width and the height, and still
/// brings the picture back, less sharply.
#[test]
fn a_smaller_map_still_brings_back_the_picture() {
    let folder = scratch("scale 4");
    let chart = test_asset("hdr-chart-pq.png");
    let settings = Settings {
        map_scale: 4,
        ..Settings::default()
    };
    let (written, _) = convert(&chart, &folder, &settings);
    let ultra = load(&written.expect("the chart converts"));
    let map = ultra.gain_map.as_ref().expect("a gain map");
    assert_eq!((map.width, map.height), (480, 270));
    let (mean, _) = hdr_error(&ultra, &load(&chart), 203.0);
    println!("{mean:.4} stops on average");
    assert!(mean < 0.1, "{mean} stops on average");
    let _ = std::fs::remove_dir_all(&folder);
}

/// hdrshot's Ultra HDR chart converts from its HDR picture, as the SDR
/// JPEG does.
#[test]
fn an_ultra_hdr_file_converts_again() {
    let folder = scratch("again");
    let input = test_asset("hdr-chart-ultrahdr.jpg");
    let (written, _) = convert(&input, &folder, &Settings::default());
    let ultra = load(&written.expect("the Ultra HDR chart converts"));
    let (mean, _) = hdr_error(&ultra, &load(&input), 203.0);
    assert!(mean < 0.02, "{mean} stops on average");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_sdr_image_is_refused_and_nothing_written() {
    let folder = scratch("sdr");
    let (written, _) = convert(&test_asset("kodim07.png"), &folder, &Settings::default());
    assert_eq!(written, Err(Error::NotHdr));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&folder);
}

/// The NVIDIA app's 4K JPEG XR capture: how long it takes.
#[test]
fn converts_a_4k_capture() {
    let folder = scratch("capture");
    let input = test_asset("Forza Horizon 6 Screenshot 2026.06.13 - 15.16.16.24.jxr");
    let start = std::time::Instant::now();
    let (written, _) = convert(&input, &folder, &Settings::default());
    let written = written.expect("the capture converts");
    println!("{:.2} s", start.elapsed().as_secs_f64());
    let ultra = load(&written);
    assert_eq!((ultra.width, ultra.height), (3840, 2160));
    assert!(ultra.gain_map.is_some());
    let _ = std::fs::remove_dir_all(&folder);
}
