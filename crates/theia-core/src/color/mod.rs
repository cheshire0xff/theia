//! Color math for Theia and the CPU reference for all of it: primaries and
//! gamut matrices, transfer functions, and the step from an encoded sample to
//! displayed light. The GPU shader mirrors these functions.

mod description;
mod difference;
mod gain_map;
mod matrix;
mod primaries;
mod sdr_look;
mod transfer;
mod viewing;

pub use description::{ColorDescription, ColorOrigin, ProfilePreset};
pub use difference::{
    BRIGHTEST_NITS, DifferenceStep, Itp, MAP_DOUBLING, MAP_GRAYS, MAP_NOTHING, MAP_ONE,
    STRAY_LIGHT_NITS, comparable, map_light, map_pixel, map_together,
};
pub use gain_map::{GainMapParams, PixelGain};
pub use matrix::Matrix3;
pub use primaries::{Chromaticity, D50, D65, Primaries, WhitePoint, chromatic_adaptation};
pub use sdr_look::{
    SDR_LOOK_BLACK, SDR_LOOK_FADE_EXPONENT, SDR_LOOK_FADE_START, SDR_LOOK_FADE_STRENGTH,
    SDR_LOOK_PEAK_CAP_NITS, SDR_LOOK_PEAK_QUANTILE, SdrLook, hable, sdr_look_peak,
    sdr_look_peak_capped,
};
pub use transfer::{
    HLG_SYSTEM_GAMMA, ICC_TRANSFER_LUT_SIZE, IccTransferLut, Luminance, PQ_SCRGB_SCALE, Transfer,
    bt709_inverse_oetf, hlg_inverse_oetf, pq_eotf, pq_inverse_eotf, srgb_eotf,
};
pub use viewing::{
    DEFAULT_SDR_WHITE_NITS, Output, PixelReading, SCRGB_WHITE_NITS, SdrHighlights, Viewing,
};
