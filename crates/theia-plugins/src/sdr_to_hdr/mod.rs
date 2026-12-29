//! The SDR to HDR plugin (FR-7.5): an Ultra HDR JPEG of an SDR image,
//! whose base is the image itself, so every viewer shows it as it was,
//! and whose gain map, which GMNet predicts ([`gmnet`]), brightens its
//! highlights on HDR screens, up to 5 times SDR white.
//!
//! GMNet's gain multiplies a pixel's light, as Ultra HDR's gain does with
//! no offset, so the file has none and reproduces GMNet's HDR picture:
//! black stays black, and the gain map stays as smooth as GMNet made it,
//! the same in each channel. GMNet predicts at half the image's size, so
//! a gain map at half the width keeps nearly all of it: the brightest
//! pixels some 0.05 stops dimmer, in a file some 8% smaller.
//!
//! The file is named after the image and the settings, as
//! "photo gmnet q95 gm90 s1.jpg", goes into `conversions-sdr-to-hdr` next
//! to the image, and keeps the image's modified time. Its base says how it
//! was made in EXIF ([`exif`]).

mod gmnet;
mod layers;
mod resize;

use std::path::{Path, PathBuf};

use rayon::prelude::*;
use theia_codecs::{DecodedImage, load_image_from_path};
use theia_core::color::{Primaries, Transfer};

use crate::exif;
use crate::sdr_jpeg::{self, srgb_encode};
use crate::ultra_hdr::{self, Jpegs, Pictures};
use crate::{Error, Job, Page, Setting, Values, file_name, is_same_file};

pub const NAME: &str = "SDR to HDR";
/// Its section in plugins.toml, and its `theia-cli` command.
pub const KEY: &str = "sdr-to-hdr";
/// The folder next to the image that its files go into.
pub const FOLDER: &str = "conversions-sdr-to-hdr";

pub const QUALITY: &str = ultra_hdr::QUALITY;
pub const GAIN_MAP_QUALITY: &str = ultra_hdr::GAIN_MAP_QUALITY;
pub const GAIN_MAP_SCALE: &str = ultra_hdr::GAIN_MAP_SCALE;

/// What the dialog asks for.
pub fn page() -> Page {
    let defaults = Settings::default();
    Page::new(vec![
        Setting::new(
            QUALITY,
            "Base image quality",
            defaults.quality.into(),
            1,
            100,
        )
        .note("The image itself, which viewers without HDR show"),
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
        .note("1 is full size; 2, half the width, keeps nearly all GMNet predicts"),
    ])
}

/// What a file is written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The base's JPEG quality.
    pub quality: u8,
    /// The gain map's JPEG quality.
    pub map_quality: u8,
    /// 1 for a gain map the image's size, 2 for half its width.
    pub map_scale: u8,
}

impl Default for Settings {
    /// The base at the SDR JPEG's quality, the gain map as Ultra HDR's.
    fn default() -> Self {
        Self {
            quality: 95,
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
            quality: value(QUALITY) as u8,
            map_quality: value(GAIN_MAP_QUALITY) as u8,
            map_scale: value(GAIN_MAP_SCALE) as u8,
        }
    }

    /// The dialog's values for these settings.
    pub fn values(&self) -> Values {
        Values::from([
            (QUALITY.to_owned(), self.quality.into()),
            (GAIN_MAP_QUALITY.to_owned(), self.map_quality.into()),
            (GAIN_MAP_SCALE.to_owned(), self.map_scale.into()),
        ])
    }

    /// The settings in a file name, as "gmnet q95 gm90 s1".
    pub fn label(&self) -> String {
        format!(
            "gmnet q{} gm{} s{}",
            self.quality, self.map_quality, self.map_scale
        )
    }

    /// What the file says of itself in EXIF: [`Self::label`] for people.
    pub fn description(&self) -> String {
        format!(
            "{NAME} with GMNet, q{}, gain map q{}, scale {}",
            self.quality, self.map_quality, self.map_scale
        )
    }

    fn jpegs(&self) -> Jpegs {
        Jpegs {
            quality: self.quality,
            map_quality: self.map_quality,
            map_scale: self.map_scale,
        }
    }
}

/// Where the file for `input` goes: into `folder`, or
/// `conversions-sdr-to-hdr` next to the image, named by `pattern`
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

