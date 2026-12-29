mod sets;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, CommandFactory, Parser, Subcommand};
use theia_codecs::analysis::LUMINANCE;
use theia_codecs::exif::Group;
use theia_codecs::{Exif, analyze, load_image_from_path};
use theia_core::color::{DEFAULT_SDR_WHITE_NITS, Luminance};
use theia_plugins::batch::{self, Item, Outcome, Summary};
use theia_plugins::looks::{Curve, Drive, Look};
use theia_plugins::{Page, Values, sdr_jpeg, sdr_to_hdr, ultra_hdr};

#[derive(Debug, Parser)]
#[command(
    name = "theia-cli",
    version,
    about = "Prints an image's metadata, converts images as Theia's plugins do, and keeps sets of \
             images for Theia's Compare"
)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print decoded image dimensions, color metadata and EXIF.
    Inspect { input: PathBuf },
    /// Write SDR JPEGs with Theia's SDR look, as SDR preview shows it.
    #[command(after_help = AFTER_SDR_JPEG)]
    SdrJpeg(SdrJpeg),
    /// Write Ultra HDR JPEGs: Theia's SDR JPEG, with a gain map that brings
    /// back the HDR image.
    #[command(after_help = AFTER_ULTRA_HDR)]
    UltraHdr(UltraHdr),
    /// Write Ultra HDR JPEGs of SDR images: the image itself, with a gain
    /// map that GMNet, a neural network, predicts, which brightens its
    /// highlights on HDR screens.
    #[command(after_help = AFTER_SDR_TO_HDR)]
    SdrToHdr(SdrToHdr),
    /// Keep, list and remove a folder's sets: images to compare together.
    #[command(after_help = sets::AFTER_HELP)]
    Sets {
        #[command(subcommand)]
        command: sets::Command,
    },
}

const AFTER_SDR_JPEG: &str = "\
Each JPEG is named after its image and the settings, as
\"shot white203 peak800 q95.jpg\", in conversions-sdr-jpeg next to the
image. Images whose JPEG is there already are skipped, so running it again
on a folder converts only new captures; SDR images are skipped too.
Settings start from the defaults above, never from those chosen in Theia:
the dialog's Copy command gives the line for its settings.

--curve, --drive, --fade-strength and --fade-start try other looks, for
comparing with Theia's, which SDR preview shows. The file's name says
what differs, as \"shot white203 peak800 q95 reinhard nofade.jpg\".";

const AFTER_ULTRA_HDR: &str = "\
Each file is named after its image and the settings, as
\"shot white203 peak800 q95 gm90 s1.jpg\", in conversions-ultra-hdr next
to the image. Its SDR image, which viewers without HDR show, is the SDR
JPEG at the same SDR white, peak cap and quality. Images whose file is
there already are skipped; SDR images are skipped too. Settings start
from the defaults above, never from those chosen in Theia: the dialog's
Copy command gives the line for its settings.";

const AFTER_SDR_TO_HDR: &str = "\
Each file is named after its image and the settings, as
\"photo gmnet q95 gm90 s1.jpg\", in conversions-sdr-to-hdr next to the
image. Its SDR image, which viewers without HDR show, is the image itself;
on an HDR screen the gain map brightens it, up to 5 times SDR white.
Images whose file is there already are skipped; HDR images are skipped
too. Settings start from the defaults above, never from those chosen in
Theia: the dialog's Copy command gives the line for its settings.";

