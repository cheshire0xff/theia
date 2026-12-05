use super::gain_map::GainMapParams;
use super::transfer::Luminance;

/// Linear scRGB's 1.0, and Windows' default SDR white.
pub const SCRGB_WHITE_NITS: f32 = 80.0;

/// The broadcast reference for SDR white (BT.2408).
pub const DEFAULT_SDR_WHITE_NITS: f32 = 203.0;

/// The viewer's brightness settings. They change how an image displays, never
/// what the inspector reports for absolute content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewing {
    /// Where relative content's white lands, in nits.
    pub sdr_white_nits: f32,
    /// An explicit brightness offset for all content, in stops.
    pub exposure_stops: f32,
    /// Limit output to SDR white, to preview the image on an SDR display.
    pub sdr_preview: bool,
    /// Show gain-map images' HDR rendition in full, whatever the display's
    /// headroom, as a conversion check needs.
    pub full_gain_map: bool,
}

impl Default for Viewing {
    fn default() -> Self {
        Self {
            sdr_white_nits: DEFAULT_SDR_WHITE_NITS,
            exposure_stops: 0.0,
            sdr_preview: false,
            full_gain_map: false,
        }
    }
}

/// What the output surface's 1.0 means.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Output {
    /// A linear scRGB surface: 1.0 is 80 nits, and the system maps values
    /// above it into the display's HDR range.
    ScRgb,
    /// An SDR surface: 1.0 is the display's white, which stands for SDR
    /// white. Anything brighter clips.
    Sdr,
}

impl Luminance {
    /// The nits that a linear value of 1.0 means for this kind of content.
    /// Relative content's white is wherever the viewer puts SDR white.
    pub const fn unit_nits(self, sdr_white_nits: f32) -> f32 {
        match self {
            Self::Absolute => SCRGB_WHITE_NITS,
            Self::Relative => sdr_white_nits,
        }
    }
}

impl Viewing {
    /// The factor from linear content (after the transfer and gamut matrix)
    /// to output surface values.
    pub fn display_scale(&self, luminance: Luminance, output: Output) -> f32 {
        let output_unit_nits = match output {
            Output::ScRgb => SCRGB_WHITE_NITS,
            Output::Sdr => self.sdr_white_nits,
        };
        luminance.unit_nits(self.sdr_white_nits) / output_unit_nits * self.exposure_stops.exp2()
    }

    /// SDR white in output surface values.
    pub fn sdr_white_output(&self, output: Output) -> f32 {
        match output {
            Output::ScRgb => self.sdr_white_nits / SCRGB_WHITE_NITS,
            Output::Sdr => 1.0,
        }
    }

    /// How much of an image's gain map to apply (FR-1.7). SDR preview
    /// shows the SDR rendition, Full gain map the HDR one in full, and
    /// otherwise the display's headroom decides, as in other viewers: its
    /// peak over SDR white. `peak_nits` is SDR white on an SDR surface, so
    /// it shows the SDR rendition too; an unknown peak counts as room for
    /// the HDR rendition. Exposure doesn't change it.
    pub fn gain_map_weight(&self, params: &GainMapParams, peak_nits: Option<f32>) -> f32 {
        if self.sdr_preview {
            return params.weight(0.0);
        }
        if self.full_gain_map {
            return params.hdr_weight();
        }
        match peak_nits {
            Some(peak) => params.weight((peak / self.sdr_white_nits).log2()),
            None => params.hdr_weight(),
        }
    }

    /// The range SDR preview limits output values to, or `None` when it is
    /// off: nothing below black or above SDR white, as an SDR display shows.
    pub fn output_limit(&self, output: Output) -> Option<f32> {
        self.sdr_preview.then(|| self.sdr_white_output(output))
    }
}

/// One pixel as the inspector shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelReading {
    /// The sample values as stored: normalized integers, or floats.
    pub encoded: [f32; 3],
    /// Source light in linear scRGB: sRGB primaries, 1.0 is 80 nits.
    pub linear_scrgb: [f32; 3],
    /// Luminance in nits.
    pub nits: f32,
    /// Luminance as a fraction of SDR white.
    pub sdr_white_fraction: f32,
}
