//! Theia's SDR look (FR-3.8): how an HDR image looks as an SDR copy, with
//! highlights rolled off toward white instead of clipped. SDR preview shows
//! it, and the SDR JPEG plugin writes it. The formula and why it was chosen
//! are in docs/research/HDR_FINDINGS.md (The Chosen Look).
//!
//! For one pixel in Rec. 2020 primaries, as a multiple of SDR white after
//! exposure:
//! 1. mpv's Hable curve, driven by the pixel's mean RGB, scales all three
//!    channels alike, so the image's peak becomes white and colors keep
//!    their hue.
//! 2. Bright colors fade toward the curve applied to each channel on its
//!    own, which goes yellow, then white, as SDR captures do (Zonerama's
//!    fade).
//! 3. The result is clipped to SDR, converted to sRGB primaries and clipped
//!    again.
//!
//! The image shader mirrors this.

use super::Primaries;

/// The most light that becomes white, in nits. Without it, a small 4,000
/// nit sun would darken the whole picture.
pub const SDR_LOOK_PEAK_CAP_NITS: f32 = 800.0;

/// The image's peak is the light that this share of its pixels' mean RGB
/// stays below: a few specks brighter than the rest don't set it.
pub const SDR_LOOK_PEAK_QUANTILE: f64 = 0.999;

/// Zonerama's fade toward white, fitted to its SDR files: how fast bright
/// colors fade, from which level of the brightest channel, and how the
/// fade bends.
pub const SDR_LOOK_FADE_STRENGTH: f32 = 0.285;
pub const SDR_LOOK_FADE_START: f32 = 0.289;
pub const SDR_LOOK_FADE_EXPONENT: f32 = 0.903;

/// The curve's input below which a pixel counts as black, so dividing by
/// its mean stays finite.
pub const SDR_LOOK_BLACK: f32 = 1.0e-9;

/// John Hable's filmic curve with his Uncharted 2 constants, as mpv writes
/// it: 0 at 0, rising ever slower.
pub fn hable(x: f32) -> f32 {
    let top = x * (0.15 * x + 0.05) + 0.004;
    let bottom = x * (0.15 * x + 0.5) + 0.06;
    top / bottom - 0.02 / 0.3
}

/// The light that becomes white, as a multiple of SDR white after exposure.
/// `top_nits` is the image's [`SDR_LOOK_PEAK_QUANTILE`] of each pixel's mean
/// RGB in Rec. 2020, in nits. The peak is capped at
/// [`SDR_LOOK_PEAK_CAP_NITS`], and never below SDR white.
pub fn sdr_look_peak(top_nits: f32, sdr_white_nits: f32, exposure_stops: f32) -> f32 {
    sdr_look_peak_capped(
        top_nits,
        sdr_white_nits,
        exposure_stops,
        SDR_LOOK_PEAK_CAP_NITS,
    )
}

/// [`sdr_look_peak`] with another cap than [`SDR_LOOK_PEAK_CAP_NITS`], as
/// the SDR JPEG plugin's Peak cap sets it.
pub fn sdr_look_peak_capped(
    top_nits: f32,
    sdr_white_nits: f32,
    exposure_stops: f32,
    cap_nits: f32,
) -> f32 {
    let gain = exposure_stops.exp2() / sdr_white_nits;
    (top_nits * gain).min(cap_nits * gain).max(1.0)
}

/// The look for one image: its peak, and the matrices to and from Rec. 2020.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SdrLook {
    /// The light that becomes white, as a multiple of SDR white.
    peak: f32,
    /// One over the curve at the peak, so the peak comes out at 1.
    scale: f32,
    to_rec2020: [[f32; 3]; 3],
    from_rec2020: [[f32; 3]; 3],
}

impl SdrLook {
    /// The look with `peak` as white; see [`sdr_look_peak`].
    pub fn new(peak: f32) -> Self {
        let from_rec2020 = Primaries::REC2020.to_scrgb_matrix();
        let to_rec2020 = from_rec2020
            .inverse()
            .expect("Rec. 2020's primaries are independent");
        Self {
            peak,
            scale: 1.0 / hable(peak),
            to_rec2020: to_rec2020.to_f32_rows(),
            from_rec2020: from_rec2020.to_f32_rows(),
        }
    }

    pub const fn peak(&self) -> f32 {
        self.peak
    }

    /// One over the curve at the peak, which scales the curve so the peak
    /// comes out at 1.
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    /// Linear sRGB primaries to Rec. 2020, and back, as the shader needs
    /// them.
    pub const fn to_rec2020(&self) -> [[f32; 3]; 3] {
        self.to_rec2020
    }

    pub const fn from_rec2020(&self) -> [[f32; 3]; 3] {
        self.from_rec2020
    }

    /// The curve scaled so the peak comes out at 1.
    fn curve(&self, light: f32) -> f32 {
        hable(light) * self.scale
    }

