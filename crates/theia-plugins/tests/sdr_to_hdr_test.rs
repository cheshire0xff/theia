//! The SDR to HDR plugin on the test images, read back with Theia's own
//! decoder: its base is the image, its gain map only brightens, and an
//! HDR image is refused.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use theia_codecs::{DecodedImage, GainMapMetadata, load_image_from_path};
use theia_plugins::sdr_to_hdr::{self, Settings};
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
    let folder =
        std::env::temp_dir().join(format!("theia sdr to hdr {test} {}", std::process::id()));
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
    let output = sdr_to_hdr::output(input, Some(folder), theia_plugins::DEFAULT_NAME, settings);
    let said = Mutex::new(Vec::new());
    let progress = |line: &str| said.lock().unwrap().push(line.to_owned());
    let stop = AtomicBool::new(false);
    let result = sdr_to_hdr::convert(input, &output, settings, &Job::new(&progress, &stop));
    (result.map(|()| output), said.into_inner().unwrap())
}

/// The light of a pixel in sRGB primaries, as multiples of SDR white: of
/// the HDR picture with `gain`, of the base without.
fn light(image: &DecodedImage, x: u32, y: u32, gain: bool) -> [f32; 3] {
    let color = &image.color;
    let [r, g, b, _] = image.pixel(x, y).unwrap();
    let gain = if gain {
        image.hdr_pixel_gain(x, y)
    } else {
        None
    };
    color
        .to_scrgb_matrix()
        .multiply_vector_f32(color.linearize_with_gain([r, g, b], gain))
}

