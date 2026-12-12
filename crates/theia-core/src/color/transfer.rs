use std::fmt::{Display, Formatter};
use std::sync::Arc;

use super::viewing::SCRGB_WHITE_NITS;

/// Whether a transfer's linear values are nits or a fraction of SDR white.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Luminance {
    /// Values are absolute light: 1.0 means 80 nits (linear scRGB units).
    Absolute,
    /// Values are relative: 1.0 means SDR white, which the viewer chooses.
    Relative,
}

/// How encoded sample values map to linear light. One model for every format,
/// so each use site handles all transfers the same way.
#[derive(Clone, Debug, PartialEq)]
pub enum Transfer {
    /// The IEC 61966-2-1 sRGB curve.
    Srgb,
    /// A pure power law, such as 2.2 or Adobe RGB's 563/256.
    Gamma(f32),
    /// The BT.709 and BT.2020 camera curve, inverted. ICC profiles for those
    /// spaces use the same curve.
    Bt709,
    /// Linear light where 1.0 is SDR white.
    Linear,
    /// Linear scRGB, Windows' HDR format: 1.0 is 80 nits.
    LinearScrgb,
    /// SMPTE ST 2084, 0 to 10,000 nits.
    Pq,
    /// BT.2100 hybrid log-gamma. Its reference white (75% signal) lands on
    /// SDR white.
    Hlg,
    /// Per-channel tone curves read from an ICC profile.
    Icc(Arc<IccTransferLut>),
    /// Nothing says how the file is encoded. Displayed as sRGB.
    Unknown,
}

impl Transfer {
    pub const ADOBE_RGB_GAMMA: f32 = 563.0 / 256.0;

    /// The transfer for an ITU-T H.273 `TransferCharacteristics` code, as
    /// used by CICP in AVIF and PNG. `None` for unspecified or unsupported
    /// codes.
    pub const fn from_cicp(code: u8) -> Option<Self> {
        match code {
            1 | 6 | 14 | 15 => Some(Self::Bt709),
            4 => Some(Self::Gamma(2.2)),
            5 => Some(Self::Gamma(2.8)),
            8 => Some(Self::Linear),
            13 => Some(Self::Srgb),
            16 => Some(Self::Pq),
            18 => Some(Self::Hlg),
            _ => None,
        }
    }

    pub const fn luminance(&self) -> Luminance {
        match self {
            Self::Pq | Self::LinearScrgb => Luminance::Absolute,
            _ => Luminance::Relative,
        }
    }

    /// Whether the transfer holds light above SDR white: PQ, HLG and linear
    /// floats. The SDR transfers end at SDR white, so an SDR display shows
    /// their images as they are.
    pub const fn is_hdr(&self) -> bool {
        matches!(
            self,
            Self::Pq | Self::Hlg | Self::Linear | Self::LinearScrgb
        )
    }

    /// Decode encoded RGB to linear light in the source primaries. Absolute
    /// transfers return linear scRGB units (1.0 is 80 nits); relative ones
    /// return 1.0 for SDR white. `luminance_weights` are the source
    /// primaries' contributions to luminance; only HLG uses them.
    pub fn decode(&self, encoded: [f32; 3], luminance_weights: [f32; 3]) -> [f32; 3] {
        let separate = [0, 1, 2].map(|channel| self.decode_channel(channel, encoded[channel]));
        self.combine(separate, luminance_weights)
    }

    /// The first part of [`Self::decode`]: what each channel's value
    /// becomes on its own, so it can be tabulated. Channel 0 is red.
    pub fn decode_channel(&self, channel: usize, encoded: f32) -> f32 {
        match self {
            Self::Srgb | Self::Unknown => srgb_eotf(encoded),
            Self::Gamma(gamma) => encoded.clamp(0.0, 1.0).powf(*gamma),
            Self::Bt709 => bt709_inverse_oetf(encoded),
            Self::Linear | Self::LinearScrgb => encoded,
            Self::Pq => pq_eotf(encoded) * PQ_SCRGB_SCALE,
            Self::Hlg => hlg_inverse_oetf(encoded),
            Self::Icc(curves) => curves.linearize_channel(channel, encoded),
        }
    }

    /// The second part of [`Self::decode`], on the result of
    /// [`Self::decode_channel`]: HLG's system gamma, which depends on all
    /// three channels. Other transfers are done after the first part.
    pub fn combine(&self, separate: [f32; 3], luminance_weights: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Hlg => hlg_to_relative(separate, luminance_weights),
            _ => separate,
        }
    }

    /// Whether [`Self::combine`] changes anything.
    pub const fn is_separable(&self) -> bool {
        !matches!(self, Self::Hlg)
    }
}

