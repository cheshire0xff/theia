//! The Ultra HDR plugin (FR-7.5, step 10c): a JPEG that every viewer
//! shows as Theia's SDR JPEG, with a gain map that viewers with HDR, such
//! as Chrome, Edge, Android and Theia itself, brighten it by, back to the
//! HDR image.
//!
//! The base is the SDR JPEG plugin's image at the same SDR white, peak
//! cap and quality, so it matches SDR preview. The gain map holds, for
//! each pixel, or each block of pixels at a larger scale, how much
//! brighter the HDR image is than the base, in stops. It has a channel
//! per color: the look's fade toward white changes colors, which one
//! brightness can't undo. The gains apply in the base's sRGB primaries,
//! so colors outside sRGB come back clipped to it.
//!
//! The file is named after the image and the settings, as
//! "shot white203 peak800 q95 gm90 s1.jpg", goes into
//! `conversions-ultra-hdr` next to the image, and keeps the image's
//! modified time. The base says how it was made in EXIF ([`exif`]), put in
//! by the encoder, before the MPF index, whose offsets count it.

mod container;

use std::path::{Path, PathBuf};

use rayon::prelude::*;
use theia_codecs::{DecodedImage, load_image_from_path};
use theia_core::color::srgb_eotf;

use crate::exif;
use crate::sdr_jpeg::{self, Toning};
use crate::{Error, Job, Page, Setting, Values, file_name, is_same_file};
use container::{Gains, OFFSET};

pub const NAME: &str = "Ultra HDR";
/// Its section in plugins.toml, and its `theia-cli` command.
pub const KEY: &str = "ultra-hdr";
/// The folder next to the image that its files go into.
pub const FOLDER: &str = "conversions-ultra-hdr";

pub const SDR_WHITE: &str = sdr_jpeg::SDR_WHITE;
pub const PEAK_CAP: &str = sdr_jpeg::PEAK_CAP;
pub const QUALITY: &str = sdr_jpeg::QUALITY;
pub const GAIN_MAP_QUALITY: &str = "gain_map_quality";
pub const GAIN_MAP_SCALE: &str = "gain_map_scale";

/// The most light the gain map brings back, in nits: PQ's most. Only a
/// broken float image has more.
const MOST_NITS: f32 = 10_000.0;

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
        .note("The brightness that becomes white in the SDR image, which viewers without HDR show"),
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
        .note(
            "The image's brightest 0.1% becomes white in the SDR image, but never light above this",
        ),
        Setting::new(
            QUALITY,
            "Base image quality",
            defaults.quality.into(),
            1,
            100,
        ),
        Setting::new(
            GAIN_MAP_QUALITY,
            "Gain map quality",
            defaults.map_quality.into(),
            1,
            100,
        ),
        Setting::new(
            GAIN_MAP_SCALE,
            "Gain map scale",
            defaults.map_scale.into(),
            1,
            8,
        )
        .steps(1, 1)
        .note("1 is full size, 4 a quarter of the width"),
    ])
}

/// What a file is written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub sdr_white_nits: u16,
    pub peak_cap_nits: u16,
    /// The base's JPEG quality.
    pub quality: u8,
    /// The gain map's JPEG quality.
    pub map_quality: u8,
    /// 1 for a gain map the image's size, 4 for a quarter of its width.
    pub map_scale: u8,
}

impl Default for Settings {
    /// The base as the SDR JPEG's defaults make it, and hdrshot's gain map
    /// defaults.
    fn default() -> Self {
        let base = sdr_jpeg::Settings::default();
        Self {
            sdr_white_nits: base.sdr_white_nits,
            peak_cap_nits: base.peak_cap_nits,
            quality: base.quality,
            map_quality: 90,
            map_scale: 1,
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
            map_quality: value(GAIN_MAP_QUALITY) as u8,
            map_scale: value(GAIN_MAP_SCALE) as u8,
        }
    }