/// A pixel in 8-bit sRGB, as Theia shows it: colors outside sRGB clipped.
fn srgb(image: &DecodedImage, x: u32, y: u32) -> [u8; 3] {
    light(image, x, y, false).map(|light| {
        let light = light.clamp(0.0, 1.0);
        let encoded = if light <= 0.003_130_8 {
            light * 12.92
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    })
}

/// How far the base of `written` is from `original` as Theia shows it, in
/// 8-bit codes: the mean, and the most.
fn base_error(written: &DecodedImage, original: &DecodedImage) -> (f32, u8) {
    let (mut sum, mut most, mut count) = (0u64, 0u8, 0u64);
    for y in 0..original.height {
        for x in 0..original.width {
            let a = srgb(written, x, y);
            let b = srgb(original, x, y);
            for channel in 0..3 {
                let apart = a[channel].abs_diff(b[channel]);
                sum += u64::from(apart);
                most = most.max(apart);
                count += 1;
            }
        }
    }
    (sum as f32 / count as f32, most)
}

/// A photo, read back: the base is the photo within a JPEG's error, and
/// the gain map, with no offset and the same in each channel, brightens
/// each pixel by one gain, of at least 1, so colors keep their hue and
/// black stays black.
#[test]
fn the_base_is_the_image_and_the_map_only_brightens() {
    let folder = scratch("photo");
    let photo = test_asset("kodim23.png");
    let start = std::time::Instant::now();
    let (written, said) = convert(&photo, &folder, &Settings::default());
    println!("{:.2} s", start.elapsed().as_secs_f64());
    let written = written.expect("the photo converts");
    assert_eq!(
        written.file_name().unwrap().to_string_lossy(),
        "kodim23 gmnet q95 gm90 s1.jpg"
    );
    assert_eq!(said, ["Reading", "Running GMNet", "Encoding", "Writing"]);
    let ultra = load(&written);
    let map = ultra.gain_map.as_ref().expect("a gain map");
    assert_eq!(
        (map.width, map.height, map.channels, map.metadata),
        (768, 512, 3, GainMapMetadata::Iso)
    );
    assert!(map.params.base_is_sdr());
    assert_eq!(map.params.offset_base, [0.0; 3]);
    assert_eq!(map.params.offset_alternate, [0.0; 3]);
    assert_eq!(map.params.min_stops, [0.0; 3]);

    let original = load(&photo);
    let (mean, most) = base_error(&ultra, &original);
    // JPEG's error at quality 95: 1.25 and 14 here.
    println!("the base: {mean:.3} codes on average, {most} at most");
    assert!(mean < 2.0, "{mean} codes on average");
    assert!(most < 24, "{most} codes at most");

    let (mut brightest, mut apart) = (1f32, 0f32);
    for y in 0..ultra.height {
        for x in 0..ultra.width {
            let base = light(&ultra, x, y, false);
            let hdr = light(&ultra, x, y, true);
            let gains = std::array::from_fn::<f32, 3, _>(|c| hdr[c] / base[c]);
            if base.iter().all(|&channel| channel > 0.01) {
                let (least, most) = (
                    gains.iter().copied().fold(f32::INFINITY, f32::min),
                    gains.iter().copied().fold(0.0, f32::max),
                );
                assert!(least > 0.999, "darker at {x}, {y}: {gains:?}");
                apart = apart.max(most / least - 1.0);
                brightest = brightest.max(most);
            }
            for c in 0..3 {
                if base[c] == 0.0 {
                    assert_eq!(hdr[c], 0.0, "black stays black at {x}, {y}");
                }
            }
        }
    }
    println!("gains up to {brightest:.2}, channels {apart:.4} apart at most");
    assert!(apart < 0.002, "the channels' gains {apart} apart");
    assert!(
        brightest > 1.5 && brightest <= 5.001,
        "gains up to {brightest}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// An Adobe RGB photo's base is sRGB: the photo as Theia shows it, its
/// colors outside sRGB, 17% of its pixels, clipped. It is as far from
/// that as the photo's sRGB copy is from itself after the plugin: JPEG's
/// error, 2.4 codes on this photo, and nothing more.
#[test]
fn a_color_managed_image_becomes_srgb() {
    let folder = scratch("adobe");
    let error = |asset: &str| {
        let input = test_asset(asset);
        let (written, _) = convert(&input, &folder, &Settings::default());
        let ultra = load(&written.expect("the photo converts"));
        assert!(ultra.gain_map.is_some());
        base_error(&ultra, &load(&input)).0
    };
    let (adobe, srgb) = (error("Shoes-AdobeRGB.jpg"), error("Shoes-sRGB.jpg"));
    println!("{adobe:.3} codes on average, the sRGB copy {srgb:.3}");
    assert!((adobe - srgb).abs() < 0.1, "{adobe} against {srgb}");
    assert!(srgb < 3.0, "{srgb} codes on average");
    let _ = std::fs::remove_dir_all(&folder);
}

/// At scale 2 the map is half the width and the height.
#[test]
fn a_smaller_map() {
    let folder = scratch("scale 2");
    let settings = Settings {
        map_scale: 2,
        ..Settings::default()
    };
    let (written, _) = convert(&test_asset("kodim23.png"), &folder, &settings);
    let written = written.expect("the photo converts");
    assert!(
        written
            .to_string_lossy()
            .ends_with("kodim23 gmnet q95 gm90 s2.jpg")
    );
    let map = load(&written).gain_map.expect("a gain map");
    assert_eq!((map.width, map.height), (384, 256));
    let _ = std::fs::remove_dir_all(&folder);
}

/// HDR images have their highlights already: a PQ image, and an Ultra
/// HDR file, its own output included.
#[test]
fn an_hdr_image_is_refused_and_nothing_written() {
    let folder = scratch("hdr");
    for asset in ["hdr-chart-pq.png", "hdr-chart-ultrahdr.jpg"] {
        let (written, _) = convert(&test_asset(asset), &folder, &Settings::default());
        assert_eq!(written, Err(Error::NotSdr), "{asset}");
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&folder);
}

/// The base carries the capture date in EXIF, the image's modified time,
/// which the file keeps too.
#[test]
fn the_base_carries_the_capture_date_in_exif() {
    let folder = scratch("exif");
    let input = folder.join("kodim23.png");
    std::fs::copy(test_asset("kodim23.png"), &input).unwrap();
    // 2025-08-31 17:49:52 UTC.
    let taken = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_756_662_592);
    let file = std::fs::File::options().write(true).open(&input).unwrap();
    file.set_modified(taken).unwrap();
    drop(file);
    let (stamp, _) = theia_plugins::exif::local_time(taken).unwrap();
    let (written, _) = convert(&input, &folder, &Settings::default());
    let written = written.expect("the photo converts");
    let bytes = std::fs::read(&written).unwrap();
    let head = String::from_utf8_lossy(&bytes[..4000]);
    assert!(head.contains("Exif\0\0"));
    assert_eq!(head.matches(&stamp).count(), 3);
    assert_eq!(
        std::fs::metadata(&written).unwrap().modified().unwrap(),
        taken
    );
    assert!(load(&written).gain_map.is_some(), "MPF counts the EXIF");
    let _ = std::fs::remove_dir_all(&folder);
}

/// A phone photo stored on its side: the copy is upright, says so by
/// having no Orientation, and leaves the location behind.
#[test]
fn a_phone_photo_s_copy_is_upright_and_has_no_location() {
    let folder = scratch("phone");
    let input = folder.join("phone.jpg");
    std::fs::copy(test_asset("exif/phone.jpg"), &input).unwrap();
    assert!(load(&input).source.exif.unwrap().has_location());
    let (written, _) = convert(&input, &folder, &Settings::default());
    let written = written.expect("the photo converts");
    let copy = load(&written);
    assert_eq!((copy.width, copy.height), (24, 40));
    let red = copy.pixel(3, 5).unwrap();
    assert!(red[0] > 0.8 && red[1] < 0.1, "{red:?}");
    let exif = copy.source.exif.expect("EXIF");
    assert_eq!(
        exif.description(),
        Some("A test picture\nSDR to HDR with GMNet, q95, gain map q90, scale 1")
    );
    assert_eq!(exif.camera().as_deref(), Some("Google Pixel 9"));
    assert_eq!(exif.taken(), Some("2026:06:14 18:32:05"));
    assert!(
        exif.tags
            .iter()
            .all(|tag| !tag.name().starts_with("GPS") && tag.name() != "Orientation")
    );
    // Nor anywhere else in the file.
    let bytes = std::fs::read(&written).unwrap();
    assert!(!bytes.windows(4).any(|window| window == [0x88, 0x25, 0, 4]));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_stopped_conversion_writes_nothing() {
    let folder = scratch("stopped");
    let input = test_asset("kodim23.png");
    let settings = Settings::default();
    let output = sdr_to_hdr::output(
        &input,
        Some(&folder),
        theia_plugins::DEFAULT_NAME,
        &settings,
    );
    let stop = AtomicBool::new(true);
    let result = sdr_to_hdr::convert(&input, &output, &settings, &Job::new(&|_| {}, &stop));
    assert_eq!(result, Err(Error::Stopped));
    assert!(!output.exists());
    let _ = std::fs::remove_dir_all(&folder);
}
