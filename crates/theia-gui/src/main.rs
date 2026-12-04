mod app;
mod compare;
mod display_info;
mod folder;
mod gpu;
mod icons;
mod inspect;
mod loader;
#[cfg(test)]
mod screenshots;
mod session;
mod theme;
mod viewport;
mod views;
mod widgets;

use std::path::PathBuf;

use app::{App, AppEvent};
use clap::Parser;
use tracing::info;
use tracing_subscriber::EnvFilter;
use winit::event_loop::EventLoop;

#[derive(Debug, Parser)]
#[command(name = "theia", version, about = "Theia HDR image viewer")]
struct Arguments {
    /// An image, or a folder to step through, to open at start.
    path: Option<PathBuf>,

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

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let mut app = App::new(event_loop.create_proxy(), arguments.path);
    event_loop.run_app(&mut app)?;

    Ok(())
}
