//! Where each format keeps its EXIF. Each function is given the whole
//! file, or the item of an AVIF, and returns None when it holds no EXIF.

use super::{
    COPYRIGHT, DATE_TIME, EXIF_IFD, Exif, GPS_IFD, IMAGE_DESCRIPTION, MAKE, MODEL, Reader,
    SOFTWARE, Tiff,
};

/// What a JPEG puts before the TIFF structure. Some programs put it in
/// PNG and WebP too, which don't ask for it.
const PREFIX: &[u8] = b"Exif\0\0";

/// The first APP1 segment that says it is EXIF.
pub(crate) fn in_jpeg(file: &[u8]) -> Option<Exif> {
    if !file.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let &[0xFF, marker] = file.get(at..at + 2)? else {
            return None;
        };
        match marker {
            // Fill before a marker, and markers without a body.
            0xFF => {
                at += 1;
                continue;
            }
            0x01 | 0xD0..=0xD7 => {
                at += 2;
                continue;
            }
            // The image data or the end follows.
            0xDA | 0xD9 => return None,
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes(
            file.get(at + 2..at + 4)?.try_into().ok()?,
        ));
        let body = file.get(at + 4..at + 2 + length.max(2))?;
        if marker == 0xE1
            && let Some(tiff) = body.strip_prefix(PREFIX)
        {
            return Exif::from_tiff(tiff);
        }
        at += 2 + length.max(2);
    }
}

/// The `eXIf` chunk, before the image data or after it.
pub(crate) fn in_png(file: &[u8]) -> Option<Exif> {
    let mut at = 8;
    loop {
        let length = u32::from_be_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind = file.get(at + 4..at + 8)?;
        let end = (at + 8).checked_add(length)?;
        if kind == b"eXIf" {
            return from_payload(file.get(at + 8..end)?);
        }
        // The chunk's checksum follows it.
        at = end.checked_add(4)?;
    }
}

/// The `EXIF` chunk of the RIFF container.
pub(crate) fn in_webp(file: &[u8]) -> Option<Exif> {
    let mut at = 12;
    loop {
        let kind = file.get(at..at + 4)?;
        let length = u32::from_le_bytes(file.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let end = (at + 8).checked_add(length)?;
        if kind == b"EXIF" {
            return from_payload(file.get(at + 8..end)?);
        }
        at = end.checked_add(length % 2)?;
    }
}

/// An AVIF's `Exif` item: how far on the TIFF structure starts, then the
/// data.
pub(crate) fn in_avif_item(item: &[u8]) -> Option<Exif> {
    let tiff = item
        .get(..4)
        .and_then(|offset| offset.try_into().ok())
        .map(|offset| u32::from_be_bytes(offset) as usize)
        .and_then(|offset| item.get(offset.checked_add(4)?..));
    match tiff {
        Some(tiff) => from_payload(tiff),
        None => Some(Exif::unreadable()),
    }
}

/// A JPEG XR file, which is itself a directory like TIFF's. Its first one
/// describes the pixels, which isn't EXIF, so only the tags about how the
/// picture was made count, and the directories EXIF puts beside them.
pub(crate) fn in_jxr(file: &[u8]) -> Option<Exif> {
    // "II", 0xBC and the version. The decoder has checked it.
    if !file.starts_with(b"II\xBC") {
        return None;
    }
    let mut reader = Reader::new(Tiff {
        data: file,
        big_endian: false,
    });
    reader.first_directory(|id| {
        matches!(
            id,
            IMAGE_DESCRIPTION | MAKE | MODEL | SOFTWARE | DATE_TIME | COPYRIGHT | EXIF_IFD
                | GPS_IFD
                // DocumentName, Artist and HostComputer.
                | 0x010D | 0x013B | 0x013C
        )
    });
    reader.finish()
}

fn from_payload(payload: &[u8]) -> Option<Exif> {
    Exif::from_tiff(payload.strip_prefix(PREFIX).unwrap_or(payload))
}