/// The Ultra HDR JPEG of `image`, its base carrying the `exif` segment
/// (none when empty).
pub fn encode(
    image: &DecodedImage,
    settings: &Settings,
    exif: &[u8],
    job: &Job,
) -> Result<Vec<u8>, Error> {
    refuse_hdr(image)?;
    let base = base(image, job)?;
    let (width, height) = (image.width as usize, image.height as usize);
    job.say("Running GMNet");
    let stops = gmnet::stops(&base, width, height, job)?;
    let jpegs = settings.jpegs();
    let stops = blocks(&stops, width, height, jpegs.scale());
    let pictures = Pictures {
        base,
        width: image.width,
        height: image.height,
        stops,
        offset: 0.0,
    };
    ultra_hdr::encode_pictures(pictures, jpegs, exif, job)
}

/// [`Error::NotSdr`] for an HDR image, or one with a gain map: it has its
/// highlights already.
fn refuse_hdr(image: &DecodedImage) -> Result<(), Error> {
    if image.is_hdr() {
        Err(Error::NotSdr)
    } else {
        Ok(())
    }
}

/// The image in 8-bit sRGB, three bytes a pixel, row by row: its own
/// values when it is sRGB, as an untagged image is taken to be; otherwise
/// converted, with colors outside sRGB clipped.
fn base(image: &DecodedImage, job: &Job) -> Result<Vec<u8>, Error> {
    let color = &image.color;
    let as_is = matches!(color.transfer, Transfer::Srgb | Transfer::Unknown)
        && color.display_primaries() == Primaries::SRGB;
    let to_srgb = color.to_scrgb_matrix();
    let width = image.width as usize;
    let mut base = vec![0u8; width * image.height as usize * 3];
    base.par_chunks_mut((width * 3).max(1))
        .enumerate()
        .try_for_each(|(y, row)| {
            job.check()?;
            for (x, out) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let [r, g, b, _] = image.pixel(x as u32, y as u32).expect("inside the image");
                *out = if as_is {
                    [r, g, b].map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
                } else {
                    // An SDR transfer's light is a fraction of SDR white.
                    to_srgb
                        .multiply_vector_f32(color.linearize([r, g, b]))
                        .map(|light| (srgb_encode(light.clamp(0.0, 1.0)) * 255.0).round() as u8)
                };
            }
            Ok(())
        })?;
    Ok(base)
}

/// The mean of `stops`, one a pixel of a `width` × `height` image, over
/// each block of `scale` pixels across and down, row by row, the same in
/// each channel.
fn blocks(stops: &[f32], width: usize, height: usize, scale: usize) -> Vec<[f32; 3]> {
    let map_width = width.div_ceil(scale);
    let mut map = vec![[0f32; 3]; map_width * height.div_ceil(scale)];
    map.par_chunks_mut(map_width)
        .enumerate()
        .for_each(|(map_y, row)| {
            let rows = map_y * scale..((map_y + 1) * scale).min(height);
            for (map_x, out) in row.iter_mut().enumerate() {
                let columns = map_x * scale..((map_x + 1) * scale).min(width);
                let mut sum = 0.0;
                for y in rows.clone() {
                    sum += stops[y * width + columns.start..y * width + columns.end]
                        .iter()
                        .sum::<f32>();
                }
                *out = [sum / (rows.len() * columns.len()) as f32; 3];
            }
        });
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_and_the_name() {
        assert_eq!(page().settings.len(), 3);
        let settings = Settings::default();
        assert_eq!(settings.label(), "gmnet q95 gm90 s1");
        assert_eq!(
            settings.description(),
            "SDR to HDR with GMNet, q95, gain map q90, scale 1"
        );
        assert_eq!(Settings::from_values(&page().defaults()), settings);
        assert_eq!(Settings::from_values(&settings.values()), settings);
        let input = Path::new("pictures").join("photo 1.png");
        assert_eq!(
            output(&input, None, crate::DEFAULT_NAME, &settings),
            Path::new("pictures")
                .join(FOLDER)
                .join("photo 1 gmnet q95 gm90 s1.jpg")
        );
    }

    #[test]
    fn values_are_kept_in_range() {
        let values = Values::from([(GAIN_MAP_SCALE.to_owned(), 50), (QUALITY.to_owned(), 0)]);
        let settings = Settings::from_values(&values);
        assert_eq!(
            (settings.quality, settings.map_quality, settings.map_scale),
            (1, 90, 8)
        );
    }

    #[test]
    fn blocks_average_their_pixels_even_at_the_edges() {
        // 3 × 3 pixels in blocks of 2: one whole block, two halves and a
        // corner.
        let stops = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
        let map = blocks(&stops, 3, 3, 2);
        assert_eq!(map, [[3.0; 3], [4.5; 3], [7.5; 3], [9.0; 3]]);
        assert_eq!(blocks(&stops, 3, 3, 1).len(), 9);
    }
}
