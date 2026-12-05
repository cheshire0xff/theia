use std::path::PathBuf;

use clap::{Parser, Subcommand};
use theia_codecs::analysis::LUMINANCE;
use theia_codecs::{analyze, load_image_from_path};
use theia_core::color::{DEFAULT_SDR_WHITE_NITS, Luminance};

#[derive(Debug, Parser)]
#[command(
    name = "theia-cli",
    version,
    about = "Prints an image's metadata and color description"
)]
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
            let source = &image.source;
            println!("path: {}", image.path.display());
            println!("format: {}", source.format.label());
            println!("dimensions: {}x{}", image.width, image.height);
            println!("bit depth: {}", source.bit_depth);
            println!("alpha: {}", if source.has_alpha { "yes" } else { "no" });
            println!("color: {}", image.color);
            println!("color from: {}", source.color_evidence);
            if let Some(chroma) = source.chroma {
                println!("chroma: {chroma}");
            }
            if let Some(cicp) = source.cicp {
                println!("cicp: {cicp}");
            }
            if let Some(level) = source.content_light_level {
                println!("content light level: {level}");
            }
            if let Some(display) = source.mastering_display {
                println!("mastering display: {display}");
            }
            if let Some(icc) = &source.icc_profile {
                println!("icc profile: {} bytes", icc.len());
            }
            if let Some(map) = &image.gain_map {
                let params = &map.params;
                println!(
                    "gain map: {}x{}, {} channel{}, {}",
                    map.width,
                    map.height,
                    map.channels,
                    if map.channels == 1 { "" } else { "s" },
                    map.metadata.label()
                );
                println!("gain map gain: up to {:.2} stops", params.max_gain_stops());
                println!(
                    "gain map hdr capacity: {:.2} to {:.2} stops",
                    params.base_headroom.min(params.alternate_headroom),
                    params.base_headroom.max(params.alternate_headroom)
                );
            } else if let Some(problem) = &source.gain_map_problem {
                println!("gain map: {problem}; shown as SDR");
            }

            // Relative content has nits only once SDR white is chosen.
            let white = DEFAULT_SDR_WHITE_NITS;
            let analysis = analyze(&image, &image.color);
            let unit = image.color.luminance().unit_nits(white);
            let nits = |units: f32| units * unit;
            if image.color.luminance() == Luminance::Relative {
                println!("nits below: with SDR white at {white} nits");
            }
            if image.gain_map.is_some() {
                println!("measured below: the full HDR picture, with the whole gain map");
            }
            println!(
                "luminance: min {:.2}, average {:.2}, max {:.1} nits",
                nits(analysis.minimum[LUMINANCE]),
                nits(analysis.mean[LUMINANCE]),
                nits(analysis.maximum[LUMINANCE])
            );
            println!(
                "above {white} nits: {:.2}%",
                analysis.share_above(white / unit) * 100.0
            );
            let finite = analysis.finite_pixels.max(1) as f64;
            println!(
                "outside sRGB: {:.2}%",
                analysis.outside_srgb as f64 / finite * 100.0
            );
            println!("NaN or infinite samples: {}", analysis.non_finite_samples);
        }
    }
    Ok(())
}
