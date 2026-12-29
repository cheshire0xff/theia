//! Gain maps in JPEG (FR-1.7): Ultra HDR and ISO 21496-1 files hold an
//! SDR JPEG followed by a second JPEG, the gain map, found through the
//! base image's MPF index or its XMP container directory. The map's numbers
//! come from ISO 21496-1 binary metadata or Adobe's `hdrgm` XMP, which mean
//! the same. The map is kept as stored; the viewer applies it.
//!
//! Adapted from `input/jpeg.rs` and `input/gainmap.rs` of hdrshot-core
//! 2.7.0 (https://github.com/snaketech-tu/hdrshot), licensed under the
//! Apache License, Version 2.0; see LICENSE-APACHE in the `avif` directory.
//! Changed for Theia: the map is returned as stored rather than applied,
//! the base image is decoded elsewhere through its ICC profile, Apple's
//! own gain maps are left out, the orientation is applied by the caller, a
//! map the file announces but doesn't hold is reported, and errors use
//! Theia's messages.

use image::{DynamicImage, ImageFormat};

use theia_core::color::GainMapParams;

use super::Orientation;

const XMP_NAMESPACE: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const ISO_NAMESPACE: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";

/// Which metadata described a gain map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GainMapMetadata {
    /// ISO 21496-1 binary metadata.
    Iso,
    /// Adobe's `hdrgm` XMP, the original Ultra HDR format.
    UltraHdrXmp,
}

impl GainMapMetadata {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Iso => "ISO 21496-1",
            Self::UltraHdrXmp => "Ultra HDR",
        }
    }
}

/// A gain map as the file stores it: 8-bit values, often smaller than the
/// image, and the numbers that turn them into gains.
#[derive(Clone, Debug)]
pub struct GainMap {
    pub width: u32,
    pub height: u32,
    /// 1 when one map serves all three channels, 3 for one each.
    pub channels: u8,
    /// Rows top to bottom: one byte a pixel for one channel, RGBA for three
    /// (alpha unused), so the GPU takes them as they are.
    pub samples: Vec<u8>,
    pub params: GainMapParams,
    pub metadata: GainMapMetadata,
}

impl GainMap {
    /// Bytes per pixel in [`Self::samples`].
    pub const fn bytes_per_pixel(&self) -> usize {
        if self.channels == 1 { 1 } else { 4 }
    }

    /// Turns the map with its image.
    pub(super) fn turn(&mut self, orientation: Orientation) {
        let (width, height) = (self.width, self.height);
        self.samples = if self.channels == 1 {
            orientation.apply(&self.samples, width, height)
        } else {
            orientation
                .apply(self.samples.as_chunks::<4>().0, width, height)
                .into_flattened()
        };
        (self.width, self.height) = orientation.size(width, height);
    }

