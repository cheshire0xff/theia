//! AVIF decoding: the item structure of the file ([`isobmff`]), each AV1
//! image decoded with `rav1d` ([`av1`]), then YUV to RGB at the image's own
//! depth, with its color description kept rather than applied.
//!
//! Adapted from `input/avif.rs` and the orientation code of `input/mod.rs`
//! in hdrshot-core 2.5.0 (https://github.com/snaketech-tu/hdrshot), licensed
//! under the Apache License, Version 2.0; see LICENSE-APACHE in this
//! directory. Changed for Theia: samples stay normalized integers instead of
//! becoming linear scRGB, the color description, light levels and mastering
//! display are returned as metadata, gain maps are not read, and errors use
//! Theia's error type.

mod av1;
mod isobmff;

use std::path::Path;

use rayon::prelude::*;

use theia_core::color::{Chromaticity, ColorDescription, Primaries, Transfer};

use self::av1::Planes;
use self::isobmff::Meta;
use super::{
    CicpMetadata, ContentLightLevel, DecodedImage, EngineError, MasteringDisplay, Samples,
    SourceFormat, SourceInfo, color_from_cicp, color_from_icc,
};

type Result<T> = std::result::Result<T, EngineError>;

fn malformed() -> EngineError {
    EngineError::Decode("unreadable AVIF boxes".into())
}

/// An item's `colr` boxes.
#[derive(Debug, Clone, Default)]
struct Colr {
    nclx: Option<CicpMetadata>,
    icc: Option<Vec<u8>>,
}

/// What a decoded item is for, which decides its channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    /// RGB; a monochrome picture is gray.
    Rgb,
    /// An alpha plane: the luma alone.
    Alpha,
}

/// A decoded item, upright: RGB or one channel, each value scaled so that
/// 65535 is the maximum.
struct Decoded {
    width: u32,
    height: u32,
    samples: Vec<u16>,
    colr: Colr,
    /// The code points in effect: the `nclx` box, or else the AV1 sequence
    /// header's.
    cicp: CicpMetadata,
    bit_depth: u8,
    chroma: &'static str,
}

pub fn load_avif_from_path(path: &Path) -> Result<DecodedImage> {
    let bytes = std::fs::read(path)?;
    decode(path, &bytes)
}

fn decode(path: &Path, bytes: &[u8]) -> Result<DecodedImage> {
    let meta = Meta::parse(bytes).ok_or_else(malformed)?;
    let base = decode_item(&meta, bytes, meta.primary, Want::Rgb)?;
    let alpha = match meta.alpha(bytes) {
        Some(id) => {
            let alpha = decode_item(&meta, bytes, id, Want::Alpha)?;
            if (alpha.width, alpha.height) != (base.width, base.height) {
                return Err(EngineError::Decode(
                    "the AVIF's alpha plane doesn't match its size".into(),
                ));
            }
            Some(alpha.samples)
        }
        None => None,
    };
    // Premultiplied colors are marked by a `prem` reference to the alpha.
    let premultiplied = alpha.is_some() && meta.references(b"prem", meta.primary).is_some();
    let rgba: Vec<u16> = base
        .samples
        .as_chunks::<3>()
        .0
        .par_iter()
        .enumerate()
        .map(|(index, rgb)| {
            let a = alpha.as_ref().map_or(u16::MAX, |alpha| alpha[index]);
            let [r, g, b] = if premultiplied && a > 0 {
                rgb.map(|channel| {
                    ((u32::from(channel) * 65535 + u32::from(a) / 2) / u32::from(a)).min(65535)
                        as u16
                })
            } else {
                *rgb
            };
            [r, g, b, a]
        })
        .collect::<Vec<[u16; 4]>>()
        .into_flattened();
    let samples = if base.bit_depth <= 8 {
        // Values are multiples of 257 apart from conversion rounding.
        Samples::U8(
            rgba.par_iter()
                .map(|&value| ((u32::from(value) + 128) / 257) as u8)
                .collect(),
        )
    } else {
        Samples::U16(rgba)
    };

    let cicp = base.cicp;
    let (color, color_evidence) = describe_color(&base.colr, cicp);
    let mut content_light_level = None;
    let mut mastering_display = None;
    for (kind, body) in meta.properties_of(bytes, meta.primary) {
        match &kind {
            b"clli" => content_light_level = parse_clli(body),
            b"mdcv" => mastering_display = parse_mdcv(body),
            _ => {}
        }
    }

    Ok(DecodedImage {
        path: path.to_owned(),
        width: base.width,
        height: base.height,
        samples,
        color,
        gain_map: None,
        source: SourceInfo {
            has_alpha: alpha.is_some(),
            chroma: Some(base.chroma),
            cicp: Some(cicp),
            icc_profile: base.colr.icc,
            content_light_level,
            mastering_display,
            color_evidence,
            ..SourceInfo::new(SourceFormat::Avif, base.bit_depth)
        },
    })
}

