//! The SDR JPEG plugin (FR-3.8, FR-7.5): an sRGB JPEG of an HDR image with
//! Theia's SDR look, the one SDR preview shows (`theia-core`'s
//! [`SdrLook`]). The image's brightest 0.1% becomes white, but never light
//! above the peak cap, and bright colors fade toward white.
//!
//! The file is named after the image and the settings, as
//! "shot white203 peak800 q95.jpg", so files at different settings can be
//! compared. It goes into `conversions-sdr-jpeg` next to the image, keeps
//! the image's modified time, says how it was made in EXIF ([`exif`]), and
//! is 4:4:4, as the Python plugin of step 8d wrote it.

use std::fs::{File, FileTimes};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rayon::prelude::*;
use theia_codecs::{DecodedImage, analyze, load_image_from_path};
use theia_core::color::{Matrix3, SDR_LOOK_PEAK_QUANTILE, SdrLook, sdr_look_peak_capped};

use crate::exif;
use crate::looks::{self, Look};
use crate::{Error, Job, Page, Setting, Values, file_name, is_same_file};

pub const NAME: &str = "SDR JPEG";
/// Its section in plugins.toml, and its `theia-cli` command.
pub const KEY: &str = "sdr-jpeg";
/// The folder next to the image that its JPEGs go into.
pub const FOLDER: &str = "conversions-sdr-jpeg";

pub const SDR_WHITE: &str = "sdr_white";
pub const PEAK_CAP: &str = "peak_cap";
pub const QUALITY: &str = "quality";

/// What the dialog asks for.
pub fn page() -> Page {
    let defaults = Settings::default();
    Page::new(vec![
        // 203 nits is ITU-R BT.2408's graphics white.
        Setting::new(
            SDR_WHITE,
            "SDR white",
            defaults.sdr_white_nits.into(),
            80,
            1000,
        )
        .unit("nits")
        .note("The brightness that becomes white in the JPEG, as SDR white does in SDR preview"),
        Setting::new(
            PEAK_CAP,
            "Peak cap",
            defaults.peak_cap_nits.into(),
            100,
            10_000,
        )
        .unit("nits")
        .steps(10, 100)
        .logarithmic()
        .note("The image's brightest 0.1% becomes white, but never light above this"),
        Setting::new(QUALITY, "JPEG quality", defaults.quality.into(), 1, 100),
    ])
}

/// What a JPEG is written with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub sdr_white_nits: u16,
    pub peak_cap_nits: u16,
    pub quality: u8,
    /// Stops to brighten the image by, or darken it below 0, before the
    /// look. Only `theia-cli` sets it.
    pub exposure_stops: f32,
    /// Theia's look, or another one to compare with it. Only `theia-cli`
    /// changes it.
    pub look: Look,
}

impl Default for Settings {
    /// The look as SDR preview shows it, at quality 95.
    fn default() -> Self {
        Self {
            sdr_white_nits: 203,
            peak_cap_nits: 800,
            quality: 95,
            exposure_stops: 0.0,
            look: Look::default(),
        }
    }
}

impl Settings {
    /// The settings of the dialog's `values`; any that are missing are
    /// the defaults.
    pub fn from_values(values: &Values) -> Self {
        let page = page();
        let value = |key: &str| {
            let setting = page.setting(key).expect("a setting of the page");
            setting.clamp(values.get(key).copied().unwrap_or(setting.default))
        };
        Self {
            sdr_white_nits: value(SDR_WHITE) as u16,
            peak_cap_nits: value(PEAK_CAP) as u16,
            quality: value(QUALITY) as u8,
            ..Self::default()
        }
    }

    /// The dialog's values for these settings.
    pub fn values(&self) -> Values {
        Values::from([
            (SDR_WHITE.to_owned(), self.sdr_white_nits.into()),
            (PEAK_CAP.to_owned(), self.peak_cap_nits.into()),
            (QUALITY.to_owned(), self.quality.into()),
        ])
    }

