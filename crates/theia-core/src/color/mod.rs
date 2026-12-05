//! Color math for Theia and the CPU reference for all of it: primaries and
//! gamut matrices, transfer functions, and the step from an encoded sample to
//! displayed light. The GPU shader mirrors these functions.

mod description;
mod gain_map;
mod matrix;
mod primaries;
mod transfer;
mod viewing;

pub use description::{ColorDescription, ColorOrigin, ProfilePreset};
pub use gain_map::{GainMapParams, PixelGain};
pub use matrix::Matrix3;
pub use primaries::{Chromaticity, D50, D65, Primaries, WhitePoint, chromatic_adaptation};
pub use transfer::{
    HLG_SYSTEM_GAMMA, ICC_TRANSFER_LUT_SIZE, IccTransferLut, Luminance, PQ_SCRGB_SCALE, Transfer,
    bt709_inverse_oetf, hlg_inverse_oetf, pq_eotf, pq_inverse_eotf, srgb_eotf,
};
pub use viewing::{DEFAULT_SDR_WHITE_NITS, Output, PixelReading, SCRGB_WHITE_NITS, Viewing};
