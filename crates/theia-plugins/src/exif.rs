//! What the plugins' JPEGs say in EXIF about how they were made:
//!
//! - **Theia and its version** (Software), and what it did, with the
//!   settings (ImageDescription). An image that has a description keeps
//!   it, with Theia's line under it, so a file made in steps lists them.
//! - **When the picture was taken,** so photo services such as Google
//!   Photos date an uploaded copy by that, not by when it was uploaded.
//!   The image's own EXIF says it best. Without it the file's modified
//!   time does: hdrshot and the NVIDIA app keep it at the capture time,
//!   and the plugins give it to their files as well.
//! - **The camera and the exposure,** from the image's EXIF.
//!
//! The rest of the image's EXIF is left behind. The location could give
//! away a home in a copy made for sharing, and the image's Orientation
//! would turn the picture a second time, as Theia has turned it already.
//! Its thumbnail shows the old picture, and the maker's note only makes
//! sense where the camera put it.

use std::path::Path;
use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use theia_codecs::Exif;
use theia_codecs::exif::{
    DATE_TIME, DATE_TIME_DIGITIZED, DATE_TIME_ORIGINAL, EXIF_IFD, EXIF_VERSION, EXPOSURE_TIME,
    F_NUMBER, FOCAL_LENGTH, Group, IMAGE_DESCRIPTION, LENS_MODEL, MAKE, MODEL, OFFSET_TIME,
    OFFSET_TIME_DIGITIZED, OFFSET_TIME_ORIGINAL, PHOTOGRAPHIC_SENSITIVITY, SOFTWARE, Value,
};

const ASCII: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;
const UNDEFINED: u16 = 7;

/// What the Software tag says.
pub const PROGRAM: &str = concat!("Theia ", env!("CARGO_PKG_VERSION"));

/// The most of an image's own description that is kept, in bytes, so that
/// everything fits in a JPEG segment's 64 KB, and of its other texts.
const LONGEST_DESCRIPTION: usize = 32_000;
const LONGEST_TEXT: usize = 1000;

/// When `input` was taken, as EXIF writes it: the local time, such as
/// "2025:08:31 19:49:52", and its offset from UTC, such as "+02:00". None
/// when the file has no modified time.
pub fn taken(input: &Path) -> Option<(String, String)> {
    let modified = std::fs::metadata(input).ok()?.modified().ok()?;
    local_time(modified)
}

/// `time` in this computer's time zone, as [`taken`] gives it.
pub fn local_time(time: SystemTime) -> Option<(String, String)> {
    let zoned = Timestamp::try_from(time)
        .ok()?
        .to_zoned_datetime(TimeZone::system());
    let stamp = zoned.strftime("%Y:%m:%d %H:%M:%S").to_string();
    let seconds = zoned.offset().seconds();
    let sign = if seconds < 0 { '-' } else { '+' };
    let minutes = seconds.unsigned_abs() / 60;
    Some((
        stamp,
        format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60),
    ))
}

/// The APP1 segment of the JPEG made of `input`, for the place after the
/// JFIF segment. `source` is the EXIF of `input`, and `step` what was done
/// to it, such as "SDR JPEG, white 203, peak 800, q95".
pub fn segment(input: &Path, source: Option<&Exif>, step: &str) -> Vec<u8> {
    // The image's own date, whose offset it may not know; a made up one
    // would be worse than none.
    let taken = match source.and_then(Exif::taken) {
        Some(stamp) => Some((
            stamp.to_owned(),
            source.and_then(Exif::taken_offset).map(str::to_owned),
        )),
        None => taken(input).map(|(stamp, offset)| (stamp, Some(offset))),
    };
    segment_of(source, step, taken)
}

