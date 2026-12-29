//! Image decoding and codec-facing metadata for Theia.

pub mod analysis;
pub mod decoder;
pub mod difference;
pub mod exif;
mod light;
pub mod thumbnail;

pub use analysis::{Analysis, Histogram, analyze};
pub use decoder::gain_map::{GainMap, GainMapMetadata};
pub use decoder::{
    CicpMetadata, DecodedImage, EXTENSIONS, EngineError, Samples, SourceFormat, SourceInfo,
    load_image_from_path,
};
pub use difference::{Difference, DifferenceMap, Pair};
pub use exif::Exif;
pub use thumbnail::{
    RELATIVE_WHITE_NITS, THUMBNAIL_MAX, Thumbnail, make_thumbnail, thumbnail_size,
};