impl Display for Transfer {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Srgb => write!(formatter, "sRGB"),
            Self::Gamma(gamma) => write!(formatter, "gamma {gamma:.2}"),
            Self::Bt709 => write!(formatter, "BT.709 curve"),
            Self::Linear => write!(formatter, "linear"),
            Self::LinearScrgb => write!(formatter, "linear scRGB"),
            Self::Pq => write!(formatter, "PQ"),
            Self::Hlg => write!(formatter, "HLG"),
            Self::Icc(_) => write!(formatter, "ICC tone curves"),
            Self::Unknown => write!(formatter, "unknown"),
        }
    }
}

/// PQ decodes to a fraction of 10,000 nits; scRGB's 1.0 is 80 nits.
pub const PQ_SCRGB_SCALE: f32 = 10_000.0 / SCRGB_WHITE_NITS;

/// BT.2100's HLG system gamma for a 1000-nit display.
pub const HLG_SYSTEM_GAMMA: f32 = 1.2;

pub fn srgb_eotf(encoded: f32) -> f32 {
    let encoded = encoded.clamp(0.0, 1.0);
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

pub fn bt709_inverse_oetf(encoded: f32) -> f32 {
    const ALPHA: f32 = 1.099_296_8;
    const BETA: f32 = 0.018_053_97;
    let encoded = encoded.clamp(0.0, 1.0);
    if encoded < BETA * 4.5 {
        encoded / 4.5
    } else {
        ((encoded + (ALPHA - 1.0)) / ALPHA).powf(1.0 / 0.45)
    }
}

/// SMPTE ST 2084: a code value to a fraction of 10,000 nits.
pub fn pq_eotf(encoded: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 32.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 128.0;
    const C3: f32 = 2392.0 / 128.0;

    let powered = encoded.clamp(0.0, 1.0).powf(1.0 / M2);
    ((powered - C1).max(0.0) / (C2 - C3 * powered)).powf(1.0 / M1)
}

/// SMPTE ST 2084's inverse: a fraction of 10,000 nits to a code value, for
/// storing light as PQ, such as the library's thumbnails.
pub fn pq_inverse_eotf(light: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 32.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 128.0;
    const C3: f32 = 2392.0 / 128.0;

    let powered = light.clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * powered) / (1.0 + C3 * powered)).powf(M2)
}

/// The HLG signal to scene light, 0 to 1.
pub fn hlg_inverse_oetf(encoded: f32) -> f32 {
    const A: f32 = 0.178_832_77;
    const B: f32 = 0.284_668_92;
    const C: f32 = 0.559_910_7;

    let encoded = encoded.clamp(0.0, 1.0);
    if encoded <= 0.5 {
        encoded * encoded / 3.0
    } else {
        (((encoded - C) / A).exp() + B) / 12.0
    }
}

/// Apply the BT.2100 HLG system gamma to scene light, then divide by the
/// display light of HLG reference white so that it becomes 1.0. On a
/// 1000-nit display with SDR white at 203 nits this matches BT.2100 exactly.
fn hlg_to_relative(scene: [f32; 3], luminance_weights: [f32; 3]) -> [f32; 3] {
    let luminance = scene[0] * luminance_weights[0]
        + scene[1] * luminance_weights[1]
        + scene[2] * luminance_weights[2];
    if luminance <= 0.0 {
        return [0.0; 3];
    }
    let gain = luminance.powf(HLG_SYSTEM_GAMMA - 1.0);
    let reference_white = hlg_inverse_oetf(0.75).powf(HLG_SYSTEM_GAMMA);
    scene.map(|channel| channel * gain / reference_white)
}

pub const ICC_TRANSFER_LUT_SIZE: usize = 4096;

/// ICC tone curves sampled into one lookup table per channel. Entry `i`
/// holds the linear value for the encoded value `i / (size - 1)`.
#[derive(Clone, Debug, PartialEq)]
pub struct IccTransferLut {
    red: Vec<f32>,
    green: Vec<f32>,
    blue: Vec<f32>,
}

impl IccTransferLut {
    pub fn from_channels(red: Vec<f32>, green: Vec<f32>, blue: Vec<f32>) -> Option<Self> {
        if red.len() != ICC_TRANSFER_LUT_SIZE
            || green.len() != ICC_TRANSFER_LUT_SIZE
            || blue.len() != ICC_TRANSFER_LUT_SIZE
            || red
                .iter()
                .chain(&green)
                .chain(&blue)
                .any(|value| !value.is_finite())
        {
            return None;
        }
        Some(Self { red, green, blue })
    }

