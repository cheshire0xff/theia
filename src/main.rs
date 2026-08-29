// Each `mod` declaration tells Rust to compile another module in the crate.
// `mod app;` loads `src/app.rs`, while `mod gfx;` loads `src/gfx/mod.rs` and
// lets that module find its own `swapchain.rs` and `pipeline.rs` children.
//
// The modules are private to this crate by default. A `pub use` declaration,
// such as the re-export in `gfx/mod.rs`, can expose a nested type at a shorter
// module path without moving its implementation into another file.
mod app;
mod color;
mod gfx;

use app::App;
use clap::Parser;
use tracing::info;
use tracing_subscriber::EnvFilter;
use winit::event_loop::EventLoop;

#[derive(Debug, Parser)]
#[command(
    name = "theia",
    version,
    about = "Theia HDR image viewer and converter"
)]
struct Arguments {
    /// Enable detailed monitor, DPI, surface, and rendering diagnostics.
    #[arg(long)]
    debug: bool,
}

// The entry point owns only the event loop and application object. Window
// creation, GPU setup, event dispatch, and rendering live in their modules.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments = Arguments::parse();
    let filter = if arguments.debug {
        "theia=debug"
    } else {
        "theia=info"
    };
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(filter))
        .with_target(false)
        .compact()
        .init();
    info!(debug_mode = arguments.debug, "Theia starting");

    let event_loop = EventLoop::new()?;
    let mut app = App::default();
    event_loop.run_app(&mut app)?;

    Ok(())
}