    /// The map's values (0 to 1) at the center of pixel (`x`, `y`) of a
    /// `width` by `height` image: between the map's pixels when it is
    /// smaller, interpolated as the GPU's linear filter does.
    pub fn sample(&self, x: u32, y: u32, width: u32, height: u32) -> [f32; 3] {
        let axis = |position: u32, image: u32, map: u32| -> (usize, usize, f32) {
            let at = ((position as f32 + 0.5) * map as f32 / image as f32 - 0.5)
                .clamp(0.0, map as f32 - 1.0);
            let first = at.floor() as usize;
            (first, (first + 1).min(map as usize - 1), at - first as f32)
        };
        let (x0, x1, fx) = axis(x, width, self.width);
        let (y0, y1, fy) = axis(y, height, self.height);
        let stride = self.bytes_per_pixel();
        let row = self.width as usize;
        let at = |column: usize, line: usize, channel: usize| {
            f32::from(self.samples[(line * row + column) * stride + channel]) / 255.0
        };
        std::array::from_fn(|channel| {
            let channel = channel.min(usize::from(self.channels) - 1);
            let top = at(x0, y0, channel) * (1.0 - fx) + at(x1, y0, channel) * fx;
            let bottom = at(x0, y1, channel) * (1.0 - fx) + at(x1, y1, channel) * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }
}

/// The gain map of the JPEG in `bytes`, whose base image is `width` by
/// `height`. `Ok(None)` when the file has none and doesn't say it has one;
/// an error, for the details, when it says so but the map is missing or
/// can't be read. The base image shows either way.
pub fn read(bytes: &[u8], width: u32, height: u32) -> Result<Option<GainMap>, String> {
    let base = Segments::read(bytes, 0);
    let announced = base.iso.is_some() || base.xmp_text().is_some_and(announces_map);
    for (offset, size) in base.candidates(bytes.len()) {
        let Some(jpeg) = bytes.get(offset..(offset + size).min(bytes.len())) else {
            continue;
        };
        if !jpeg.starts_with(&[0xFF, 0xD8]) {
            continue;
        }
        let segments = Segments::read(jpeg, offset);
        let (params, metadata) = match segments.iso.and_then(parse_iso) {
            Some(params) => (params, GainMapMetadata::Iso),
            None => match segments.xmp_text().and_then(parse_hdrgm) {
                Some(params) => (params, GainMapMetadata::UltraHdrXmp),
                // A depth map or another auxiliary image.
                None => continue,
            },
        };
        let map = decode_map(jpeg, params, metadata)?;
        // The image fits the GPU, so a map no larger fits too.
        if map.width > width || map.height > height {
            return Err(format!(
                "the map, {}x{}, is larger than the image",
                map.width, map.height
            ));
        }
        return Ok(Some(map));
    }
    if announced {
        Err("announced, but the file holds no gain map".to_owned())
    } else {
        Ok(None)
    }
}

/// Whether the base image's XMP says the file has a map Theia reads: the
/// `hdrgm` namespace, or a container directory naming one. Apple's own
/// `HDRGainMap` namespace doesn't count, as Theia leaves those maps out.
fn announces_map(xmp: &str) -> bool {
    xmp.contains("hdrgm:") || xmp.contains("Semantic=\"GainMap\"")
}

fn decode_map(
    jpeg: &[u8],
    params: GainMapParams,
    metadata: GainMapMetadata,
) -> Result<GainMap, String> {
    let image = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
        .map_err(|error| format!("unreadable: {error}"))?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return Err("unreadable: the map is empty".to_owned());
    }
    let (channels, samples) = match image {
        DynamicImage::ImageLuma8(gray) => (1, gray.into_raw()),
        other => (3, other.into_rgba8().into_raw()),
    };
    Ok(GainMap {
        width,
        height,
        channels,
        samples,
        params,
        metadata,
    })
}

/// What the marker segments before a JPEG's image data hold.
#[derive(Default)]
struct Segments<'a> {
    xmp: Option<&'a [u8]>,
    /// The MPF TIFF structure and where it starts in the file.
    mpf: Option<(usize, &'a [u8])>,
    iso: Option<&'a [u8]>,
}

impl<'a> Segments<'a> {
    /// Reads the segments of the JPEG at the start of `jpeg`, which lies
    /// at `offset` in the file.
    fn read(jpeg: &'a [u8], offset: usize) -> Self {
        let mut segments = Self::default();
        let mut at = 2;
        while let (Some(&0xFF), Some(&marker)) = (jpeg.get(at), jpeg.get(at + 1)) {
            if marker == 0xFF {
                at += 1;
                continue;
            }
            let Some(length) = jpeg
                .get(at + 2..at + 4)
                .map(|bytes| usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
            else {
                break;
            };
            let Some(body) = jpeg.get(at + 4..at + 2 + length.max(2)) else {
                break;
            };
            match marker {
                0xE1 if body.starts_with(XMP_NAMESPACE) => {
                    segments.xmp.get_or_insert(&body[XMP_NAMESPACE.len()..]);
                }
                0xE2 if body.starts_with(b"MPF\0") => {
                    segments.mpf.get_or_insert((offset + at + 8, &body[4..]));
                }
                0xE2 if body.starts_with(ISO_NAMESPACE) => {
                    segments.iso.get_or_insert(&body[ISO_NAMESPACE.len()..]);
                }
                // Start of scan: the image data follows.
                0xDA => break,
                _ => {}
            }
            at += 2 + length;
        }
        segments
    }

    fn xmp_text(&self) -> Option<&'a str> {
        std::str::from_utf8(self.xmp?).ok()
    }

