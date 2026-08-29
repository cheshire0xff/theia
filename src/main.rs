// Each `mod` declaration tells Rust to compile another module in the crate.
// `mod app;` loads `src/app.rs`, while `mod gfx;` loads `src/gfx/mod.rs` and
// lets that module find its own `swapchain.rs` and `pipeline.rs` children.
//
// The modules are private to this crate by default. A `pub use` declaration,
// such as the re-export in `gfx/mod.rs`, can expose a nested type at a shorter
// module path without moving its implementation into another file.
mod app;
mod gfx;

use app::App;
use winit::event_loop::EventLoop;

// The entry point owns only the event loop and application object. Window
// creation, GPU setup, event dispatch, and rendering live in their modules.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::new()?;
    let mut app = App::default();
    event_loop.run_app(&mut app)?;

    Ok(())
}
