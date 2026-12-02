//! Image decoding and codec-facing metadata for Theia.

pub mod decoder;

pub use decoder::{
    BitDepth, CicpMetadata, DecodedImage, EncodedRgba, EngineError, LinearRgba, LoadedImage,
    SourceColorState, load_image_from_path,
};