    /// The settings in a file name, as "white203 peak800 q95", then what
    /// differs from Theia's look, as "reinhard nofade", and "ev+0.5" for
    /// an exposure. A curve that ignores the peak leaves the cap out.
    pub fn label(&self) -> String {
        let mut parts = vec![format!("white{}", self.sdr_white_nits)];
        if self.look.curve.uses_peak() {
            parts.push(format!("peak{}", self.peak_cap_nits));
        }
        parts.push(format!("q{}", self.quality));
        parts.extend(self.look.changes());
        if self.exposure_stops != 0.0 {
            parts.push(format!("ev{:+}", self.exposure_stops));
        }
        parts.join(" ")
    }

    /// What the file says of itself in EXIF, as "SDR JPEG, white 203, peak
    /// 800, q95": [`Self::label`] for people.
    pub fn description(&self) -> String {
        let mut parts = vec![NAME.to_owned(), format!("white {}", self.sdr_white_nits)];
        if self.look.curve.uses_peak() {
            parts.push(format!("peak {}", self.peak_cap_nits));
        }
        parts.push(format!("q{}", self.quality));
        parts.extend(self.look.changes());
        if self.exposure_stops != 0.0 {
            parts.push(format!("exposure {:+} EV", self.exposure_stops));
        }
        parts.join(", ")
    }
}

/// Where the JPEG of `input` goes: into `folder`, or `conversions-sdr-jpeg`
/// next to the image, named by `pattern` ([`crate::DEFAULT_NAME`] for the
/// usual name).
pub fn output(input: &Path, folder: Option<&Path>, pattern: &str, settings: &Settings) -> PathBuf {
    let folder = folder.map_or_else(
        || input.parent().unwrap_or(Path::new("")).join(FOLDER),
        Path::to_owned,
    );
    folder.join(format!(
        "{}.jpg",
        file_name(pattern, input, &settings.label())
    ))
}

/// Read `input`, apply the look and write the JPEG at `output`, replacing
/// a file that is there.
pub fn convert(input: &Path, output: &Path, settings: &Settings, job: &Job) -> Result<(), Error> {
    if is_same_file(input, output) {
        return Err(Error::SameAsInput);
    }
    job.say("Reading");
    let image = load_image_from_path(input).map_err(|error| Error::Read(error.to_string()))?;
    job.check()?;
    let pixels = tone_map(&image, settings, job)?;
    job.say("Writing");
    let jpeg = encode_jpeg(&pixels, image.width, image.height, settings.quality)?;
    let exif = exif::segment(input, image.source.exif.as_ref(), &settings.description());
    write_file(output, &insert_segments(&jpeg, &exif))?;
    keep_times(input, output);
    Ok(())
}

/// The image with the look, as 8-bit sRGB, three bytes a pixel, row by
/// row.
pub fn tone_map(image: &DecodedImage, settings: &Settings, job: &Job) -> Result<Vec<u8>, Error> {
    if !settings.look.is_default() {
        refuse_sdr(image)?;
        return tone_map_other(image, settings, job);
    }
    let toning = Toning::new(image, settings, job)?;
    job.say("Tone mapping");
    let width = image.width as usize;
    let mut pixels = vec![0u8; width * image.height as usize * 3];
    pixels
        .par_chunks_mut((width * 3).max(1))
        .enumerate()
        .try_for_each(|(y, row)| {
            job.check()?;
            for (x, out) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                *out = toning.sdr(toning.light(x as u32, y as u32));
            }
            Ok(())
        })?;
    Ok(pixels)
}

/// [`Error::NotHdr`] for an SDR image: it has no highlights to roll off.
fn refuse_sdr(image: &DecodedImage) -> Result<(), Error> {
    if image.is_hdr() {
        Ok(())
    } else {
        Err(Error::NotHdr)
    }
}

/// Theia's look for one image: its peak, measured, and what turns its
/// pixels into light and light into SDR. The Ultra HDR plugin uses it
/// too, so its base is this plugin's JPEG.
pub(crate) struct Toning<'a> {
    image: &'a DecodedImage,
    look: SdrLook,
    /// The image's units to multiples of SDR white, after exposure.
    scale: f32,
    to_scrgb: Matrix3,
}