    /// The dialog's values for these settings.
    pub fn values(&self) -> Values {
        Values::from([
            (SDR_WHITE.to_owned(), self.sdr_white_nits.into()),
            (PEAK_CAP.to_owned(), self.peak_cap_nits.into()),
            (QUALITY.to_owned(), self.quality.into()),
            (GAIN_MAP_QUALITY.to_owned(), self.map_quality.into()),
            (GAIN_MAP_SCALE.to_owned(), self.map_scale.into()),
        ])
    }

    /// The settings in a file name, as "white203 peak800 q95 gm90 s1".
    pub fn label(&self) -> String {
        format!(
            "white{} peak{} q{} gm{} s{}",
            self.sdr_white_nits, self.peak_cap_nits, self.quality, self.map_quality, self.map_scale
        )
    }

    /// What the file says of itself in EXIF: [`Self::label`] for people.
    pub fn description(&self) -> String {
        format!(
            "{NAME}, white {}, peak {}, q{}, gain map q{}, scale {}",
            self.sdr_white_nits, self.peak_cap_nits, self.quality, self.map_quality, self.map_scale
        )
    }

    /// How the two JPEGs are written.
    pub(crate) fn jpegs(&self) -> Jpegs {
        Jpegs {
            quality: self.quality,
            map_quality: self.map_quality,
            map_scale: self.map_scale,
        }
    }

    /// The SDR JPEG settings that make the base.
    pub fn base(&self) -> sdr_jpeg::Settings {
        sdr_jpeg::Settings {
            sdr_white_nits: self.sdr_white_nits,
            peak_cap_nits: self.peak_cap_nits,
            quality: self.quality,
            ..sdr_jpeg::Settings::default()
        }
    }
}

/// Where the file for `input` goes: into `folder`, or
/// `conversions-ultra-hdr` next to the image, named by `pattern`
/// ([`crate::DEFAULT_NAME`] for the usual name).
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

/// Read `input` and write its Ultra HDR JPEG at `output`, replacing a
/// file that is there.
pub fn convert(input: &Path, output: &Path, settings: &Settings, job: &Job) -> Result<(), Error> {
    if is_same_file(input, output) {
        return Err(Error::SameAsInput);
    }
    job.say("Reading");
    let image = load_image_from_path(input).map_err(|error| Error::Read(error.to_string()))?;
    job.check()?;
    let exif = exif::segment(input, image.source.exif.as_ref(), &settings.description());
    let file = encode(&image, settings, &exif, job)?;
    job.say("Writing");
    sdr_jpeg::write_file(output, &file)?;
    sdr_jpeg::keep_times(input, output);
    Ok(())
}

/// A pixel's light as its block adds it up: from 0 to `most`, with NaN,
/// which only a broken float image has, as 0. `clamp` would keep a NaN,
/// and one NaN would give its whole block the least gain.
fn block_light(light: f32, most: f32) -> f32 {
    light.max(0.0).min(most)
}

