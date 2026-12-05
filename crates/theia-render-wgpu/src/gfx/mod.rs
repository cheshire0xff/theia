//! Reusable GPU building blocks for Theia.
//!
//! Windowing, egui, and event-loop lifecycle code lives in the binary crate's
//! application module so a future headless CLI can depend on these resources.

pub mod hdr_metadata;
pub mod pipeline;
pub mod swapchain;
pub mod texture;
pub mod ui_layer;
