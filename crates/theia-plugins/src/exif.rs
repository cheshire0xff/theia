//! The capture date the SDR JPEG and the Ultra HDR base carry in EXIF, so
//! photo services such as Google Photos date an uploaded copy by when the
//! picture was taken, not by when it was uploaded. A file's modified time
//! is what Theia knows of that date: hdrshot and the NVIDIA app keep it at
//! the capture time, and the plugins give it to their files as well.
//!
//! The segment holds only dates: DateTime, DateTimeOriginal and
//! DateTimeDigitized in the local time then, and the offset from UTC that
//! the local time had, as EXIF 2.32's OffsetTime tags.

use std::path::Path;
use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;

const ASCII: u16 = 2;
const LONG: u16 = 4;
const UNDEFINED: u16 = 7;

const DATE_TIME: u16 = 0x0132;
const EXIF_IFD: u16 = 0x8769;
const EXIF_VERSION: u16 = 0x9000;
const DATE_TIME_ORIGINAL: u16 = 0x9003;
const DATE_TIME_DIGITIZED: u16 = 0x9004;
const OFFSET_TIME: u16 = 0x9010;
const OFFSET_TIME_ORIGINAL: u16 = 0x9011;
const OFFSET_TIME_DIGITIZED: u16 = 0x9012;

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

/// The APP1 segment of a JPEG holding the dates, for the place after the
/// JFIF segment: `stamp` as "YYYY:MM:DD HH:MM:SS" and `offset` as
/// "+HH:MM".
pub fn date_segment(stamp: &str, offset: &str) -> Vec<u8> {
    let ascii = |text: &str| (ASCII, [text.as_bytes(), b"\0"].concat());
    // IFD0 is at 8, right after the TIFF header; the Exif IFD follows it.
    let ifd0_length = directory_length(&[(DATE_TIME, ascii(stamp))]) + 12;
    let exif_at = 8 + ifd0_length;
    let mut tiff = b"MM\0\x2a".to_vec();
    tiff.extend_from_slice(&8u32.to_be_bytes());
    tiff.extend(directory(
        &[
            (DATE_TIME, ascii(stamp)),
            (EXIF_IFD, (LONG, (exif_at as u32).to_be_bytes().to_vec())),
        ],
        8,
    ));
    debug_assert_eq!(tiff.len(), exif_at);
    tiff.extend(directory(
        &[
            (EXIF_VERSION, (UNDEFINED, b"0232".to_vec())),
            (DATE_TIME_ORIGINAL, ascii(stamp)),
            (DATE_TIME_DIGITIZED, ascii(stamp)),
            (OFFSET_TIME, ascii(offset)),
            (OFFSET_TIME_ORIGINAL, ascii(offset)),
            (OFFSET_TIME_DIGITIZED, ascii(offset)),
        ],
        exif_at,
    ));
    let payload = [b"Exif\0\0".as_slice(), &tiff].concat();
    let length = u16::try_from(payload.len() + 2).expect("a segment of a few hundred bytes");
    [&[0xFF, 0xE1], length.to_be_bytes().as_slice(), &payload].concat()
}

type Entry = (u16, (u16, Vec<u8>));

/// The bytes an IFD takes with the values that don't fit in its entries.
fn directory_length(entries: &[Entry]) -> usize {
    2 + entries.len() * 12 + 4 + values_length(entries)
}

fn values_length(entries: &[Entry]) -> usize {
    entries
        .iter()
        .map(|(_, (_, value))| {
            if value.len() > 4 {
                padded(value.len())
            } else {
                0
            }
        })
        .sum()
}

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
        // The count is in values of the type: bytes for ASCII and
        // UNDEFINED, four-byte numbers for LONG.
        let size = if *kind == LONG { 4 } else { 1 };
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
pub(crate) mod tests {
    use super::*;

    /// The ASCII value of `tag` in the APP1 segment `segment`, found by
    /// reading its TIFF data as a reader does: IFD0, then the Exif IFD.
    pub(crate) fn read_tag(segment: &[u8], tag: u16) -> Option<String> {
        assert_eq!(&segment[..2], &[0xFF, 0xE1]);
        assert_eq!(&segment[4..10], b"Exif\0\0");
        let tiff = &segment[10..];
        assert_eq!(&tiff[..4], b"MM\0\x2a");
        let u16_at = |at: usize| u16::from_be_bytes([tiff[at], tiff[at + 1]]);
        let u32_at = |at: usize| u32::from_be_bytes(tiff[at..at + 4].try_into().unwrap()) as usize;
        let find = |ifd: usize, wanted: u16| {
            (0..usize::from(u16_at(ifd)))
                .map(|index| ifd + 2 + index * 12)
                .find(|&entry| u16_at(entry) == wanted)
        };
        let ifd0 = u32_at(4);
        let pointer = find(ifd0, EXIF_IFD)?;
        assert_eq!((u16_at(pointer + 2), u32_at(pointer + 4)), (LONG, 1));
        let exif = u32_at(pointer + 8);
        let entry = find(ifd0, tag).or_else(|| find(exif, tag))?;
        assert_eq!(u16_at(entry + 2), ASCII);
        let count = u32_at(entry + 4);
        let at = if count > 4 {
            u32_at(entry + 8)
        } else {
            entry + 8
        };
        assert_eq!(at % 2, 0, "tag {tag:#x}'s value starts on an even offset");
        let text = &tiff[at..at + count];
        assert_eq!(text.last(), Some(&0), "ends in NUL");
        Some(String::from_utf8(text[..count - 1].to_vec()).unwrap())
    }

    #[test]
    fn the_segment_holds_the_dates() {
        let segment = date_segment("2025:08:31 19:49:52", "+02:00");
        let length = usize::from(u16::from_be_bytes([segment[2], segment[3]]));
        assert_eq!(length + 2, segment.len());
        for tag in [DATE_TIME, DATE_TIME_ORIGINAL, DATE_TIME_DIGITIZED] {
            assert_eq!(
                read_tag(&segment, tag).as_deref(),
                Some("2025:08:31 19:49:52")
            );
        }
        for tag in [OFFSET_TIME, OFFSET_TIME_ORIGINAL, OFFSET_TIME_DIGITIZED] {
            assert_eq!(read_tag(&segment, tag).as_deref(), Some("+02:00"));
        }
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
