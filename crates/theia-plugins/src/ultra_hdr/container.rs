//! The Ultra HDR file around two JPEGs: the base, then the gain map. It
//! follows Google's Ultra HDR 1.1 layout. The base carries an XMP
//! container directory and an MPF index of the two images; the gain map
//! carries its numbers both as Adobe's `hdrgm` XMP and as ISO 21496-1
//! binary metadata, which mean the same. Theia's reader,
//! theia-codecs' `gain_map.rs`, reads both.
//!
//! Adapted from `ultrahdr.rs` of hdrshot-core 2.10.0
//! (https://github.com/snaketech-tu/hdrshot), licensed under the Apache
//! License, Version 2.0; see LICENSE-APACHE next to this file. Changed for
//! Theia: the gain map has a channel per color, each with its own range,
//! and both kinds of metadata say so; the offset is the caller's; the
//! images are encoded elsewhere; the names are Theia's.

use crate::sdr_jpeg::{insert_at, insert_segments as splice};

/// Added to the SDR and the HDR light before their ratio is taken, so
/// black needs no endless gain: 1/64, as libultrahdr and hdrshot use.
/// A gain map that only brightens has none: SDR to HDR's.
pub const OFFSET: f32 = 1.0 / 64.0;

/// A gain map's numbers, in stops, as the `hdrgm` XMP has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gains {
    /// The gain at a map value of 0 and of 255, for red, green and blue.
    pub min_stops: [f32; 3],
    pub max_stops: [f32; 3],
    /// The display's headroom, in stops above SDR white, from which the
    /// whole gain applies.
    pub headroom: f32,
    /// Added to the base's light before the gain and taken away after,
    /// for the SDR and the HDR picture alike.
    pub offset: f32,
}

/// The file: `base` with its XMP, ISO 21496-1 version and MPF index
/// added, after its EXIF where it has some, then `map` with its numbers
/// added.
pub fn assemble(base: &[u8], map: &[u8], gains: &Gains) -> Vec<u8> {
    let mut map_segments = xmp_segment(&gain_map_xmp(gains));
    map_segments.extend(iso_segment(&iso_metadata(gains)));
    let map = splice(map, &map_segments);

    let mut head = xmp_segment(&primary_xmp(map.len()));
    // The base gives ISO 21496-1's version only.
    head.extend(iso_segment(&[0, 0, 0, 0]));
    let mpf_at = insert_at(base) + head.len();
    let primary_length = base.len() + head.len() + MPF_SEGMENT_LENGTH;
    // The TIFF header follows the marker, the length and "MPF\0".
    let mpf = mpf_segment(primary_length, map.len(), mpf_at + 8);
    debug_assert_eq!(mpf.len(), MPF_SEGMENT_LENGTH);
    head.extend(mpf);

    let mut file = splice(base, &head);
    debug_assert_eq!(file.len(), primary_length);
    file.extend_from_slice(&map);
    file
}

/// A JPEG marker segment: `FF`, the marker, the length and `payload`.
fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len() + 2).expect("a segment of a few hundred bytes");
    let mut segment = vec![0xFF, marker];
    segment.extend_from_slice(&length.to_be_bytes());
    segment.extend_from_slice(payload);
    segment
}

const XMP_NAMESPACE: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const ISO_NAMESPACE: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";

fn xmp_segment(xmp: &str) -> Vec<u8> {
    segment(0xE1, &[XMP_NAMESPACE, xmp.as_bytes()].concat())
}

fn iso_segment(payload: &[u8]) -> Vec<u8> {
    segment(0xE2, &[ISO_NAMESPACE, payload].concat())
}

/// The base's XMP: the container directory, which names the gain map.
fn primary_xmp(gain_map_length: usize) -> String {
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Theia">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:hdrgm="http://ns.adobe.com/hdr-gain-map/1.0/"
    xmlns:Container="http://ns.google.com/photos/1.0/container/"
    xmlns:Item="http://ns.google.com/photos/1.0/container/item/"
    hdrgm:Version="1.0">
   <Container:Directory>
    <rdf:Seq>
     <rdf:li rdf:parseType="Resource">
      <Container:Item Item:Semantic="Primary" Item:Mime="image/jpeg"/>
     </rdf:li>
     <rdf:li rdf:parseType="Resource">
      <Container:Item Item:Semantic="GainMap" Item:Mime="image/jpeg" Item:Length="{gain_map_length}"/>
     </rdf:li>
    </rdf:Seq>
   </Container:Directory>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#
    )
}