    /// Where the file's other images may start, and their sizes: from the
    /// MPF index, then from Ultra HDR's container directory, which gives
    /// the gain map's length and puts it at the end of the file.
    fn candidates(&self, file_size: usize) -> Vec<(usize, usize)> {
        let mut candidates = self.mpf_images();
        if let Some(length) = self
            .xmp_text()
            .and_then(|xmp| xmp.split("Item:Semantic=\"GainMap\"").nth(1))
            .and_then(|rest| xmp_values(rest, "Item:Length"))
            .and_then(|values| values.first().copied())
            .map(|length| length as usize)
            .filter(|&length| length > 0 && length < file_size)
        {
            candidates.push((file_size - length, length));
        }
        candidates
    }

    /// Where the other images of the file start, from the MPF index.
    fn mpf_images(&self) -> Vec<(usize, usize)> {
        let Some((tiff_at, mpf)) = self.mpf else {
            return Vec::new();
        };
        let images = || -> Option<Vec<(usize, usize)>> {
            let tiff = Tiff::new(mpf)?;
            let entry = tiff
                .entries(tiff.u32(4)? as usize)?
                .find(|entry| entry.tag == 0xB002)?;
            let (count, at) = (entry.count as usize / 16, entry.value as usize);
            Some(
                (0..count.min(16))
                    .filter_map(|index| {
                        let size = tiff.u32(at + 16 * index + 4)? as usize;
                        let offset = tiff.u32(at + 16 * index + 8)? as usize;
                        // Offset 0 is the base image itself.
                        (offset != 0).then_some((tiff_at + offset, size))
                    })
                    .collect(),
            )
        };
        images().unwrap_or_default()
    }
}

/// Parses ISO 21496-1 metadata, as it follows the
/// `urn:iso:std:iso:ts:21496:-1` name in a JPEG APP2 segment. `None` for a
/// version this doesn't know, or for data that doesn't add up, such as the
/// version alone, which JPEGs put in their base image.
fn parse_iso(data: &[u8]) -> Option<GainMapParams> {
    let mut reader = Reader { data, at: 0 };
    let minimum_version = reader.u16()?;
    let _writer_version = reader.u16()?;
    if minimum_version != 0 {
        return None;
    }
    let flags = reader.u8()?;
    let channels = if flags & 0x80 != 0 { 3 } else { 1 };
    let common = (flags & 0x08 != 0).then(|| reader.u32()).flatten();
    if flags & 0x08 != 0 && common.is_none_or(|denominator| denominator == 0) {
        return None;
    }
    let fraction = |reader: &mut Reader, signed: bool| -> Option<f32> {
        let numerator = reader.u32()?;
        let denominator = common.map_or_else(|| reader.u32(), Some)?;
        let numerator = if signed {
            f64::from(numerator as i32)
        } else {
            f64::from(numerator)
        };
        (denominator != 0).then(|| (numerator / f64::from(denominator)) as f32)
    };
    let base_headroom = fraction(&mut reader, false)?;
    let alternate_headroom = fraction(&mut reader, false)?;
    let mut params = GainMapParams {
        min_stops: [0.0; 3],
        max_stops: [0.0; 3],
        gamma: [1.0; 3],
        offset_base: [0.0; 3],
        offset_alternate: [0.0; 3],
        base_headroom,
        alternate_headroom,
    };
    for channel in 0..channels {
        params.min_stops[channel] = fraction(&mut reader, true)?;
        params.max_stops[channel] = fraction(&mut reader, true)?;
        params.gamma[channel] = fraction(&mut reader, false).filter(|gamma| *gamma > 0.0)?;
        params.offset_base[channel] = fraction(&mut reader, true)?;
        params.offset_alternate[channel] = fraction(&mut reader, true)?;
    }
    fill_channels(&mut params, channels);
    valid(&params).then_some(params)
}

/// Reads `hdrgm` XMP, as Ultra HDR JPEGs carry in their gain map image.
fn parse_hdrgm(xmp: &str) -> Option<GainMapParams> {
    let values = |name: &str, default: Option<f32>| -> Option<Vec<f32>> {
        match xmp_values(xmp, name) {
            Some(values) if !values.is_empty() => Some(values),
            Some(_) => None,
            None => default.map(|value| vec![value]),
        }
    };
    let max = values("hdrgm:GainMapMax", None)?;
    let capacity_max = *values("hdrgm:HDRCapacityMax", None)?.first()?;
    let min = values("hdrgm:GainMapMin", Some(0.0))?;
    let gamma = values("hdrgm:Gamma", Some(1.0))?;
    let offset_sdr = values("hdrgm:OffsetSDR", Some(1.0 / 64.0))?;
    let offset_hdr = values("hdrgm:OffsetHDR", Some(1.0 / 64.0))?;
    let capacity_min = *values("hdrgm:HDRCapacityMin", Some(0.0))?.first()?;
    let base_is_hdr = xmp_text(xmp, "hdrgm:BaseRenditionIsHDR")
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
    let channel = |values: &[f32], channel: usize| {
        values
            .get(channel)
            .or(values.first())
            .copied()
            .unwrap_or(0.0)
    };
    let mut params = GainMapParams {
        min_stops: std::array::from_fn(|c| channel(&min, c)),
        max_stops: std::array::from_fn(|c| channel(&max, c)),
        gamma: std::array::from_fn(|c| channel(&gamma, c)),
        offset_base: std::array::from_fn(|c| channel(&offset_sdr, c)),
        offset_alternate: std::array::from_fn(|c| channel(&offset_hdr, c)),
        base_headroom: capacity_min,
        alternate_headroom: capacity_max,
    };
    if base_is_hdr {
        std::mem::swap(&mut params.base_headroom, &mut params.alternate_headroom);
        std::mem::swap(&mut params.offset_base, &mut params.offset_alternate);
    }
    valid(&params).then_some(params)
}

fn fill_channels(params: &mut GainMapParams, channels: usize) {
    for channel in channels..3 {
        params.min_stops[channel] = params.min_stops[0];
        params.max_stops[channel] = params.max_stops[0];
        params.gamma[channel] = params.gamma[0];
        params.offset_base[channel] = params.offset_base[0];
        params.offset_alternate[channel] = params.offset_alternate[0];
    }
}

fn valid(params: &GainMapParams) -> bool {
    let all = [
        &params.min_stops,
        &params.max_stops,
        &params.gamma,
        &params.offset_base,
        &params.offset_alternate,
    ];
    all.iter()
        .all(|values| values.iter().all(|value| value.is_finite()))
        && params.gamma.iter().all(|&gamma| gamma > 0.0)
        && (0..3).all(|channel| params.max_stops[channel] >= params.min_stops[channel])
        && params.base_headroom.is_finite()
        && params.alternate_headroom.is_finite()
}

/// The numbers of an XMP property, written as an attribute
/// (`name="1.5"`), an element (`<name>1.5</name>`) or a list of one value
/// per channel (`<name><rdf:Seq><rdf:li>1.5</rdf:li>...`). `None` if the
/// property isn't there; an empty list if it isn't a number.
fn xmp_values(xmp: &str, name: &str) -> Option<Vec<f32>> {
    let text = xmp_text(xmp, name)?;
    let numbers: Vec<f32> = if text.contains("<rdf:li") {
        text.split("<rdf:li")
            .skip(1)
            .filter_map(|item| item.split_once('>')?.1.split('<').next())
            .map(|value| value.trim().parse().unwrap_or(f32::NAN))
            .collect()
    } else {
        vec![text.trim().parse().unwrap_or(f32::NAN)]
    };
    Some(
        numbers
            .into_iter()
            .filter(|value| value.is_finite())
            .collect(),
    )
}

/// The raw text of an XMP property: the attribute's value or the element's
/// content.
fn xmp_text<'a>(xmp: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = xmp;
    while let Some(index) = rest.find(name) {
        let before = rest[..index].chars().next_back();
        let after = &rest[index + name.len()..];
        rest = after;
        match before {
            Some(character) if character.is_whitespace() => {
                if let Some(value) = after.trim_start().strip_prefix('=')
                    && let value = value.trim_start()
                    && let Some(quote) = value
                        .chars()
                        .next()
                        .filter(|quote| *quote == '"' || *quote == '\'')
                {
                    return value[1..].split(quote).next();
                }
            }
            Some('<') if after.starts_with(['>', ' ', '\n', '\r', '\t']) => {
                let content = after.split_once('>')?.1;
                return content.split(&format!("</{name}")).next();
            }
            _ => {}
        }
    }
    None
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes = self.data.get(self.at..self.at + N)?.try_into().ok()?;
        self.at += N;
        Some(bytes)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take()?))
    }
}

