// A windowed program on Windows, so starting it from Explorer opens no
// console window. Tests keep the console, which shows their output.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod about;
mod accepts;
mod app;
mod app_icon;
mod builtins;
mod compare;
mod console;
mod difference;
mod dirs;
mod display_info;
mod draw;
mod folder;
mod front;
mod gpu;
mod icons;
mod indexer;
mod inspect;
mod instance;
mod launch;
mod library;
mod loader;
mod own_settings;
mod recycle;
mod remembered;
mod repaint_loop;
mod reveal;
mod runs;
mod scale_change;
#[cfg(test)]
mod screenshots;
mod session;
mod sets;
mod temp_folder;
mod theme;
mod thumbs;
mod timings;
mod title_bar;
mod tools;
mod versions;
mod viewport;
mod views;
mod watcher;
mod widgets;

use std::path::PathBuf;

use app::{App, AppEvent, Options};
use clap::Parser;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;
use winit::event_loop::EventLoop;

#[derive(Debug, Parser)]
#[command(name = "theia", version = about::VERSION, about = "Theia HDR image viewer")]
struct Arguments {
    /// An image, or a folder to step through, to open at start.
    path: Option<PathBuf>,

    /// Enable detailed monitor, DPI, surface, and rendering diagnostics.
    #[arg(long)]
    debug: bool,

    /// Log once a second how long events and frames take, to find what
    /// holds the window up.
    #[arg(long)]
    timings: bool,

    /// Open a window of its own even while Theia runs, rather than open the
    /// path in the running window.
    #[arg(long)]
    new_window: bool,
}

// The entry point owns only the event loop and application object. Window
// creation, GPU setup, event dispatch, and rendering live in their modules.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Before anything prints, --help and argument errors included.
    console::attach();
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
    info!(
        version = about::VERSION,
        debug_mode = arguments.debug,
        timings = arguments.timings,
        "Theia starting"
    );

    // One window: with Theia running, the path goes to its window.
    let claim = match dirs::config_dir() {
        Some(dir) if !arguments.new_window => instance::claim(&dir)
            .inspect_err(|error| warn!(%error, "could not find out whether Theia runs"))
            .ok(),
        _ => None,
    };
    let instance = match claim {
        Some(instance::Claim::Running(handoff)) => match handoff.send(arguments.path.as_deref()) {
            Ok(()) => {
                info!("handed to the running window");
                return Ok(());
            }
            Err(error) => {
                warn!(%error, "could not reach the running window; opening another");
                None
            }
        },
        Some(instance::Claim::First(instance)) => Some(instance),
        None => None,
    };

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let mut app = App::new(
        event_loop.create_proxy(),
        Options {
            open_at_start: arguments.path,
            timings: arguments.timings,
            instance,
        },
    );
    let ran = event_loop.run_app(&mut app);
    // The window is gone; tools still running keep their output read, and
    // Keep finishes its moves.
    app.finish_tools();
    ran?;

    Ok(())
}