#[derive(Debug, Args)]
struct SdrJpeg {
    /// Images, folders (their images, not their subfolders') and patterns
    /// such as *.jxr.
    #[arg(required = true)]
    inputs: Vec<PathBuf>,
    /// The brightness, in nits, that becomes white in the JPEG: 80 to 1000.
    #[arg(long, default_value_t = sdr_jpeg::Settings::default().sdr_white_nits.into())]
    sdr_white: i64,
    /// The image's brightest 0.1% becomes white, but never light above this
    /// many nits: 100 to 10000.
    #[arg(long, default_value_t = sdr_jpeg::Settings::default().peak_cap_nits.into())]
    peak_cap: i64,
    /// JPEG quality: 1 to 100.
    #[arg(long, default_value_t = sdr_jpeg::Settings::default().quality.into())]
    quality: i64,
    /// Stops to brighten the image by before the look, or darken it below
    /// 0. Named in the file, as "ev+0.5".
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    exposure: f32,
    /// The tone curve. zonerama is Zonerama's own, fitted, at 203 nits for
    /// SDR white; it and aces ignore the peak.
    #[arg(
        long,
        default_value = Curve::default().name(),
        value_parser = clap::builder::PossibleValuesParser::new(Curve::ALL.map(Curve::name)),
    )]
    curve: String,
    /// What drives the curve: each pixel's mean of R, G and B, its
    /// luminance, its brightest channel, or each channel on its own.
    #[arg(
        long,
        default_value = Drive::default().name(),
        value_parser = clap::builder::PossibleValuesParser::new(Drive::ALL.map(Drive::name)),
    )]
    drive: String,
    /// How fast bright colors fade toward white; 0 turns the fade off.
    #[arg(long, default_value_t = Look::default().fade_strength)]
    fade_strength: f32,
    /// The brightness, from 0 to 1 in the JPEG, where the fade starts.
    #[arg(long, default_value_t = Look::default().fade_start)]
    fade_start: f32,
    #[command(flatten)]
    batch: Batch,
}

#[derive(Debug, Args)]
struct UltraHdr {
    /// Images, folders (their images, not their subfolders') and patterns
    /// such as *.jxr.
    #[arg(required = true)]
    inputs: Vec<PathBuf>,
    /// The brightness, in nits, that becomes white in the SDR image, which
    /// viewers without HDR show: 80 to 1000.
    #[arg(long, default_value_t = ultra_hdr::Settings::default().sdr_white_nits.into())]
    sdr_white: i64,
    /// The image's brightest 0.1% becomes white in the SDR image, but never
    /// light above this many nits: 100 to 10000.
    #[arg(long, default_value_t = ultra_hdr::Settings::default().peak_cap_nits.into())]
    peak_cap: i64,
    /// The base image's JPEG quality: 1 to 100.
    #[arg(long, default_value_t = ultra_hdr::Settings::default().quality.into())]
    quality: i64,
    /// The gain map's JPEG quality: 1 to 100.
    #[arg(long, default_value_t = ultra_hdr::Settings::default().map_quality.into())]
    gain_map_quality: i64,
    /// 1 for a gain map the image's size, 4 for a quarter of its width: 1
    /// to 8.
    #[arg(long, default_value_t = ultra_hdr::Settings::default().map_scale.into())]
    gain_map_scale: i64,
    #[command(flatten)]
    batch: Batch,
}

#[derive(Debug, Args)]
struct SdrToHdr {
    /// Images, folders (their images, not their subfolders') and patterns
    /// such as *.png.
    #[arg(required = true)]
    inputs: Vec<PathBuf>,
    /// The base image's JPEG quality: 1 to 100.
    #[arg(long, default_value_t = sdr_to_hdr::Settings::default().quality.into())]
    quality: i64,
    /// The gain map's JPEG quality: 1 to 100.
    #[arg(long, default_value_t = sdr_to_hdr::Settings::default().map_quality.into())]
    gain_map_quality: i64,
    /// 1 for a gain map the image's size, 2 for half its width, which
    /// keeps nearly all GMNet predicts: 1 to 8.
    #[arg(long, default_value_t = sdr_to_hdr::Settings::default().map_scale.into())]
    gain_map_scale: i64,
    #[command(flatten)]
    batch: Batch,
}

#[derive(Debug, Args)]
struct Batch {
    /// Where the files go [default: a conversions folder next to each
    /// image].
    #[arg(long)]
    folder: Option<PathBuf>,
    /// The file name without .jpg: {name} is the image's name, {settings}
    /// the settings.
    #[arg(long, default_value = theia_plugins::DEFAULT_NAME)]
    name: String,
    /// Convert images whose file is there already again.
    #[arg(long)]
    overwrite: bool,
    /// How many images convert at once [default: half the processor's
    /// threads, at most 4].
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=64))]
    jobs: Option<u16>,
}