/// The Ultra HDR JPEG of `image`, its base carrying the `exif` segment
/// (none when empty).
pub fn encode(
    image: &DecodedImage,
    settings: &Settings,
    exif: &[u8],
    job: &Job,
) -> Result<Vec<u8>, Error> {
    let toning = Toning::new(image, &settings.base(), job)?;
    job.say("Tone mapping");
    let (width, height) = (image.width as usize, image.height as usize);
    let jpegs = settings.jpegs();
    let scale = jpegs.scale();
    let (map_width, map_height) = (width.div_ceil(scale), height.div_ceil(scale));
    let most = MOST_NITS / f32::from(settings.sdr_white_nits);
    let mut base = vec![0u8; width * height * 3];
    let mut stops = vec![[0f32; 3]; map_width * map_height];
    base.par_chunks_mut((width * 3 * scale).max(1))
        .zip(stops.par_chunks_mut(map_width.max(1)))
        .enumerate()
        .try_for_each(|(band, (rows, stops))| {
            job.check()?;
            // Each block's HDR and SDR light, added up, and its pixels.
            let mut blocks = vec![([0f32; 3], [0f32; 3], 0u32); map_width];
            for (row, pixels) in rows.chunks_mut(width * 3).enumerate() {
                let y = (band * scale + row) as u32;
                for (x, out) in pixels.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let light = toning.light(x as u32, y);
                    *out = toning.sdr(light);
                    let (hdr, sdr, count) = &mut blocks[x / scale];
                    for channel in 0..3 {
                        hdr[channel] += block_light(light[channel], most);
                        // The base as viewers decode it, before the gain.
                        sdr[channel] += srgb_eotf(f32::from(out[channel]) / 255.0);
                    }
                    *count += 1;
                }
            }
            // A block's gain is that of its mean light, so the block
            // keeps its light. Averaging its pixels' gains in stops gave
            // too little where bright and dark pixels share a block: a
            // game capture at scale 4 came out 4% darker in hdrshot.
            for (stops, (hdr, sdr, count)) in stops.iter_mut().zip(blocks) {
                let count = count.max(1) as f32;
                *stops = std::array::from_fn(|channel| {
                    ((hdr[channel] / count + OFFSET) / (sdr[channel] / count + OFFSET)).log2()
                });
            }
            Ok(())
        })?;
    let pictures = Pictures {
        base,
        width: image.width,
        height: image.height,
        stops,
        offset: OFFSET,
    };
    encode_pictures(pictures, jpegs, exif, job)
}

/// How an Ultra HDR file's two JPEGs are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Jpegs {
    /// The base's JPEG quality.
    pub quality: u8,
    /// The gain map's JPEG quality.
    pub map_quality: u8,
    /// 1 for a gain map the image's size, 4 for a quarter of its width.
    pub map_scale: u8,
}

impl Jpegs {
    /// The pixels a gain map value stands for, across and down.
    pub fn scale(&self) -> usize {
        usize::from(self.map_scale.max(1))
    }
}

/// An Ultra HDR file's two pictures before they are encoded.
pub(crate) struct Pictures {
    /// The base: 8-bit sRGB, three bytes a pixel, row by row.
    pub base: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The gain map: for each block of [`Jpegs::scale`] pixels across and
    /// down, row by row, how many stops brighter each channel of it is in
    /// the HDR picture.
    pub stops: Vec<[f32; 3]>,
    /// Added to the base's light before the gain, and taken away after:
    /// [`OFFSET`] for a gain map that changes colors, 0 for one that only
    /// brightens them.
    pub offset: f32,
}

/// The Ultra HDR JPEG of `pictures`, its base carrying the `exif` segment
/// (none when empty).
pub(crate) fn encode_pictures(
    pictures: Pictures,
    jpegs: Jpegs,
    exif: &[u8],
    job: &Job,
) -> Result<Vec<u8>, Error> {
    let Pictures {
        base,
        width,
        height,
        stops,
        offset,
    } = pictures;
    let scale = jpegs.scale() as u32;
    let (map_width, map_height) = (width.div_ceil(scale), height.div_ceil(scale));
    assert_eq!(stops.len(), map_width as usize * map_height as usize);
    let gains = range(&stops, offset);
    let map: Vec<u8> = stops
        .par_iter()
        .flat_map_iter(|stops| {
            (0..3).map(|channel| {
                let (min, max) = (gains.min_stops[channel], gains.max_stops[channel]);
                (((stops[channel] - min) / (max - min)).clamp(0.0, 1.0) * 255.0).round() as u8
            })
        })
        .collect();
    drop(stops);
    job.check()?;
    job.say("Encoding");
    let base = sdr_jpeg::encode_jpeg(&base, width, height, jpegs.quality)?;
    let base = sdr_jpeg::insert_segments(&base, exif);
    let map = sdr_jpeg::encode_jpeg(&map, map_width, map_height, jpegs.map_quality)?;
    Ok(container::assemble(&base, &map, &gains))
}