fn segment_of(
    source: Option<&Exif>,
    step: &str,
    taken: Option<(String, Option<String>)>,
) -> Vec<u8> {
    let text = |group, id| {
        let text = source?.text_of(group, id)?;
        Some((id, ascii(shortened(text, LONGEST_TEXT))))
    };
    let number = |id| match &source?.tag(Group::Photo, id)?.value {
        Value::Fractions(parts) => match parts.as_slice() {
            [[top, bottom]] if *bottom != 0 => Some((
                id,
                (RATIONAL, [top.to_be_bytes(), bottom.to_be_bytes()].concat()),
            )),
            _ => None,
        },
        Value::Numbers(numbers) => {
            let value = u16::try_from(*numbers.first()?).ok()?;
            Some((id, (SHORT, value.to_be_bytes().to_vec())))
        }
        _ => None,
    };
    let description = match source.and_then(Exif::description) {
        Some(before) => format!(
            "{}\n{step}",
            shortened(before, LONGEST_DESCRIPTION).trim_end()
        ),
        None => step.to_owned(),
    };

    let mut image: Vec<Entry> = vec![
        (IMAGE_DESCRIPTION, ascii(&description)),
        (SOFTWARE, ascii(PROGRAM)),
    ];
    image.extend(
        [MAKE, MODEL]
            .map(|id| text(Group::Image, id))
            .into_iter()
            .flatten(),
    );
    let mut photo: Vec<Entry> = vec![(EXIF_VERSION, (UNDEFINED, b"0232".to_vec()))];
    photo.extend(
        [
            EXPOSURE_TIME,
            F_NUMBER,
            PHOTOGRAPHIC_SENSITIVITY,
            FOCAL_LENGTH,
        ]
        .map(number)
        .into_iter()
        .flatten(),
    );
    photo.extend(text(Group::Photo, LENS_MODEL));
    if let Some((stamp, offset)) = taken {
        image.push((DATE_TIME, ascii(&stamp)));
        photo.push((DATE_TIME_ORIGINAL, ascii(&stamp)));
        photo.push((DATE_TIME_DIGITIZED, ascii(&stamp)));
        if let Some(offset) = offset {
            for id in [OFFSET_TIME, OFFSET_TIME_ORIGINAL, OFFSET_TIME_DIGITIZED] {
                photo.push((id, ascii(&offset)));
            }
        }
    }

    // The first directory is at 8, right after the TIFF header; the photo's
    // follows it, and its place doesn't change the first one's length.
    let pointer = |at: usize| (EXIF_IFD, (LONG, (at as u32).to_be_bytes().to_vec()));
    image.push(pointer(0));
    let photo_at = 8 + directory(&image, 8).len();
    image.pop();
    image.push(pointer(photo_at));
    let payload = [
        b"Exif\0\0".as_slice(),
        b"MM\0\x2a",
        &8u32.to_be_bytes(),
        &directory(&image, 8),
        &directory(&photo, photo_at),
    ]
    .concat();
    let length = u16::try_from(payload.len() + 2).expect("the texts are limited");
    [&[0xFF, 0xE1], length.to_be_bytes().as_slice(), &payload].concat()
}

/// EXIF's text ends in NUL. It is ASCII by the letter; programs write
/// UTF-8, and Theia reads that.
fn ascii(text: &str) -> (u16, Vec<u8>) {
    (ASCII, [text.as_bytes(), b"\0"].concat())
}