fn main() -> ExitCode {
    let result = match Arguments::parse().command {
        Command::Inspect { input } => inspect(&input).map(|()| ExitCode::SUCCESS),
        Command::SdrJpeg(arguments) => sdr_jpeg_batch(arguments),
        Command::UltraHdr(arguments) => ultra_hdr_batch(arguments),
        Command::SdrToHdr(arguments) => sdr_to_hdr_batch(arguments),
        Command::Sets { command } => sets::run(command).map(|text| {
            println!("{text}");
            ExitCode::SUCCESS
        }),
    };
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

/// `given` as the page's values, or a usage error naming the flag that is
/// out of its range.
fn checked(page: &Page, given: &[(&str, Option<i64>)]) -> Values {
    let mut values = page.defaults();
    for &(key, value) in given {
        let (Some(setting), Some(value)) = (page.setting(key), value) else {
            continue;
        };
        if value != setting.clamp(value) {
            Arguments::command()
                .error(
                    clap::error::ErrorKind::ValueValidation,
                    format!(
                        "{} goes from {} to {}, not {value}",
                        setting.flag(),
                        setting.min,
                        setting.max
                    ),
                )
                .exit();
        }
        values.insert(key.to_owned(), value);
    }
    values
}

fn sdr_jpeg_batch(arguments: SdrJpeg) -> Result<ExitCode, String> {
    let values = checked(
        &sdr_jpeg::page(),
        &[
            (sdr_jpeg::SDR_WHITE, Some(arguments.sdr_white)),
            (sdr_jpeg::PEAK_CAP, Some(arguments.peak_cap)),
            (sdr_jpeg::QUALITY, Some(arguments.quality)),
        ],
    );
    let look = Look {
        curve: Curve::from_name(&arguments.curve).expect("clap checked it"),
        drive: Drive::from_name(&arguments.drive).expect("clap checked it"),
        fade_strength: arguments.fade_strength,
        fade_start: arguments.fade_start,
    };
    let settings = sdr_jpeg::Settings {
        exposure_stops: arguments.exposure,
        look,
        ..sdr_jpeg::Settings::from_values(&values)
    };
    let batch = &arguments.batch;
    let items = items(&arguments.inputs, |input| {
        sdr_jpeg::output(input, batch.folder.as_deref(), &batch.name, &settings)
    })?;
    let mut told = format!(
        "SDR JPEG at SDR white {} nits, peak cap {} nits, quality {}",
        settings.sdr_white_nits, settings.peak_cap_nits, settings.quality
    );
    if settings.exposure_stops != 0.0 {
        told.push_str(&format!(", exposure {:+} EV", settings.exposure_stops));
    }
    let changes = look.changes();
    if !changes.is_empty() {
        told.push_str(&format!(", look {}", changes.join(" ")));
    }
    Ok(run(&told, &items, batch, |item, job| {
        sdr_jpeg::convert(&item.input, &item.output, &settings, job)
    }))
}

fn ultra_hdr_batch(arguments: UltraHdr) -> Result<ExitCode, String> {
    let values = checked(
        &ultra_hdr::page(),
        &[
            (ultra_hdr::SDR_WHITE, Some(arguments.sdr_white)),
            (ultra_hdr::PEAK_CAP, Some(arguments.peak_cap)),
            (ultra_hdr::QUALITY, Some(arguments.quality)),
            (
                ultra_hdr::GAIN_MAP_QUALITY,
                Some(arguments.gain_map_quality),
            ),
            (ultra_hdr::GAIN_MAP_SCALE, Some(arguments.gain_map_scale)),
        ],
    );
    let settings = ultra_hdr::Settings::from_values(&values);
    let batch = &arguments.batch;
    let items = items(&arguments.inputs, |input| {
        ultra_hdr::output(input, batch.folder.as_deref(), &batch.name, &settings)
    })?;
    let told = format!(
        "Ultra HDR at SDR white {} nits, peak cap {} nits, base quality {}, gain map quality {}, \
         scale {}",
        settings.sdr_white_nits,
        settings.peak_cap_nits,
        settings.quality,
        settings.map_quality,
        settings.map_scale
    );
    Ok(run(&told, &items, batch, |item, job| {
        ultra_hdr::convert(&item.input, &item.output, &settings, job)
    }))
}

fn sdr_to_hdr_batch(arguments: SdrToHdr) -> Result<ExitCode, String> {
    let values = checked(
        &sdr_to_hdr::page(),
        &[
            (sdr_to_hdr::QUALITY, Some(arguments.quality)),
            (
                sdr_to_hdr::GAIN_MAP_QUALITY,
                Some(arguments.gain_map_quality),
            ),
            (sdr_to_hdr::GAIN_MAP_SCALE, Some(arguments.gain_map_scale)),
        ],
    );
    let settings = sdr_to_hdr::Settings::from_values(&values);
    let batch = &arguments.batch;
    let items = items(&arguments.inputs, |input| {
        sdr_to_hdr::output(input, batch.folder.as_deref(), &batch.name, &settings)
    })?;
    let told = format!(
        "SDR to HDR by GMNet at base quality {}, gain map quality {}, scale {}",
        settings.quality, settings.map_quality, settings.map_scale
    );
    Ok(run(&told, &items, batch, |item, job| {
        sdr_to_hdr::convert(&item.input, &item.output, &settings, job)
    }))
}

/// Each image the inputs name, and its file.
fn items(inputs: &[PathBuf], output: impl Fn(&Path) -> PathBuf) -> Result<Vec<Item>, String> {
    Ok(batch::expand(inputs)?
        .into_iter()
        .map(|input| Item {
            output: output(&input),
            input,
        })
        .collect())
}

/// Convert every item, saying how each went, then sum up. Fails when any
/// image failed.
fn run(
    told: &str,
    items: &[Item],
    arguments: &Batch,
    convert: impl Fn(&Item, &theia_plugins::Job) -> Result<(), theia_plugins::Error> + Sync,
) -> ExitCode {
    let jobs = arguments.jobs.map_or_else(batch::default_jobs, usize::from);
    match items.len() {
        1 => println!("{told}: 1 image."),
        count => println!(
            "{told}: {count} images, {} at a time.",
            jobs.min(count).max(1)
        ),
    }
    let summary = batch::run(
        items,
        jobs,
        arguments.overwrite,
        convert,
        |ended, total, item, outcome| {
            let name = item.input.file_name().unwrap_or_default().to_string_lossy();
            let line = match outcome {
                Outcome::Converted(took) => format!(
                    "wrote {} in {:.1} s",
                    item.output
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                    took.as_secs_f64()
                ),
                Outcome::AlreadyDone => "already converted".to_owned(),
                Outcome::NotHdr => "skipped, an SDR image".to_owned(),
                Outcome::NotSdr => "skipped, an HDR image".to_owned(),
                Outcome::Failed(why) => format!("failed: {why}"),
            };
            if ended == 0 {
                println!("{name}: {line}");
            } else {
                println!("[{ended}/{total}] {name}: {line}");
            }
        },
    );
    finish(&summary)
}

fn finish(summary: &Summary) -> ExitCode {
    println!("{}", summary.line());
    if summary.succeeded() {
        return ExitCode::SUCCESS;
    }
    eprintln!("Failed:");
    for (input, why) in &summary.failed {
        eprintln!("  {}: {}", input.display(), why.replace('\n', "\n    "));
    }
    ExitCode::FAILURE
}

fn inspect(input: &Path) -> Result<(), String> {
    let image = load_image_from_path(input).map_err(|error| error.to_string())?;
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

    if let Some(exif) = &source.exif {
        print!("{}", exif_lines(exif));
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
    Ok(())
}

/// Every EXIF tag, a line each; a value of more lines goes on under its
/// start.
fn exif_lines(exif: &Exif) -> String {
    let mut lines = match (exif.tags.len(), exif.damaged) {
        (0, _) => "exif: there, but it can't be read\n".to_owned(),
        (count, damaged) => format!(
            "exif: {count} tag{}{}\n",
            if count == 1 { "" } else { "s" },
            if damaged {
                "; part of it can't be read"
            } else {
                ""
            }
        ),
    };
    for tag in &exif.tags {
        // The thumbnail has names the image has too.
        let of = if tag.group == Group::Thumbnail {
            "thumbnail "
        } else {
            ""
        };
        let text = tag.text().replace('\n', "\n    ");
        lines.push_str(&format!("  {of}{}: {text}\n", tag.name()));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_lists_every_exif_tag() {
        let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets/exif/phone.jpg");
        let exif = load_image_from_path(&photo).unwrap().source.exif.unwrap();
        let lines = exif_lines(&exif);
        assert!(lines.starts_with(&format!("exif: {} tags\n", exif.tags.len())));
        assert_eq!(lines.lines().count(), exif.tags.len() + 1);
        assert!(lines.contains("\n  FNumber: f/1.68\n"), "{lines}");
        let damaged = Exif {
            damaged: true,
            ..Exif::default()
        };
        assert_eq!(exif_lines(&damaged), "exif: there, but it can't be read\n");
    }

    /// The flags are the pages' keys, so the dialog's Copy command and the
    /// command line agree.
    #[test]
    fn the_flags_are_the_pages() {
        let command = Arguments::command();
        for (name, page) in [
            (sdr_jpeg::KEY, sdr_jpeg::page()),
            (ultra_hdr::KEY, ultra_hdr::page()),
            (sdr_to_hdr::KEY, sdr_to_hdr::page()),
        ] {
            let subcommand = command.find_subcommand(name).expect("a command per plugin");
            for setting in &page.settings {
                let long = setting.flag();
                assert!(
                    subcommand
                        .get_arguments()
                        .any(|argument| argument.get_long() == long.strip_prefix("--")),
                    "{name} has no {long}"
                );
            }
        }
    }

    #[test]
    fn the_flags_parse() {
        let parsed = Arguments::try_parse_from([
            "theia-cli",
            "sdr-jpeg",
            "--sdr-white",
            "250",
            "--exposure",
            "-0.5",
            "--jobs",
            "2",
            "a.jxr",
            "b",
        ])
        .unwrap();
        let Command::SdrJpeg(arguments) = parsed.command else {
            panic!("sdr-jpeg");
        };
        assert_eq!(
            (arguments.sdr_white, arguments.peak_cap, arguments.quality),
            (250, 800, 95)
        );
        assert_eq!(arguments.exposure, -0.5);
        assert_eq!(arguments.batch.jobs, Some(2));
        assert_eq!(
            arguments.inputs,
            [PathBuf::from("a.jxr"), PathBuf::from("b")]
        );
        assert!(
            Arguments::try_parse_from(["theia-cli", "sdr-jpeg"]).is_err(),
            "needs an input"
        );
        // The other looks, for comparing.
        let parsed = Arguments::try_parse_from([
            "theia-cli",
            "sdr-jpeg",
            "--curve",
            "reinhard",
            "--drive",
            "luminance",
            "--fade-strength",
            "0",
            "a.jxr",
        ])
        .unwrap();
        let Command::SdrJpeg(arguments) = parsed.command else {
            panic!("sdr-jpeg");
        };
        assert_eq!(
            (arguments.curve.as_str(), arguments.drive.as_str()),
            ("reinhard", "luminance")
        );
        assert_eq!(arguments.fade_strength, 0.0);
        assert_eq!(arguments.fade_start, Look::default().fade_start);
        assert!(
            Arguments::try_parse_from(["theia-cli", "sdr-jpeg", "--curve", "filmic", "a.jxr"])
                .is_err(),
            "an unknown curve"
        );
        // SDR to HDR, at its defaults but one.
        let parsed = Arguments::try_parse_from([
            "theia-cli",
            "sdr-to-hdr",
            "--gain-map-scale",
            "2",
            "pictures",
        ])
        .unwrap();
        let Command::SdrToHdr(arguments) = parsed.command else {
            panic!("sdr-to-hdr");
        };
        assert_eq!(
            (
                arguments.quality,
                arguments.gain_map_quality,
                arguments.gain_map_scale
            ),
            (95, 90, 2)
        );
        assert_eq!(arguments.inputs, [PathBuf::from("pictures")]);
        // A set, with the labels after the images or between them.
        for order in [
            ["on.avif", "off.avif", "--label", "on", "--label", "off"],
            ["on.avif", "--label", "on", "off.avif", "--label", "off"],
        ] {
            let parsed =
                Arguments::try_parse_from(["theia-cli", "sets", "add"].into_iter().chain(order));
            let Command::Sets {
                command: sets::Command::Add { images, labels },
            } = parsed.unwrap().command
            else {
                panic!("sets add");
            };
            assert_eq!(images, ["on.avif", "off.avif"].map(PathBuf::from));
            assert_eq!(labels, ["on", "off"]);
        }
    }
}
