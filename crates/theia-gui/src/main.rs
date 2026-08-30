mod app;
mod assets;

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