/// Each channel's least and most gain, and the headroom that shows all of
/// it, for gains that apply with `offset`. The least is at most 0. A
/// picture with no highlights still gets a small range, as a range of 0
/// can't be divided.
fn range(stops: &[[f32; 3]], offset: f32) -> Gains {
    let (min, max) = stops
        .par_iter()
        .fold(
            || ([0f32; 3], [f32::NEG_INFINITY; 3]),
            |(min, max), stops| {
                (
                    std::array::from_fn(|channel| min[channel].min(stops[channel])),
                    std::array::from_fn(|channel| max[channel].max(stops[channel])),
                )
            },
        )
        .reduce(
            || ([0f32; 3], [f32::NEG_INFINITY; 3]),
            |a, b| {
                (
                    std::array::from_fn(|channel| a.0[channel].min(b.0[channel])),
                    std::array::from_fn(|channel| a.1[channel].max(b.1[channel])),
                )
            },
        );
    let max: [f32; 3] = std::array::from_fn(|channel| max[channel].max(min[channel] + 1.0 / 64.0));
    Gains {
        min_stops: min,
        max_stops: max,
        headroom: max.into_iter().fold(1.0 / 64.0, f32::max),
        offset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nan_pixel_adds_no_light_to_its_block() {
        assert_eq!(block_light(f32::NAN, 49.0), 0.0);
        assert_eq!(block_light(-1.0, 49.0), 0.0);
        assert_eq!(block_light(f32::INFINITY, 49.0), 49.0);
        assert_eq!(block_light(2.5, 49.0), 2.5);
    }

    #[test]
    fn the_page_and_the_name() {
        assert_eq!(page().settings.len(), 5);
        let settings = Settings::default();
        assert_eq!(settings.label(), "white203 peak800 q95 gm90 s1");
        assert_eq!(
            settings.description(),
            "Ultra HDR, white 203, peak 800, q95, gain map q90, scale 1"
        );
        assert_eq!(Settings::from_values(&page().defaults()), settings);
        assert_eq!(Settings::from_values(&settings.values()), settings);
        let input = Path::new("shots").join("shot 1.jxr");
        assert_eq!(
            output(&input, None, crate::DEFAULT_NAME, &settings),
            Path::new("shots")
                .join(FOLDER)
                .join("shot 1 white203 peak800 q95 gm90 s1.jpg")
        );
        // The base is the SDR JPEG at the same settings.
        let base = settings.base();
        assert_eq!(
            (base.sdr_white_nits, base.peak_cap_nits, base.quality),
            (203, 800, 95)
        );
        assert!(base.look.is_default());
    }

    #[test]
    fn values_are_kept_in_range() {
        let values = Values::from([
            (GAIN_MAP_SCALE.to_owned(), 50),
            (GAIN_MAP_QUALITY.to_owned(), 70),
        ]);
        let settings = Settings::from_values(&values);
        assert_eq!((settings.map_scale, settings.map_quality), (8, 70));
    }

    #[test]
    fn each_channel_gets_its_own_range() {
        let gains = range(&[[-2.0, 0.5, 1.0], [3.0, 0.25, 1.0]], OFFSET);
        assert_eq!(gains.min_stops, [-2.0, 0.0, 0.0], "never above 0");
        assert_eq!(gains.max_stops, [3.0, 0.5, 1.0]);
        assert_eq!(gains.headroom, 3.0);
        // No highlights at all still gives a range.
        let flat = range(&[[0.0; 3]], 0.0);
        assert_eq!(flat.max_stops, [1.0 / 64.0; 3]);
        assert_eq!(flat.headroom, 1.0 / 64.0);
        assert_eq!((gains.offset, flat.offset), (OFFSET, 0.0));
    }
}