/// A TIFF structure, as in MPF segments.
struct Tiff<'a> {
    data: &'a [u8],
    big_endian: bool,
}

/// One entry of a TIFF directory. `value` holds the value itself for
/// values of up to four bytes, else the offset of it.
#[derive(Clone, Copy, Debug)]
struct TiffEntry {
    tag: u16,
    count: u32,
    value: u32,
}

impl<'a> Tiff<'a> {
    /// A TIFF structure starting at its `II*\0` or `MM\0*` header.
    fn new(data: &'a [u8]) -> Option<Self> {
        let big_endian = match data.get(..4)? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        Some(Self { data, big_endian })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let bytes = self.data.get(at..at + 2)?.try_into().ok()?;
        Some(if self.big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let bytes = self.data.get(at..at + 4)?.try_into().ok()?;
        Some(if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// The entries of the directory at `at`.
    fn entries(&self, at: usize) -> Option<impl Iterator<Item = TiffEntry> + '_> {
        let count = usize::from(self.u16(at)?).min(1000);
        Some((0..count).map_while(move |index| {
            let entry = at + 2 + 12 * index;
            let kind = self.u16(entry + 2)?;
            let value = if kind == 3 && self.u32(entry + 4)? == 1 {
                u32::from(self.u16(entry + 8)?)
            } else {
                self.u32(entry + 8)?
            };
            Some(TiffEntry {
                tag: self.u16(entry)?,
                count: self.u32(entry + 4)?,
                value,
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart_bytes() -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../test_assets/hdr-chart-ultrahdr.jpg"),
        )
        .expect("chart asset reads")
    }

    /// hdrshot writes both kinds of metadata; the ISO numbers win, and
    /// they agree with the XMP.
    #[test]
    fn chart_has_a_full_size_one_channel_map() {
        let map = read(&chart_bytes(), 1920, 1080)
            .expect("the map reads")
            .expect("the chart has a map");
        assert_eq!((map.width, map.height, map.channels), (1920, 1080, 1));
        assert_eq!(map.samples.len(), 1920 * 1080);
        assert_eq!(map.metadata, GainMapMetadata::Iso);
        let params = &map.params;
        assert!(
            (params.max_stops[0] - 5.600466).abs() < 1.0e-4,
            "{params:?}"
        );
        assert!(
            (params.min_stops[2] + 0.015775).abs() < 1.0e-4,
            "{params:?}"
        );
        assert!((params.alternate_headroom - 5.600466).abs() < 1.0e-4);
        assert_eq!(params.base_headroom, 0.0);
        assert_eq!(params.offset_base, [1.0 / 64.0; 3]);
        assert!(params.base_is_sdr());
    }

    #[test]
    fn hdrgm_xmp_matches_iso() {
        let bytes = chart_bytes();
        let base = Segments::read(&bytes, 0);
        let (offset, size) = base.candidates(bytes.len())[0];
        let map = Segments::read(&bytes[offset..offset + size], offset);
        let iso = parse_iso(map.iso.unwrap()).unwrap();
        let xmp = parse_hdrgm(map.xmp_text().unwrap()).unwrap();
        for channel in 0..3 {
            assert!((iso.max_stops[channel] - xmp.max_stops[channel]).abs() < 1.0e-4);
            assert!((iso.min_stops[channel] - xmp.min_stops[channel]).abs() < 1.0e-4);
        }
        assert!((iso.alternate_headroom - xmp.alternate_headroom).abs() < 1.0e-4);
    }

    /// Zonerama writes one value per channel, as lists.
    #[test]
    fn reads_per_channel_lists() {
        let xmp = r#"<rdf:Description hdrgm:Version="1.0">
            <hdrgm:BaseRenditionIsHDR>False</hdrgm:BaseRenditionIsHDR>
            <hdrgm:HDRCapacityMin>0.000000</hdrgm:HDRCapacityMin>
            <hdrgm:HDRCapacityMax>2.094078</hdrgm:HDRCapacityMax>
            <hdrgm:GainMapMax> <rdf:Seq> <rdf:li>4.231052</rdf:li> <rdf:li>4.263938</rdf:li> <rdf:li>4.286315</rdf:li> </rdf:Seq> </hdrgm:GainMapMax>
            <hdrgm:Gamma> <rdf:Seq> <rdf:li>0.187803</rdf:li> <rdf:li>0.187367</rdf:li> <rdf:li>0.184420</rdf:li> </rdf:Seq> </hdrgm:Gamma>"#;
        let params = parse_hdrgm(xmp).expect("parses");
        assert_eq!(params.max_stops, [4.231052, 4.263938, 4.286315]);
        assert_eq!(params.gamma, [0.187803, 0.187367, 0.184420]);
        assert_eq!(params.min_stops, [0.0; 3]);
        assert_eq!(params.offset_alternate, [1.0 / 64.0; 3]);
        assert_eq!(params.alternate_headroom, 2.094078);
        assert!(params.base_is_sdr());
    }

    #[test]
    fn hdr_base_swaps_the_renditions() {
        let xmp = r#"hdrgm:GainMapMax="2" hdrgm:HDRCapacityMax="2" hdrgm:OffsetSDR="0.01" hdrgm:BaseRenditionIsHDR="True""#;
        let params = parse_hdrgm(&format!(" {xmp}")).expect("parses");
        assert!(!params.base_is_sdr());
        assert_eq!(params.base_headroom, 2.0);
        assert_eq!(params.offset_alternate, [0.01; 3]);
    }

    /// Zonerama sometimes rewrites a file and drops its map, leaving the
    /// XMP that announces it.
    #[test]
    fn announced_but_missing_map_is_reported() {
        let mut bytes = chart_bytes();
        let base = Segments::read(&bytes, 0);
        let (offset, _) = base.candidates(bytes.len())[0];
        bytes.truncate(offset);
        let error = read(&bytes, 1920, 1080).expect_err("the map is missing");
        assert!(error.contains("announced"), "{error}");
    }

    #[test]
    fn plain_jpeg_has_no_map() {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../test_assets/Shoes-sRGB.jpg"),
        )
        .unwrap();
        assert!(read(&bytes, 1, 1).unwrap().is_none());
    }

    /// iPhones write Apple's own maps, which Theia leaves out; their XMP
    /// must not read as a promise of one it can show.
    #[test]
    fn only_maps_theia_reads_are_announced() {
        assert!(announces_map(r#"hdrgm:Version="1.0""#));
        assert!(announces_map(
            r#"<Container:Item Item:Semantic="GainMap" Item:Mime="image/jpeg"/>"#
        ));
        assert!(!announces_map(
            r#"xmlns:HDRGainMap="http://ns.apple.com/HDRGainMap/1.0/" HDRGainMap:HDRGainMapVersion="65536""#
        ));
    }

    /// A map larger than its image is malformed, and could be larger than
    /// the GPU's textures too.
    #[test]
    fn map_larger_than_the_image_is_refused() {
        let error = read(&chart_bytes(), 960, 540).expect_err("the map is too large");
        assert!(error.contains("larger than the image"), "{error}");
    }

    #[test]
    fn map_is_interpolated_between_its_pixels() {
        let map = GainMap {
            width: 2,
            height: 1,
            channels: 1,
            samples: vec![0, 255],
            params: parse_hdrgm(r#" hdrgm:GainMapMax="1" hdrgm:HDRCapacityMax="1""#).unwrap(),
            metadata: GainMapMetadata::UltraHdrXmp,
        };
        // Four image pixels over a 2-pixel map: the ends take the map's
        // pixels, the middle blends them.
        let values: Vec<f32> = (0..4).map(|x| map.sample(x, 0, 4, 1)[0]).collect();
        assert_eq!(values, [0.0, 0.25, 0.75, 1.0]);
        assert_eq!(map.sample(1, 0, 4, 1), [0.25; 3]);
    }
}
