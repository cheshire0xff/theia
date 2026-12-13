//! The SDR JPEG plugin on the test images: its JPEG of the HDR chart
//! against the Python plugin's (step 8d), and the cases it refuses.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use theia_codecs::{DecodedImage, load_image_from_path};
use theia_plugins::sdr_jpeg::{self, Settings};
use theia_plugins::{Error, Job};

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
    let folder = std::env::temp_dir().join(format!("theia sdr jpeg {test} {}", std::process::id()));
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
    let output = sdr_jpeg::output(input, Some(folder), theia_plugins::DEFAULT_NAME, settings);
    let said = Mutex::new(Vec::new());
    let progress = |line: &str| said.lock().unwrap().push(line.to_owned());
    let stop = AtomicBool::new(false);
    let result = sdr_jpeg::convert(input, &output, settings, &Job::new(&progress, &stop));
    (result.map(|()| output), said.into_inner().unwrap())
}

/// The Python plugin wrote `hdr-chart-pq-sdr-look.jpg` from the PQ chart
/// at SDR white 203, with hdrshot decoding it. Both JPEGs are at quality
/// 100, so what is left is rounding, hdrshot's 16-bit PNG in between and
/// the peak read from a histogram rather than every pixel.
#[test]
fn the_chart_matches_the_python_plugins_jpeg() {
    let folder = scratch("chart");
    let settings = Settings {
        quality: 100,
        ..Settings::default()
    };
    let (written, said) = convert(&test_asset("hdr-chart-pq.png"), &folder, &settings);
    let written = written.expect("the chart converts");
    assert_eq!(
        written.file_name().unwrap().to_string_lossy(),
        "hdr-chart-pq white203 peak800 q100.jpg"
    );
    assert_eq!(said, ["Reading", "Measuring", "Tone mapping", "Writing"]);

    let ours = load(&written);
    let theirs = load(&test_asset("hdr-chart-pq-sdr-look.jpg"));
    assert_eq!((ours.width, ours.height), (theirs.width, theirs.height));
    let (mut squares, mut worst, mut samples) = (0.0f64, 0.0f32, 0usize);
    for y in 0..ours.height {
        for x in 0..ours.width {
            let [r, g, b, _] = ours.pixel(x, y).unwrap();
            let [tr, tg, tb, _] = theirs.pixel(x, y).unwrap();
            for (a, b) in [r, g, b].into_iter().zip([tr, tg, tb]) {
                let difference = (a - b) * 255.0;
                squares += f64::from(difference * difference);
                worst = worst.max(difference.abs());
                samples += 1;
            }
        }
    }
    let rms = (squares / samples as f64).sqrt();
    // On 2026-12-11 they were the same, pixel for pixel: both write the
    // same 8-bit values, with libjpeg's tables and DCT.
    println!("RMS {rms:.3} codes, at most {worst:.1}");
    assert!(rms < 0.6, "RMS {rms:.3} codes");
    assert!(worst <= 3.0, "a sample is {worst:.1} codes off");

    // The comparison sees a change: at SDR white 300 the chart is darker.
    let darker = Settings {
        sdr_white_nits: 300,
        ..settings
    };
    let darker = load(
        &convert(&test_asset("hdr-chart-pq.png"), &folder, &darker)
            .0
            .unwrap(),
    );
    let sum = |image: &DecodedImage| -> f64 {
        (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .map(|(x, y)| f64::from(image.pixel(x, y).unwrap()[1]))
            .sum()
    };
    assert!(sum(&darker) < sum(&ours) * 0.95);
    let _ = std::fs::remove_dir_all(&folder);
}

/// The JPEG sorts with its capture: it has the capture's modified time.
#[test]
fn keeps_the_images_modified_time() {
    let folder = scratch("time");
    let input = test_asset("hdr-chart-q98.avif");
    let (written, _) = convert(&input, &folder, &Settings::default());
    let written = written.expect("the AVIF chart converts");
    let modified = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
    assert_eq!(modified(&written), modified(&input));
    let _ = std::fs::remove_dir_all(&folder);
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

/// The JPEG carries the capture date, the image's modified time, in EXIF,
/// right after its JFIF segment, so photo services date it.
#[test]
fn carries_the_capture_date_in_exif() {
    let folder = scratch("exif");
    let (input, stamp, offset) = dated_copy("hdr-chart-q98.avif", &folder);
    let (written, _) = convert(&input, &folder, &Settings::default());
    let bytes = std::fs::read(written.expect("the AVIF chart converts")).unwrap();
    let jfif_end = 4 + usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    assert_eq!(&bytes[jfif_end..jfif_end + 2], &[0xFF, 0xE1]);
    assert_eq!(find(&bytes, b"Exif\0\0"), Some(jfif_end + 4));
    let text = String::from_utf8_lossy(&bytes[..2000]);
    assert_eq!(
        text.matches(&stamp).count(),
        3,
        "DateTime, Original, Digitized"
    );
    assert_eq!(text.matches(&offset).count(), 3);

    let _ = std::fs::remove_dir_all(&folder);
}

/// An Ultra HDR file converts from its HDR picture, the gain map applied
/// in full. Its own SDR image is the base, which an SDR JPEG would only
/// copy.
#[test]
fn an_ultra_hdr_file_converts_from_its_hdr_picture() {
    let folder = scratch("gain map");
    let (written, _) = convert(
        &test_asset("hdr-chart-ultrahdr.jpg"),
        &folder,
        &Settings::default(),
    );
    let written = load(&written.expect("the Ultra HDR chart converts"));
    let base = load(&test_asset("hdr-chart-ultrahdr.jpg"));
    // Somewhere the HDR picture rolls off differently from the base.
    let differs = (0..written.height).step_by(7).any(|y| {
        (0..written.width).step_by(7).any(|x| {
            let [a, ..] = written.pixel(x, y).unwrap();
            let [b, ..] = base.pixel(x, y).unwrap();
            (a - b).abs() * 255.0 > 8.0
        })
    });
    assert!(differs, "the JPEG is the base image");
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

#[test]
fn a_stopped_conversion_writes_nothing() {
    let folder = scratch("stopped");
    let input = test_asset("hdr-chart-pq.png");
    let output = sdr_jpeg::output(
        &input,
        Some(&folder),
        theia_plugins::DEFAULT_NAME,
        &Settings::default(),
    );
    let stop = AtomicBool::new(true);
    let result = sdr_jpeg::convert(
        &input,
        &output,
        &Settings::default(),
        &Job::new(&|_| {}, &stop),
    );
    assert_eq!(result, Err(Error::Stopped));
    assert!(!output.exists());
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
    let jpeg = load(&written);
    assert_eq!((jpeg.width, jpeg.height), (3840, 2160));
    let _ = std::fs::remove_dir_all(&folder);
}
