//! Image decoding and codec-facing metadata for Theia.

pub mod decoder;

pub use decoder::{
    CicpMetadata, DecodedImage, EngineError, Samples, SourceFormat, SourceInfo,
    load_image_from_path,
};