/// `text`, or as much of its start as fits in `most` bytes.
fn shortened(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

type Entry = (u16, (u16, Vec<u8>));

/// A value's length with the byte that keeps the next value on an even
/// offset, as TIFF asks.
fn padded(length: usize) -> usize {
    length + length % 2
}

/// An IFD at `at` in the TIFF data, its entries sorted by tag as TIFF
/// asks, with no next IFD, then the values longer than four bytes, each
/// starting on an even offset.
fn directory(entries: &[Entry], at: usize) -> Vec<u8> {
    let mut entries = entries.to_vec();
    entries.sort_by_key(|(tag, _)| *tag);
    let mut values_at = at + 2 + entries.len() * 12 + 4;
    let mut ifd = (entries.len() as u16).to_be_bytes().to_vec();
    let mut values = Vec::new();
    for (tag, (kind, value)) in &entries {
        ifd.extend_from_slice(&tag.to_be_bytes());
        ifd.extend_from_slice(&kind.to_be_bytes());
        // The count is in values of the type.
        let size = match *kind {
            SHORT => 2,
            LONG => 4,
            RATIONAL => 8,
            _ => 1,
        };
        ifd.extend_from_slice(&((value.len() / size) as u32).to_be_bytes());
        if value.len() > 4 {
            ifd.extend_from_slice(&(values_at as u32).to_be_bytes());
            values.extend_from_slice(value);
            values.resize(padded(values.len()), 0);
            values_at += padded(value.len());
        } else {
            let mut inline = [0u8; 4];
            inline[..value.len()].copy_from_slice(value);
            ifd.extend_from_slice(&inline);
        }
    }
    ifd.extend_from_slice(&0u32.to_be_bytes());
    ifd.extend(values);
    ifd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(segment: &[u8]) -> Exif {
        assert_eq!(&segment[..2], &[0xFF, 0xE1]);
        let length = usize::from(u16::from_be_bytes([segment[2], segment[3]]));
        assert_eq!(length + 2, segment.len());
        assert_eq!(&segment[4..10], b"Exif\0\0");
        let exif = Exif::from_tiff(&segment[10..]).expect("tags");
        assert!(!exif.damaged);
        exif
    }

    fn texts(exif: &Exif) -> Vec<(String, String)> {
        let texts = exif.tags.iter().map(|tag| (tag.name(), tag.text()));
        texts.collect()
    }

    fn stamp() -> (String, Option<String>) {
        ("2025:08:31 19:49:52".to_owned(), Some("+02:00".to_owned()))
    }

    #[test]
    fn a_capture_gets_the_program_the_settings_and_the_date() {
        let segment = segment_of(None, "SDR JPEG, white 203, peak 800, q95", Some(stamp()));
        let expected = [
            ("ImageDescription", "SDR JPEG, white 203, peak 800, q95"),
            ("Software", PROGRAM),
            ("DateTime", "2025:08:31 19:49:52"),
            ("ExifVersion", "0232"),
            ("DateTimeOriginal", "2025:08:31 19:49:52"),
            ("DateTimeDigitized", "2025:08:31 19:49:52"),
            ("OffsetTime", "+02:00"),
            ("OffsetTimeOriginal", "+02:00"),
            ("OffsetTimeDigitized", "+02:00"),
        ];
        let expected = expected.map(|(name, text)| (name.to_owned(), text.to_owned()));
        assert_eq!(texts(&read(&segment)), expected);
        // TIFF puts every long value on an even offset.
        let tiff = &segment[10..];
        let u16_at = |at: usize| u16::from_be_bytes([tiff[at], tiff[at + 1]]);
        for entry in (0..usize::from(u16_at(8))).map(|index| 10 + index * 12) {
            if u16_at(entry + 2) == ASCII {
                assert_eq!(tiff[entry + 11] % 2, 0, "tag {:#x}", u16_at(entry));
            }
        }
    }

    /// A phone photo's copy has its camera, exposure and date, and nothing
    /// else of it: not where it was taken, and not how it lay.
    #[test]
    fn a_photo_s_copy_keeps_the_camera_and_never_the_place() {
        let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets/exif/phone.jpg");
        let image = theia_codecs::load_image_from_path(&photo).unwrap();
        let source = image.source.exif.as_ref().unwrap();
        assert!(source.has_location());
        let segment = segment(&photo, Some(source), "a step");
        let exif = read(&segment);
        let expected = [
            ("ImageDescription", "A test picture\na step"),
            ("Make", "Google"),
            ("Model", "Pixel 9"),
            ("Software", PROGRAM),
            ("DateTime", "2026:06:14 18:32:05"),
            ("ExposureTime", "1/1984 s"),
            ("FNumber", "f/1.68"),
            ("PhotographicSensitivity", "45"),
            ("ExifVersion", "0232"),
            ("DateTimeOriginal", "2026:06:14 18:32:05"),
            ("DateTimeDigitized", "2026:06:14 18:32:05"),
            ("OffsetTime", "+02:00"),
            ("OffsetTimeOriginal", "+02:00"),
            ("OffsetTimeDigitized", "+02:00"),
            ("FocalLength", "6.9 mm"),
            ("LensModel", "Pixel 9 back camera 6.9mm f/1.68"),
        ];
        let expected = expected.map(|(name, text)| (name.to_owned(), text.to_owned()));
        assert_eq!(texts(&exif), expected);
        assert!(!exif.has_location());
    }

    /// Step after step, the description lists them; and one too long to
    /// fit is cut, not refused.
    #[test]
    fn descriptions_add_up_and_always_fit() {
        let one = read(&segment_of(None, "one", None));
        let two = read(&segment_of(Some(&one), "two", None));
        assert_eq!(two.description(), Some("one\ntwo"));
        assert_eq!(two.taken(), None);

        let mut long = one;
        for tag in &mut long.tags {
            if tag.id == IMAGE_DESCRIPTION {
                tag.value = Value::Text("ż".repeat(100_000));
            }
        }
        let cut = read(&segment_of(Some(&long), "the step", Some(stamp())));
        assert!(cut.description().unwrap().ends_with("ż\nthe step"));
    }

    /// The image's own date wins over its file's, and stays without an
    /// offset when it has none.
    #[test]
    fn a_date_without_an_offset_gets_none() {
        let stamp = Some(("2020:01:02 03:04:05".to_owned(), None));
        let source = read(&segment_of(None, "one", stamp));
        let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let exif = read(&segment(&photo, Some(&source), "two"));
        assert_eq!(exif.taken(), Some("2020:01:02 03:04:05"));
        assert_eq!(exif.taken_offset(), None);
    }

    #[test]
    fn local_time_has_the_offset_of_its_day() {
        let (stamp, offset) = local_time(SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(stamp.len(), 19);
        assert_eq!(&stamp[4..5], ":");
        assert!(
            offset.starts_with(['+', '-']) && offset.len() == 6,
            "{offset}"
        );
        // The stamp read as UTC, less the offset, is the time itself.
        let local = jiff::civil::DateTime::strptime("%Y:%m:%d %H:%M:%S", &stamp).unwrap();
        let as_utc = local.to_zoned_datetime(TimeZone::UTC).unwrap().timestamp();
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let hours: i64 = offset[1..3].parse().unwrap();
        let minutes: i64 = offset[4..].parse().unwrap();
        let shift = jiff::SignedDuration::from_mins(sign * (hours * 60 + minutes));
        assert_eq!(as_utc.as_second() - shift.as_secs(), 0);
    }
}
