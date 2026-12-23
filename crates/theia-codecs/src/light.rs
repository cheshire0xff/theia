//! Reading a whole image as linear light, fast: the per-channel part of the
//! transfer is worked out once for every value a sample can store.

use half::f16;
use rayon::prelude::*;
use theia_core::color::ColorDescription;

use crate::decoder::{DecodedImage, Samples};

pub(crate) struct LightReader<'a> {
    image: &'a DecodedImage,
    color: &'a ColorDescription,
    luminance_weights: [f32; 3],
    /// The transfer's per-channel part for every stored value.
    tables: [Vec<f32>; 3],
}

impl<'a> LightReader<'a> {
    /// Reads `image` as `color` describes it.
    pub(crate) fn new(image: &'a DecodedImage, color: &'a ColorDescription) -> Self {
        let tables = |size: usize, value_of: fn(usize) -> f32| {
            [0, 1, 2].map(|channel| {
                (0..size)
                    .into_par_iter()
                    .map(|code| color.transfer.decode_channel(channel, value_of(code)))
                    .collect()
            })
        };
        Self {
            image,
            color,
            luminance_weights: color.luminance_weights(),
            tables: match &image.samples {
                Samples::U8(_) => tables(256, |code| f32::from(code as u8) / 255.0),
                Samples::U16(_) => tables(65536, |code| f32::from(code as u16) / 65535.0),
                Samples::F16(_) => tables(65536, |bits| f16::from_bits(bits as u16).to_f32()),
            },
        }
    }

    /// The linear light of a pixel in the image's own primaries, in the
    /// units of `Transfer::decode`, and its alpha. A gain-map image shows
    /// its HDR rendition in full. The light isn't finite where a float
    /// image's samples aren't.
    pub(crate) fn read(&self, x: u32, y: u32) -> ([f32; 3], f32) {
        let at = (y as usize * self.image.width as usize + x as usize) * 4;
        let (codes, alpha) = match &self.image.samples {
            Samples::U8(values) => (
                [0, 1, 2].map(|channel| usize::from(values[at + channel])),
                f32::from(values[at + 3]) / 255.0,
            ),
            Samples::U16(values) => (
                [0, 1, 2].map(|channel| usize::from(values[at + channel])),
                f32::from(values[at + 3]) / 65535.0,
            ),
            Samples::F16(values) => (
                [0, 1, 2].map(|channel| usize::from(values[at + channel].to_bits())),
                values[at + 3].to_f32().clamp(0.0, 1.0),
            ),
        };
        let separate = [0, 1, 2].map(|channel| self.tables[channel][codes[channel]]);
        let transfer = &self.color.transfer;
        let base = if transfer.is_separable() {
            separate
        } else {
            transfer.combine(separate, self.luminance_weights)
        };
        let light = match self.image.hdr_pixel_gain(x, y) {
            Some(gain) => gain.apply(base),
            None => base,
        };
        (light, if alpha.is_finite() { alpha } else { 1.0 })
    }
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
