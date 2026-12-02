use std::path::PathBuf;

use clap::{Parser, Subcommand};
use theia_codecs::load_image_from_path;

#[derive(Debug, Parser)]
#[command(name = "theia-cli", version, about = "Theia image conversion tools")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print decoded image dimensions and color metadata.
    Inspect { input: PathBuf },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Arguments::parse().command {
        Command::Inspect { input } => {
            let image = load_image_from_path(&input)?;
            println!("path: {}", image.path.display());
            println!("dimensions: {}x{}", image.width, image.height);
            println!("channels: {}", image.channels);
            println!("bit depth: {}", image.bit_depth.bits());
            println!("color: {}", image.color.color_description);
        }
    }
    Ok(())
}