    /// One pixel in Rec. 2020, 1.0 = SDR white, to SDR in Rec. 2020: each
    /// channel from 0 to 1. Light below 0, which PQ can't hold, counts as
    /// black.
    pub fn apply_rec2020(&self, light: [f32; 3]) -> [f32; 3] {
        let light = light.map(|channel| channel.max(0.0));
        let mean = (light[0] + light[1] + light[2]) / 3.0;
        let ratio = self.curve(mean) / mean.max(SDR_LOOK_BLACK);
        let scaled = light.map(|channel| channel * ratio);
        let brightest = scaled[0].max(scaled[1]).max(scaled[2]);
        let fade = (SDR_LOOK_FADE_STRENGTH * (brightest - SDR_LOOK_FADE_START))
            .clamp(0.0, 1.0)
            .powf(SDR_LOOK_FADE_EXPONENT);
        std::array::from_fn(|channel| {
            let alone = self.curve(light[channel]);
            (scaled[channel] * (1.0 - fade) + alone * fade).clamp(0.0, 1.0)
        })
    }

    /// One pixel in linear sRGB primaries (scRGB's), 1.0 = SDR white, to
    /// SDR in the same primaries: each channel from 0 to 1, where 1 is SDR
    /// white on screen.
    pub fn apply(&self, light: [f32; 3]) -> [f32; 3] {
        let rec2020 = self.apply_rec2020(multiply(self.to_rec2020, light));
        multiply(self.from_rec2020, rec2020).map(|channel| channel.clamp(0.0, 1.0))
    }
}

fn multiply(matrix: [[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: f32 = 203.0;
    /// The peak of an image brighter than the cap, at SDR white 203.
    const CAPPED: f32 = SDR_LOOK_PEAK_CAP_NITS / WHITE;

    fn nits(values: [f32; 3]) -> [f32; 3] {
        values.map(|value| value / WHITE)
    }

    fn assert_near(actual: [f32; 3], expected: [f32; 3], tolerance: f32) {
        for channel in 0..3 {
            assert!(
                (actual[channel] - expected[channel]).abs() <= tolerance,
                "{actual:?} is not {expected:?}"
            );
        }
    }

    // The expected values came from the Python SDR JPEG plugin of step 8d.

    #[test]
    fn a_dim_image_lifts_grey_a_little() {
        // Nothing above SDR white, so the peak is SDR white, and Hable puts
        // 18% grey at 22.1%, as in HDR_FINDINGS.md.
        let look = SdrLook::new(sdr_look_peak(150.0, WHITE, 0.0));
        assert_eq!(look.peak(), 1.0);
        assert_near(look.apply([0.18; 3]), [0.220_538; 3], 1.0e-5);
        assert_near(look.apply([1.0; 3]), [1.0; 3], 1.0e-6);
    }

    #[test]
    fn light_above_the_cap_never_sets_the_peak() {
        assert_eq!(sdr_look_peak(2000.0, WHITE, 0.0), CAPPED);
        assert_eq!(sdr_look_peak(500.0, WHITE, 0.0), 500.0 / WHITE);
        // Exposure brightens the image and the cap alike.
        assert_eq!(sdr_look_peak(2000.0, WHITE, 1.0), 2.0 * CAPPED);
        let look = SdrLook::new(CAPPED);
        assert_near(look.apply(nits([800.0; 3])), [1.0; 3], 1.0e-6);
        assert_near(look.apply([0.18; 3]), [0.094_722; 3], 1.0e-5);
    }

    #[test]
    fn bright_colors_fade_toward_white() {
        let look = SdrLook::new(CAPPED);
        let orange = look.apply_rec2020(nits([3000.0, 600.0, 60.0]));
        assert_near(orange, [1.0, 0.802_876, 0.129_643], 1.0e-5);
        // Without the fade, blue would stay in proportion to the mean.
        let mean = (3000.0 + 600.0 + 60.0) / 3.0 / WHITE;
        let unfaded = 60.0 / WHITE * look.curve(mean) / mean;
        assert!(orange[2] > unfaded * 1.5, "{} against {unfaded}", orange[2]);
    }

    #[test]
    fn matches_the_plugin_in_srgb_primaries() {
        let look = SdrLook::new(CAPPED);
        let to_srgb = |rec2020: [f32; 3]| {
            let from = Primaries::REC2020.to_scrgb_matrix().to_f32_rows();
            look.apply(multiply(from, nits(rec2020)))
        };
        assert_near(
            to_srgb([3000.0, 600.0, 60.0]),
            [1.0, 0.783_946, 0.046_132],
            1.0e-4,
        );
        assert_near(
            to_srgb([1000.0, 200.0, 50.0]),
            [1.0, 0.301_361, 0.059_812],
            1.0e-4,
        );
        let look = SdrLook::new(2.5);
        let from = Primaries::REC2020.to_scrgb_matrix().to_f32_rows();
        let shown = look.apply(multiply(from, nits([400.0, 300.0, 250.0])));
        assert_near(shown, [1.0, 0.683_449, 0.581_336], 1.0e-4);
    }

    #[test]
    fn keeps_black_and_reaches_white() {
        let look = SdrLook::new(CAPPED);
        assert_eq!(look.apply([0.0; 3]), [0.0; 3]);
        assert_eq!(look.apply([-0.01, 0.0, 0.0]), [0.0; 3]);
        assert_near(look.apply(nits([10_000.0; 3])), [1.0; 3], 1.0e-6);
    }
}