impl<'a> Toning<'a> {
    /// Measures `image` for Theia's look at `settings`, whose own look is
    /// left aside.
    pub(crate) fn new(
        image: &'a DecodedImage,
        settings: &Settings,
        job: &Job,
    ) -> Result<Self, Error> {
        refuse_sdr(image)?;
        job.say("Measuring");
        let color = &image.color;
        let white = f32::from(settings.sdr_white_nits);
        let unit = color.luminance().unit_nits(white);
        let top = analyze(image, color)
            .sdr_look_top()
            .ok_or_else(|| Error::Read("no pixel has a number".to_owned()))?;
        job.check()?;
        Ok(Self {
            image,
            look: SdrLook::new(sdr_look_peak_capped(
                top * unit,
                white,
                settings.exposure_stops,
                f32::from(settings.peak_cap_nits),
            )),
            scale: unit / white * settings.exposure_stops.exp2(),
            to_scrgb: color.to_scrgb_matrix(),
        })
    }

    /// The light of pixel (`x`, `y`) in sRGB primaries, as multiples of
    /// SDR white: of the HDR picture, for an image with a gain map.
    pub(crate) fn light(&self, x: u32, y: u32) -> [f32; 3] {
        let image = self.image;
        let [r, g, b, _] = image.pixel(x, y).expect("inside the image");
        let linear = image
            .color
            .linearize_with_gain([r, g, b], image.hdr_pixel_gain(x, y));
        self.to_scrgb
            .multiply_vector_f32(linear)
            .map(|channel| channel * self.scale)
    }

    /// `light` with the look, in 8-bit sRGB.
    pub(crate) fn sdr(&self, light: [f32; 3]) -> [u8; 3] {
        // NaN, which only a broken float image has, becomes 0.
        self.look
            .apply(light)
            .map(|channel| (srgb_encode(channel) * 255.0).round() as u8)
    }
}

/// [`tone_map`] with a look other than Theia's ([`looks`]): the peak is
/// the 99.9th percentile of what drives the curve, as the Python plugin
/// measured it.
fn tone_map_other(image: &DecodedImage, settings: &Settings, job: &Job) -> Result<Vec<u8>, Error> {
    let color = &image.color;
    let look = settings.look;
    let white = f32::from(settings.sdr_white_nits);
    let exposure = settings.exposure_stops.exp2();
    // The image's units to Rec. 2020 light over SDR white, after exposure.
    let scale = color.luminance().unit_nits(white) / white * exposure;
    let to_scrgb = color.to_scrgb_matrix();
    let rec2020 = SdrLook::new(1.0);
    let (to_rec2020, from_rec2020) = (rec2020.to_rec2020(), rec2020.from_rec2020());
    let width = image.width as usize;
    let light = |x: u32, y: u32| {
        let [r, g, b, _] = image.pixel(x, y).expect("inside the image");
        let linear = color.linearize_with_gain([r, g, b], image.hdr_pixel_gain(x, y));
        let scrgb = to_scrgb
            .multiply_vector_f32(linear)
            .map(|channel| channel * scale);
        multiply(to_rec2020, scrgb).map(|channel| channel.max(0.0))
    };

    job.say("Measuring");
    let mut driven = vec![0f32; width * image.height as usize];
    driven
        .par_chunks_mut(width.max(1))
        .enumerate()
        .try_for_each(|(y, row)| {
            job.check()?;
            for (x, out) in row.iter_mut().enumerate() {
                *out = look.drive.of(light(x as u32, y as u32));
            }
            Ok(())
        })?;
    let top = looks::quantile(&mut driven, SDR_LOOK_PEAK_QUANTILE);
    drop(driven);
    let peak = top
        .min(f32::from(settings.peak_cap_nits) / white * exposure)
        .max(1.0);

    job.say("Tone mapping");
    let mut pixels = vec![0u8; width * image.height as usize * 3];
    pixels
        .par_chunks_mut((width * 3).max(1))
        .enumerate()
        .try_for_each(|(y, row)| {
            job.check()?;
            for (x, out) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let sdr = look.apply(light(x as u32, y as u32), peak, white);
                for (out, channel) in out.iter_mut().zip(multiply(from_rec2020, sdr)) {
                    *out = (srgb_encode(channel.clamp(0.0, 1.0)) * 255.0).round() as u8;
                }
            }
            Ok(())
        })?;
    Ok(pixels)
}