/// An ICC profile describes the color when it has usable primaries, and
/// the code points then only give the YUV matrix. PQ and HLG code points
/// win over a profile, which can't express those curves.
fn describe_color(colr: &Colr, cicp: CicpMetadata) -> (ColorDescription, String) {
    let source = if colr.nclx.is_some() {
        "AVIF"
    } else {
        "AV1 sequence header"
    };
    let hdr = matches!(
        Transfer::from_cicp(cicp.transfer_characteristics),
        Some(Transfer::Pq | Transfer::Hlg)
    );
    colr.icc
        .as_deref()
        .filter(|_| !hdr)
        .map(color_from_icc)
        .filter(|(color, _)| color.primaries.is_some())
        .unwrap_or_else(|| color_from_cicp(cicp, source))
}

/// `clli`: the brightest pixel and frame average, whole nits.
fn parse_clli(body: &[u8]) -> Option<ContentLightLevel> {
    let value = |at: usize| {
        Some(f32::from(u16::from_be_bytes(
            body.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    Some(ContentLightLevel {
        max_cll_nits: value(0)?,
        max_fall_nits: value(2)?,
    })
}

/// `mdcv`: display primaries in green, blue, red order and the white point,
/// in units of 0.00002, then luminance in units of 0.0001 nits.
fn parse_mdcv(body: &[u8]) -> Option<MasteringDisplay> {
    let u16_at = |at: usize| Some(u16::from_be_bytes(body.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_be_bytes(body.get(at..at + 4)?.try_into().ok()?));
    let point = |at: usize| {
        Some(Chromaticity {
            x: f64::from(u16_at(at)?) * 0.00002,
            y: f64::from(u16_at(at + 2)?) * 0.00002,
        })
    };
    Some(MasteringDisplay {
        primaries: Primaries::new(point(8)?, point(0)?, point(4)?, point(12)?),
        max_nits: u32_at(16)? as f32 / 10_000.0,
        min_nits: u32_at(20)? as f32 / 10_000.0,
    })
}

/// Decodes item `id`, an `av01` image or a `grid` of them, in the channels
/// `want` asks for.
fn decode_item(meta: &Meta, file: &[u8], id: u32, want: Want) -> Result<Decoded> {
    let mut colr = Colr::default();
    let mut transforms = Vec::new();
    for (kind, body) in meta.properties_of(file, id) {
        match &kind {
            b"colr" if body.starts_with(b"nclx") && body.len() >= 11 => {
                let code = |at: usize| u8::try_from(u16::from_be_bytes([body[at], body[at + 1]]));
                if let (Ok(p), Ok(t), Ok(m)) = (code(4), code(6), code(8)) {
                    colr.nclx = Some(CicpMetadata {
                        color_primaries: p,
                        transfer_characteristics: t,
                        matrix_coefficients: m,
                        full_range: body[10] & 0x80 != 0,
                    });
                }
            }
            b"colr" if body.starts_with(b"prof") || body.starts_with(b"rICC") => {
                colr.icc = Some(body[4..].to_vec());
            }
            b"irot" if !body.is_empty() => {
                // Quarter turns anticlockwise.
                let turns = 4 - (body[0] & 3);
                transforms.push(Orientation {
                    turns: turns % 4,
                    mirror: false,
                });
            }
            b"imir" if !body.is_empty() => {
                // Axis 1 swaps left and right. Axis 0 swaps top and bottom
                // (ISO/IEC 23008-12:2022), which is that mirror turned twice.
                transforms.push(Orientation {
                    turns: if body[0] & 1 == 0 { 2 } else { 0 },
                    mirror: true,
                });
            }
            _ => {}
        }
    }

    let channels = match want {
        Want::Rgb => 3,
        Want::Alpha => 1,
    };
    let (width, height, samples, bit_depth, chroma, cicp) =
        match &meta.item_type(id).ok_or_else(malformed)? {
            b"av01" => {
                let planes = decode_av01(meta, file, id)?;
                let cicp = colr.nclx.unwrap_or(planes.color);
                let samples = convert(&planes, cicp, want)?;
                (
                    planes.width as u32,
                    planes.height as u32,
                    samples,
                    planes.bit_depth as u8,
                    chroma_label(planes.subsampling),
                    cicp,
                )
            }
            b"grid" => {
                let tiles = meta.references(b"dimg", id).ok_or_else(malformed)?;
                let grid = meta.item_data(file, id).ok_or_else(malformed)?;
                // Version, flags, rows - 1, columns - 1, then the output size
                // in 16 or 32 bits.
                let (rows, columns) = (
                    usize::from(*grid.get(2).ok_or_else(malformed)?) + 1,
                    usize::from(*grid.get(3).ok_or_else(malformed)?) + 1,
                );
                let wide = grid[1] & 1 != 0;
                let field = |index: usize| -> Option<u32> {
                    if wide {
                        Some(u32::from_be_bytes(
                            grid.get(4 + 4 * index..8 + 4 * index)?.try_into().ok()?,
                        ))
                    } else {
                        Some(u32::from(u16::from_be_bytes(
                            grid.get(4 + 2 * index..6 + 2 * index)?.try_into().ok()?,
                        )))
                    }
                };
                let (w, h) = (
                    field(0).ok_or_else(malformed)? as usize,
                    field(1).ok_or_else(malformed)? as usize,
                );
                if tiles.len() != rows * columns || w == 0 || h == 0 || w * h > 1 << 28 {
                    return Err(malformed());
                }
                let decoded: Vec<Planes> = tiles
                    .par_iter()
                    .map(|&tile| decode_av01(meta, file, tile))
                    .collect::<Result<_>>()?;
                let (tile_w, tile_h) = (decoded[0].width, decoded[0].height);
                let cicp = colr.nclx.unwrap_or(decoded[0].color);
                let converted: Vec<Vec<u16>> = decoded
                    .par_iter()
                    .map(|planes| convert(planes, cicp, want))
                    .collect::<Result<_>>()?;
                let mut out = vec![0u16; w * h * channels];
                for (index, (planes, samples)) in decoded.iter().zip(&converted).enumerate() {
                    if (planes.width, planes.height) != (tile_w, tile_h) {
                        return Err(malformed());
                    }
                    let (x0, y0) = ((index % columns) * tile_w, (index / columns) * tile_h);
                    for y in 0..planes.height.min(h.saturating_sub(y0)) {
                        let n = planes.width.min(w.saturating_sub(x0)) * channels;
                        let from = y * planes.width * channels;
                        let to = ((y0 + y) * w + x0) * channels;
                        out[to..to + n].copy_from_slice(&samples[from..from + n]);
                    }
                }
                (
                    w as u32,
                    h as u32,
                    out,
                    decoded[0].bit_depth as u8,
                    chroma_label(decoded[0].subsampling),
                    cicp,
                )
            }
            other => {
                return Err(EngineError::Unsupported(format!(
                    "AVIF item type {}",
                    String::from_utf8_lossy(other)
                )));
            }
        };

    let (mut width, mut height, mut samples) = (width, height, samples);
    for transform in transforms {
        (samples, width, height) = if channels == 1 {
            transform.apply(samples, width, height)
        } else {
            let pixels: Vec<[u16; 3]> = samples.as_chunks::<3>().0.to_vec();
            let (pixels, w, h) = transform.apply(pixels, width, height);
            (pixels.into_flattened(), w, h)
        };
    }
    Ok(Decoded {
        width,
        height,
        samples,
        colr,
        cicp,
        bit_depth,
        chroma,
    })
}

fn chroma_label(subsampling: Option<(u32, u32)>) -> &'static str {
    match subsampling {
        None => "monochrome",
        Some((0, 0)) => "4:4:4",
        Some((1, 0)) => "4:2:2",
        Some((1, 1)) => "4:2:0",
        Some(_) => "other",
    }
}

/// Decodes one `av01` item.
fn decode_av01(meta: &Meta, file: &[u8], id: u32) -> Result<Planes> {
    let mut obus = Vec::new();
    // The configuration box's OBUs (the sequence header) come first.
    if let Some((_, av1c)) = meta
        .properties_of(file, id)
        .find(|(kind, _)| kind == b"av1C")
    {
        obus.extend_from_slice(av1c.get(4..).unwrap_or(&[]));
    }
    obus.extend(meta.item_data(file, id).ok_or_else(malformed)?);
    av1::decode(&obus)
}

/// Scale a value from 0 to 1 to the full 16-bit range.
fn quantize(value: f32) -> u16 {
    (value.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

/// Converts YUV planes to RGB by the matrix coefficients of `cicp` (ITU-T
/// H.273), or to one channel as `want` asks. Chroma is interpolated from
/// centered samples.
fn convert(p: &Planes, cicp: CicpMetadata, want: Want) -> Result<Vec<u16>> {
    let max = ((1u32 << p.bit_depth) - 1) as f32;
    let step = (max + 1.0) / 256.0;
    let (y_black, y_scale, c_scale) = if cicp.full_range {
        (0.0, max, max)
    } else {
        (16.0 * step, 219.0 * step, 224.0 * step)
    };
    let half = (max + 1.0) / 2.0;
    let luma = |v: f32| (v - y_black) / y_scale;
    let gray = || -> Vec<u16> {
        p.y.par_iter()
            .map(|&v| quantize(luma(f32::from(v))))
            .collect()
    };
    let Some((sx, sy)) = p.subsampling.filter(|_| want != Want::Alpha) else {
        return Ok(if want == Want::Rgb {
            gray().into_iter().flat_map(|v| [v; 3]).collect()
        } else {
            gray()
        });
    };
    // Red and blue weights of the luma (H.273); identity is GBR.
    let weights = match cicp.matrix_coefficients {
        0 => None,
        1 => Some((0.2126, 0.0722)),
        // Unspecified is taken as BT.601, as libavif does.
        2 | 5 | 6 => Some((0.299, 0.114)),
        4 => Some((0.30, 0.11)),
        7 => Some((0.212, 0.087)),
        // Constant luminance (10) is decoded as non-constant.
        9 | 10 => Some((0.2627, 0.0593)),
        // Derived from the primaries.
        12 => {
            let [red, _, blue] = Primaries::from_cicp(cicp.color_primaries)
                .ok_or_else(|| {
                    EngineError::Unsupported(format!(
                        "AVIF matrix coefficients 12 with color primaries {}",
                        cicp.color_primaries
                    ))
                })?
                .luminance_weights();
            Some((red as f32, blue as f32))
        }
        other => {
            return Err(EngineError::Unsupported(format!(
                "AVIF matrix coefficients {other}"
            )));
        }
    };
    let (cw, ch) = (p.chroma_width(), p.chroma_height());
    let chroma = |plane: &[u16], x: usize, y: usize| -> f32 {
        let fx = ((x as f32 + 0.5) / (1 << sx) as f32 - 0.5).clamp(0.0, (cw - 1) as f32);
        let fy = ((y as f32 + 0.5) / (1 << sy) as f32 - 0.5).clamp(0.0, (ch - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(cw - 1), (y0 + 1).min(ch - 1));
        let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
        let at = |x: usize, y: usize| f32::from(plane[y * cw + x]);
        let top = at(x0, y0) * (1.0 - ax) + at(x1, y0) * ax;
        let bottom = at(x0, y1) * (1.0 - ax) + at(x1, y1) * ax;
        top * (1.0 - ay) + bottom * ay
    };
    Ok((0..p.width * p.height)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % p.width, i / p.width);
            let yv = luma(f32::from(p.y[i]));
            let cb = chroma(&p.u, x, y);
            let cr = chroma(&p.v, x, y);
            let rgb = match weights {
                // All three planes hold color directly, in luma's range.
                None => [luma(cr), yv, luma(cb)],
                Some((kr, kb)) => {
                    let (u, v) = ((cb - half) / c_scale, (cr - half) / c_scale);
                    let kg = 1.0 - kr - kb;
                    let r = yv + 2.0 * (1.0 - kr) * v;
                    let b = yv + 2.0 * (1.0 - kb) * u;
                    let g = (yv - kr * r - kb * b) / kg;
                    [r, g, b]
                }
            };
            rgb.map(quantize)
        })
        .collect::<Vec<[u16; 3]>>()
        .into_flattened())
}

/// How to turn a stored picture to show it upright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Orientation {
    /// Quarter turns clockwise, after mirroring.
    turns: u8,
    mirror: bool,
}

impl Orientation {
    /// Turns a `width` by `height` picture upright.
    fn apply<T: Copy + Send + Sync>(
        self,
        pixels: Vec<T>,
        width: u32,
        height: u32,
    ) -> (Vec<T>, u32, u32) {
        if self.turns == 0 && !self.mirror {
            return (pixels, width, height);
        }
        let (w, h) = (width as usize, height as usize);
        let (out_w, out_h) = if self.turns % 2 == 1 { (h, w) } else { (w, h) };
        let out = (0..out_w * out_h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % out_w, i / out_w);
                // Undo the turn, then the mirror.
                let (sx, sy) = match self.turns {
                    1 => (y, h - 1 - x),
                    2 => (w - 1 - x, h - 1 - y),
                    3 => (w - 1 - y, x),
                    _ => (x, y),
                };
                let sx = if self.mirror { w - 1 - sx } else { sx };
                pixels[sy * w + sx]
            })
            .collect();
        (out, out_w as u32, out_h as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdcv_orders_primaries_green_blue_red() {
        // Rec.2020 primaries and D65, 1000 and 0.0001 nits.
        let mut body = Vec::new();
        for (x, y) in [
            (0.170, 0.797),
            (0.131, 0.046),
            (0.708, 0.292),
            (0.3127, 0.3290),
        ] {
            body.extend_from_slice(&((x / 0.00002_f64).round() as u16).to_be_bytes());
            body.extend_from_slice(&((y / 0.00002_f64).round() as u16).to_be_bytes());
        }
        body.extend_from_slice(&10_000_000u32.to_be_bytes());
        body.extend_from_slice(&1u32.to_be_bytes());
        let display = parse_mdcv(&body).expect("valid mdcv");
        assert_eq!(display.primaries.name(), Some("Rec.2020"));
        assert_eq!(display.max_nits, 1000.0);
        assert_eq!(display.min_nits, 0.0001);
    }

    /// One 4:4:4 pixel per sample triple, at 10 bits.
    fn planes(samples: &[(u16, u16, u16)]) -> Planes {
        Planes {
            width: samples.len(),
            height: 1,
            bit_depth: 10,
            subsampling: Some((0, 0)),
            y: samples.iter().map(|sample| sample.0).collect(),
            u: samples.iter().map(|sample| sample.1).collect(),
            v: samples.iter().map(|sample| sample.2).collect(),
            color: CicpMetadata::UNSPECIFIED,
        }
    }

    #[test]
    fn unsupported_matrix_coefficients_are_an_error() {
        let cicp = CicpMetadata {
            matrix_coefficients: 8,
            ..CicpMetadata::UNSPECIFIED
        };
        let result = convert(&planes(&[(512, 512, 512)]), cicp, Want::Rgb);
        assert!(matches!(result, Err(EngineError::Unsupported(_))));
    }

    #[test]
    fn limited_range_identity_spans_full_range() {
        // Identity holds G, B, R; 64 and 940 are 10-bit limited black and
        // white.
        let cicp = CicpMetadata {
            matrix_coefficients: 0,
            ..CicpMetadata::UNSPECIFIED
        };
        let rgb = convert(&planes(&[(940, 64, 940), (64, 940, 64)]), cicp, Want::Rgb)
            .expect("identity converts");
        assert_eq!(rgb, [65535, 65535, 0, 0, 0, 65535]);
    }

    #[test]
    fn hdr_code_points_win_over_an_icc_profile() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets/P3-sRGB-color-ring.png");
        let file = std::io::BufReader::new(std::fs::File::open(path).expect("asset opens"));
        let reader = png::Decoder::new(file).read_info().expect("PNG header");
        let icc = reader.info().icc_profile.as_deref().map(<[u8]>::to_vec);
        assert!(icc.is_some());
        let pq = CicpMetadata {
            color_primaries: 9,
            transfer_characteristics: 16,
            matrix_coefficients: 9,
            full_range: true,
        };
        let colr = Colr {
            nclx: Some(pq),
            icc,
        };
        let (color, _) = describe_color(&colr, pq);
        assert_eq!(color.transfer, Transfer::Pq);
        assert_eq!(color.primaries, Some(Primaries::REC2020));

        // An SDR file's profile still describes it.
        let srgb = CicpMetadata {
            transfer_characteristics: 13,
            ..pq
        };
        let (color, evidence) = describe_color(
            &Colr {
                nclx: Some(srgb),
                ..colr
            },
            srgb,
        );
        assert_eq!(color.primaries.and_then(|p| p.name()), Some("Display P3"));
        assert_eq!(evidence, "ICC profile");
    }

    #[test]
    fn quarter_turn_swaps_dimensions() {
        let pixels = vec![1, 2, 3, 4, 5, 6];
        let turn = Orientation {
            turns: 1,
            mirror: false,
        };
        // 3 wide, 2 high, turned clockwise.
        assert_eq!(turn.apply(pixels, 3, 2), (vec![4, 1, 5, 2, 6, 3], 2, 3));
    }
}