    pub fn linearize_rgb(&self, encoded: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|channel| self.linearize_channel(channel, encoded[channel]))
    }

    /// One channel's curve; 0 is red.
    pub fn linearize_channel(&self, channel: usize, encoded: f32) -> f32 {
        let samples = match channel {
            0 => &self.red,
            1 => &self.green,
            _ => &self.blue,
        };
        Self::sample_channel(samples, encoded)
    }

    /// RGBA texels for a one-row GPU lookup texture.
    pub fn texture_samples(&self) -> Vec<f32> {
        let mut samples = Vec::with_capacity(ICC_TRANSFER_LUT_SIZE * 4);
        for index in 0..ICC_TRANSFER_LUT_SIZE {
            samples.extend_from_slice(&[self.red[index], self.green[index], self.blue[index], 1.0]);
        }
        samples
    }

    fn sample_channel(samples: &[f32], encoded: f32) -> f32 {
        let encoded = if encoded.is_finite() {
            encoded.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let position = encoded * (samples.len() - 1) as f32;
        let lower = position.floor() as usize;
        let upper = (lower + 1).min(samples.len() - 1);
        let fraction = position - lower as f32;
        samples[lower] + (samples[upper] - samples[lower]) * fraction
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REC2020_WEIGHTS: [f32; 3] = [0.2627, 0.6780, 0.0593];

    #[test]
    fn relative_curves_map_black_and_white() {
        for transfer in [
            Transfer::Srgb,
            Transfer::Gamma(Transfer::ADOBE_RGB_GAMMA),
            Transfer::Bt709,
            Transfer::Unknown,
        ] {
            assert_eq!(transfer.decode([0.0; 3], REC2020_WEIGHTS), [0.0; 3]);
            let white = transfer.decode([1.0; 3], REC2020_WEIGHTS);
            assert!(white.iter().all(|value| (value - 1.0).abs() < 1.0e-6));
            assert_eq!(transfer.luminance(), Luminance::Relative);
        }
    }

    #[test]
    fn pq_is_absolute_in_scrgb_units() {
        assert_eq!(Transfer::Pq.luminance(), Luminance::Absolute);
        // PQ code 0.508078 is 100 nits, which is 1.25 in scRGB units.
        let value = Transfer::Pq.decode([0.508_078; 3], REC2020_WEIGHTS)[0];
        assert!((value * 80.0 - 100.0).abs() < 0.05, "{}", value * 80.0);
        let peak = Transfer::Pq.decode([1.0; 3], REC2020_WEIGHTS)[0];
        assert!((peak * 80.0 - 10_000.0).abs() < 0.5);
    }

    #[test]
    fn pq_encodes_what_it_decodes() {
        assert!((pq_inverse_eotf(0.01) - 0.508_078).abs() < 1.0e-5);
        for nits in [0.0, 0.05, 1.0, 80.0, 203.0, 1000.0, 4000.0, 10_000.0] {
            let light = nits / 10_000.0;
            let back = pq_eotf(pq_inverse_eotf(light)) * 10_000.0;
            assert!(
                (back - nits).abs() <= nits * 1.0e-4 + 1.0e-4,
                "{nits}: {back}"
            );
        }
        assert_eq!(pq_inverse_eotf(2.0), 1.0);
        assert!(pq_inverse_eotf(-1.0) < 1.0e-6);
    }

    #[test]
    fn hlg_reference_white_is_sdr_white() {
        let white = Transfer::Hlg.decode([0.75; 3], REC2020_WEIGHTS);
        assert!(white.iter().all(|value| (value - 1.0).abs() < 1.0e-5));
        // On BT.2100's 1000-nit display, HLG reference white is 203 nits.
        let peak = Transfer::Hlg.decode([1.0; 3], REC2020_WEIGHTS)[0];
        assert!((peak * 203.0 - 1000.0).abs() < 5.0, "{}", peak * 203.0);
    }

    #[test]
    fn linear_transfers_pass_values_through() {
        let encoded = [-0.1, 0.5, 12.5];
        assert_eq!(
            Transfer::LinearScrgb.decode(encoded, REC2020_WEIGHTS),
            encoded
        );
        assert_eq!(Transfer::LinearScrgb.luminance(), Luminance::Absolute);
        assert_eq!(Transfer::Linear.luminance(), Luminance::Relative);
    }

    #[test]
    fn cicp_codes_map_to_transfers() {
        assert_eq!(Transfer::from_cicp(16), Some(Transfer::Pq));
        assert_eq!(Transfer::from_cicp(18), Some(Transfer::Hlg));
        assert_eq!(Transfer::from_cicp(13), Some(Transfer::Srgb));
        assert_eq!(Transfer::from_cicp(1), Some(Transfer::Bt709));
        assert_eq!(Transfer::from_cicp(2), None);
    }

    #[test]
    fn icc_transfer_lut_keeps_channels_independent() {
        let ramp = |scale: f32| {
            (0..ICC_TRANSFER_LUT_SIZE)
                .map(|index| index as f32 / (ICC_TRANSFER_LUT_SIZE - 1) as f32 * scale)
                .collect::<Vec<_>>()
        };
        let lut =
            IccTransferLut::from_channels(ramp(1.0), ramp(0.5), ramp(0.25)).expect("valid ICC LUT");
        let linear = lut.linearize_rgb([0.5, 0.5, 0.5]);

        assert!((linear[0] - 0.5).abs() < 0.001);
        assert!((linear[1] - 0.25).abs() < 0.001);
        assert!((linear[2] - 0.125).abs() < 0.001);
    }
}