/// The gain map's XMP: its numbers, with a value per channel for the
/// gains' range.
fn gain_map_xmp(gains: &Gains) -> String {
    let list = |values: [f32; 3]| {
        values
            .map(|value| format!("\n     <rdf:li>{value:.6}</rdf:li>"))
            .concat()
    };
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Theia">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:hdrgm="http://ns.adobe.com/hdr-gain-map/1.0/"
    hdrgm:Version="1.0"
    hdrgm:Gamma="1"
    hdrgm:OffsetSDR="{offset:.6}"
    hdrgm:OffsetHDR="{offset:.6}"
    hdrgm:HDRCapacityMin="0"
    hdrgm:HDRCapacityMax="{:.6}"
    hdrgm:BaseRenditionIsHDR="False">
   <hdrgm:GainMapMin>
    <rdf:Seq>{}
    </rdf:Seq>
   </hdrgm:GainMapMin>
   <hdrgm:GainMapMax>
    <rdf:Seq>{}
    </rdf:Seq>
   </hdrgm:GainMapMax>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#,
        gains.headroom,
        list(gains.min_stops),
        list(gains.max_stops),
        offset = gains.offset,
    )
}

/// The gain map's ISO 21496-1 metadata, as a JPEG holds it: three
/// channels, applied in the base's color space, from SDR to HDR. Each
/// value is a fraction over a fixed denominator.
fn iso_metadata(gains: &Gains) -> Vec<u8> {
    const DENOMINATOR: u32 = 1 << 16;
    const MULTICHANNEL: u8 = 0x80;
    const BASE_COLOR_SPACE: u8 = 0x40;
    let signed = |value: f32| (value * DENOMINATOR as f32).round() as i32;
    let unsigned = |value: f32| (value.max(0.0) * DENOMINATOR as f32).round() as u32;
    let mut metadata = Vec::with_capacity(5 + 2 * 8 + 3 * 5 * 8);
    metadata.extend_from_slice(&0u16.to_be_bytes()); // the minimum version
    metadata.extend_from_slice(&0u16.to_be_bytes()); // the writer's version
    metadata.push(MULTICHANNEL | BASE_COLOR_SPACE);
    for headroom in [0.0, gains.headroom] {
        metadata.extend_from_slice(&unsigned(headroom).to_be_bytes());
        metadata.extend_from_slice(&DENOMINATOR.to_be_bytes());
    }
    for channel in 0..3 {
        for value in [gains.min_stops[channel], gains.max_stops[channel]] {
            metadata.extend_from_slice(&signed(value).to_be_bytes());
            metadata.extend_from_slice(&DENOMINATOR.to_be_bytes());
        }
        metadata.extend_from_slice(&unsigned(1.0).to_be_bytes()); // gamma
        metadata.extend_from_slice(&DENOMINATOR.to_be_bytes());
        for offset in [gains.offset, gains.offset] {
            metadata.extend_from_slice(&signed(offset).to_be_bytes());
            metadata.extend_from_slice(&DENOMINATOR.to_be_bytes());
        }
    }
    metadata
}

/// The MPF APP2 segment, the index of the two images. `tiff_at` is where
/// its TIFF header will be in the file; the images' offsets count from
/// there.
fn mpf_segment(primary_length: usize, gain_map_length: usize, tiff_at: usize) -> Vec<u8> {
    const UNDEFINED: u16 = 7;
    const LONG: u16 = 4;
    let mut tiff = Vec::with_capacity(82);
    tiff.extend_from_slice(b"MM\0\x2a");
    tiff.extend_from_slice(&8u32.to_be_bytes());
    tiff.extend_from_slice(&3u16.to_be_bytes());
    let entry = |tiff: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]| {
        tiff.extend_from_slice(&tag.to_be_bytes());
        tiff.extend_from_slice(&kind.to_be_bytes());
        tiff.extend_from_slice(&count.to_be_bytes());
        tiff.extend_from_slice(&value);
    };
    entry(&mut tiff, 0xB000, UNDEFINED, 4, *b"0100"); // MPFVersion
    entry(&mut tiff, 0xB001, LONG, 1, 2u32.to_be_bytes()); // NumberOfImages
    // MPEntry: two entries of 16 bytes, right after this directory.
    let entries_at = 8 + 2 + 3 * 12 + 4;
    entry(
        &mut tiff,
        0xB002,
        UNDEFINED,
        32,
        (entries_at as u32).to_be_bytes(),
    );
    tiff.extend_from_slice(&0u32.to_be_bytes()); // no next directory
    let mp_entry = |tiff: &mut Vec<u8>, attribute: u32, size: usize, offset: usize| {
        tiff.extend_from_slice(&attribute.to_be_bytes());
        tiff.extend_from_slice(&(size as u32).to_be_bytes());
        tiff.extend_from_slice(&(offset as u32).to_be_bytes());
        tiff.extend_from_slice(&[0; 4]); // no dependent images
    };
    // The base is a baseline MP primary image, at offset 0.
    mp_entry(&mut tiff, 0x0003_0000, primary_length, 0);
    mp_entry(&mut tiff, 0, gain_map_length, primary_length - tiff_at);
    segment(0xE2, &[b"MPF\0".as_slice(), &tiff].concat())
}

