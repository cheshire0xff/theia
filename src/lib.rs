//! Reusable Theia engine modules.
//!
//! The binary crate owns the native window and GUI lifecycle. This library
//! exposes the color math, image decoding, asset discovery, and GPU texture
//! building blocks so a future headless `theia-cli` can reuse them.

pub mod assets;
pub mod color;
pub mod decoder;
pub mod gfx;

pub use decoder::{BitDepth, EngineError, LoadedImage, load_image_from_path};