fn multiply(matrix: [[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

/// Linear light from 0 to 1 to sRGB's encoding.
pub(crate) fn srgb_encode(light: f32) -> f32 {
    if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

/// Where new segments go in an encoded JPEG: after its start, then after
/// the JFIF APP0 segment and an EXIF APP1 segment, where they are. EXIF
/// comes first after JFIF, as JPEG writers such as libultrahdr put it.
pub(crate) fn insert_at(jpeg: &[u8]) -> usize {
    // Where a segment with `marker` at `at` ends; None when there is none,
    // or the buffer stops before its length.
    let segment_end = |at: usize, marker: u8| match jpeg.get(at..at + 4) {
        Some(&[0xFF, found, high, low]) if found == marker => {
            Some(at + 2 + usize::from(u16::from_be_bytes([high, low])))
        }
        _ => None,
    };
    let mut at = 2;
    if let Some(end) = segment_end(at, 0xE0) {
        at = end;
    }
    if jpeg.get(at + 4..at + 10) == Some(b"Exif\0\0")
        && let Some(end) = segment_end(at, 0xE1)
    {
        at = end;
    }
    at.min(jpeg.len())
}

/// `jpeg` with `segments` put in at [`insert_at`].
pub(crate) fn insert_segments(jpeg: &[u8], segments: &[u8]) -> Vec<u8> {
    let at = insert_at(jpeg);
    let mut out = Vec::with_capacity(jpeg.len() + segments.len());
    out.extend_from_slice(&jpeg[..at]);
    out.extend_from_slice(segments);
    out.extend_from_slice(&jpeg[at..]);
    out
}

/// Encode the JPEG and put it at `output`.
#[cfg(test)]
fn write_jpeg(
    output: &Path,
    pixels: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<(), Error> {
    write_file(output, &encode_jpeg(pixels, width, height, quality)?)
}

/// A JPEG of 8-bit RGB `pixels`, three bytes a pixel, row by row, in
/// 4:4:4, so text and thin edges keep their colors.
pub(crate) fn encode_jpeg(
    pixels: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<Vec<u8>, Error> {
    let too_large = || {
        Error::Write(format!(
            "A JPEG can't be {width} × {height}: 65,535 at most"
        ))
    };
    let width = u16::try_from(width).map_err(|_| too_large())?;
    let height = u16::try_from(height).map_err(|_| too_large())?;
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, quality);
    encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
    encoder
        .encode(pixels, width, height, ColorType::Rgb)
        .map_err(|error| Error::Write(format!("Couldn't encode the JPEG: {error}")))?;
    Ok(bytes)
}

/// Put `bytes` at `output` through a file next to it, so nothing reads
/// half a file and a failed write leaves the old one. Each write has its
/// own file next to it, named for the process and the write, so two runs
/// writing one output, such as the viewer's and a batch's, can't mix
/// their bytes: the last to finish wins.
pub(crate) fn write_file(output: &Path, bytes: &[u8]) -> Result<(), Error> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let folder = output.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(folder)
        .map_err(|error| Error::Write(format!("Couldn't make {}: {error}", folder.display())))?;
    let mut new = output.as_os_str().to_owned();
    new.push(format!(
        ".{}-{}.new",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let new = PathBuf::from(new);
    let written = (|| {
        let mut file = File::create(&new)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&new, output)
    })();
    written.map_err(|error| {
        let _ = std::fs::remove_file(&new);
        Error::Write(format!("Couldn't write {}: {error}", output.display()))
    })
}

/// Give `output` the times of `input`, as hdrshot does, so the JPEG sorts
/// with its capture by date. A failure only leaves the JPEG's own times.
pub(crate) fn keep_times(input: &Path, output: &Path) {
    let Ok(metadata) = std::fs::metadata(input) else {
        return;
    };
    let mut times = FileTimes::new();
    if let Ok(modified) = metadata.modified() {
        times = times.set_modified(modified);
    }
    if let Ok(accessed) = metadata.accessed() {
        times = times.set_accessed(accessed);
    }
    if let Ok(file) = File::options().write(true).open(output) {
        let _ = file.set_times(times);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_go_after_jfif_and_exif() {
        let jfif = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0xAA, 0xBB];
        assert_eq!(insert_at(&jfif), 8);
        let exif = [&jfif[..], &[0xFF, 0xE1, 0x00, 0x08], b"Exif\0\0"].concat();
        assert_eq!(insert_at(&exif), 18);
        // Another APP1, such as XMP, stays after the new segments.
        let xmp = [&jfif[..], &[0xFF, 0xE1, 0x00, 0x08], b"http:/"].concat();
        assert_eq!(insert_at(&xmp), 8);
        // A cut-off buffer gives a place inside it, not a panic.
        assert_eq!(insert_at(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00]), 2);
        assert_eq!(insert_at(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x40]), 6);
        assert_eq!(insert_at(&[0xFF, 0xD8]), 2);
    }

    #[test]
    fn the_name_says_the_settings() {
        let settings = Settings::default();
        assert_eq!(settings.label(), "white203 peak800 q95");
        assert_eq!(settings.description(), "SDR JPEG, white 203, peak 800, q95");
        let input = Path::new("shots").join("shot.jxr");
        assert_eq!(
            output(&input, None, crate::DEFAULT_NAME, &settings),
            Path::new("shots")
                .join(FOLDER)
                .join("shot white203 peak800 q95.jpg")
        );
        let darker = Settings {
            exposure_stops: -0.5,
            ..settings
        };
        assert_eq!(
            output(
                &input,
                Some(Path::new("out")),
                "01b {name} {settings}",
                &darker
            ),
            Path::new("out").join("01b shot white203 peak800 q95 ev-0.5.jpg")
        );
    }

    #[test]
    fn values_are_kept_in_range() {
        let values = Values::from([(SDR_WHITE.to_owned(), 5000), (QUALITY.to_owned(), 80)]);
        let settings = Settings::from_values(&values);
        assert_eq!(
            (
                settings.sdr_white_nits,
                settings.peak_cap_nits,
                settings.quality
            ),
            (1000, 800, 80)
        );
        assert_eq!(Settings::from_values(&settings.values()), settings);
        assert_eq!(
            Settings::from_values(&page().defaults()),
            Settings::default()
        );
    }

    /// The path for other looks, at Theia's look, gives Theia's JPEG: the
    /// peak, the colors and the curve are measured and applied alike.
    #[test]
    fn the_other_looks_path_agrees_with_theia_s() {
        let chart =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets/hdr-chart-pq.png");
        let image = load_image_from_path(&chart).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let job = Job::new(&|_| {}, &stop);
        let settings = Settings::default();
        let theia = tone_map(&image, &settings, &job).unwrap();
        let other = tone_map_other(&image, &settings, &job).unwrap();
        let apart = theia
            .iter()
            .zip(&other)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(apart <= 1, "{apart} codes apart");
    }

    #[test]
    fn a_look_that_ignores_the_peak_leaves_it_out_of_the_name() {
        let settings = Settings {
            look: Look {
                curve: looks::Curve::Aces,
                fade_strength: 0.0,
                ..Look::default()
            },
            ..Settings::default()
        };
        assert_eq!(settings.label(), "white203 q95 aces nofade");
        assert_eq!(
            Settings {
                exposure_stops: 0.5,
                ..settings
            }
            .description(),
            "SDR JPEG, white 203, q95, aces, nofade, exposure +0.5 EV"
        );
    }

    #[test]
    fn writes_over_a_file_through_one_beside_it() {
        let folder = std::env::temp_dir().join(format!("theia sdr jpeg {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let output = folder.join("deeper").join("a.jpg");
        let pixels: Vec<u8> = (0..4 * 3 * 3).map(|i| (i * 7) as u8).collect();
        write_jpeg(&output, &pixels, 4, 3, 90).unwrap();
        write_jpeg(&output, &pixels, 4, 3, 90).unwrap();
        let bytes = std::fs::read(&output).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8], "a JPEG");
        let names: Vec<_> = std::fs::read_dir(output.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["a.jpg"]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn writers_of_one_file_dont_mix_their_bytes() {
        let folder = std::env::temp_dir().join(format!("theia two writers {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let output = folder.join("a.jpg");
        let files: Vec<Vec<u8>> = (0..8u8).map(|n| vec![n; 1 << 20]).collect();
        std::thread::scope(|scope| {
            for file in &files {
                let output = &output;
                scope.spawn(move || {
                    // Windows can refuse a rename over a file another
                    // rename is replacing; a refused write is fine here,
                    // a mixed file is not.
                    let _ = write_file(output, file);
                });
            }
        });
        let bytes = std::fs::read(&output).unwrap();
        assert!(files.contains(&bytes), "one writer's bytes, whole");
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["a.jpg"], "no file left beside it");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