/// The MPF segment's length, which its values don't change.
const MPF_SEGMENT_LENGTH: usize = 4 + 4 + 8 + 2 + 3 * 12 + 4 + 32;

#[cfg(test)]
mod tests {
    use super::*;

    fn gains() -> Gains {
        Gains {
            min_stops: [-5.5, -1.0, -0.25],
            max_stops: [4.0, 4.25, 2.5],
            headroom: 4.25,
            offset: OFFSET,
        }
    }

    /// Two JPEGs back to back, which the MPF index and the XMP find.
    #[test]
    fn mpf_and_the_xmp_find_the_gain_map() {
        // Stand-ins for the two encoded JPEGs: a start, a JFIF segment on
        // the base, and an end.
        let base = [
            &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00][..],
            &[0x55; 40],
            &[0xFF, 0xD9],
        ]
        .concat();
        let map = [&[0xFF, 0xD8][..], &[0x66; 20], &[0xFF, 0xD9]].concat();
        let file = assemble(&base, &map, &gains());
        let second = file
            .windows(4)
            .rposition(|bytes| bytes == [0xFF, 0xD9, 0xFF, 0xD8])
            .unwrap()
            + 2;
        assert_eq!(&file[..2], &[0xFF, 0xD8]);
        // MPF gives the second image's size, and its offset from MPF's
        // TIFF header.
        let mpf = file.windows(4).position(|bytes| bytes == b"MPF\0").unwrap() + 4;
        let u32_at = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let entries = mpf + u32_at(mpf + 8 + 2 + 2 * 12 + 8);
        assert_eq!(u32_at(entries + 4), second, "the base's size");
        assert_eq!(
            u32_at(entries + 16 + 4),
            file.len() - second,
            "the gain map's size"
        );
        assert_eq!(
            mpf + u32_at(entries + 16 + 8),
            second,
            "the gain map's offset"
        );
        let base_text = String::from_utf8_lossy(&file[..second]);
        assert!(base_text.contains(&format!("Item:Length=\"{}\"", file.len() - second)));
        let map_text = String::from_utf8_lossy(&file[second..]);
        assert!(map_text.contains("<rdf:li>4.250000</rdf:li>"), "{map_text}");
        assert!(map_text.contains("urn:iso:std:iso:ts:21496:-1"));
    }

    #[test]
    fn iso_metadata_has_three_channels() {
        let metadata = iso_metadata(&gains());
        assert_eq!(metadata.len(), 5 + 2 * 8 + 3 * 5 * 8);
        assert_eq!(metadata[4], 0xC0, "three channels, in the base's colors");
        let fraction = |at: usize| {
            let numerator = i32::from_be_bytes(metadata[at..at + 4].try_into().unwrap());
            let denominator = u32::from_be_bytes(metadata[at + 4..at + 8].try_into().unwrap());
            numerator as f32 / denominator as f32
        };
        assert_eq!(fraction(13), 4.25, "the HDR picture's headroom");
        // Each channel: min, max, gamma, two offsets.
        let channel = |index: usize| 21 + index * 40;
        assert_eq!(fraction(channel(0)), -5.5);
        assert_eq!(fraction(channel(1) + 8), 4.25);
        assert_eq!(fraction(channel(2)), -0.25);
        assert_eq!(fraction(channel(2) + 16), 1.0, "gamma");
        assert_eq!(fraction(channel(1) + 24), 1.0 / 64.0, "the SDR offset");
        let plain = iso_metadata(&Gains {
            offset: 0.0,
            ..gains()
        });
        assert_eq!(&plain[channel(1) + 24..channel(1) + 28], &[0; 4], "none");
    }
}
