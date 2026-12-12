//! `theia-cli sdr-jpeg` and `ultra-hdr` over a folder, as a script or an
//! agent runs them.

use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::AtomicBool;

use theia_plugins::sdr_jpeg::{self, Settings};
use theia_plugins::ultra_hdr;

fn test_asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test_assets")
        .join(name)
}

/// A folder of captures: two HDR charts, an SDR photo and a broken file.
/// Its config folder has saved values the batch must not use.
fn captures(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("theia cli {test} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("config")).unwrap();
    for name in ["hdr-chart-pq.png", "hdr-chart-q98.avif", "kodim07.png"] {
        std::fs::copy(test_asset(name), folder.join(name)).unwrap();
    }
    std::fs::write(folder.join("broken.jxr"), "not a JPEG XR").unwrap();
    std::fs::write(
        folder.join("config").join("plugins.toml"),
        "[sdr-jpeg]\nsdr_white = 300\npeak_cap = 400\nquality = 50\n",
    )
    .unwrap();
    folder
}

fn theia_cli(folder: &Path, arguments: &[&str]) -> Output {
    let config = folder.join("config");
    std::process::Command::new(env!("CARGO_BIN_EXE_theia-cli"))
        .args(arguments)
        .current_dir(folder)
        .env("APPDATA", &config)
        .env("XDG_CONFIG_HOME", &config)
        .env("THEIA_CONFIG_DIR", &config)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr)
}

fn converted(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.join(sdr_jpeg::FOLDER))
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn a_batch_converts_a_folder_and_goes_on_past_a_broken_file() {
    let folder = captures("folder");
    let first = theia_cli(&folder, &["sdr-jpeg", "."]);
    let said = text(&first);
    assert!(!first.status.success(), "a file failed:\n{said}");
    assert!(
        said.contains("Converted 2 images")
            && said.contains("Skipped 1 SDR image")
            && said.contains("1 failed"),
        "{said}"
    );
    assert!(said.contains("broken.jxr"), "{said}");
    // The defaults, never plugins.toml's values.
    assert_eq!(
        converted(&folder),
        [
            "hdr-chart-pq white203 peak800 q95.jpg",
            "hdr-chart-q98 white203 peak800 q95.jpg"
        ]
    );

    // Run again, only what is new converts: here nothing.
    std::fs::remove_file(folder.join("broken.jxr")).unwrap();
    let again = theia_cli(&folder, &["sdr-jpeg", "."]);
    let said = text(&again);
    assert!(again.status.success(), "{said}");
    assert!(
        said.contains("Converted 0 images") && said.contains("Skipped 2 already converted"),
        "{said}"
    );

    // A pattern picks some, and --overwrite converts them again.
    let png = theia_cli(&folder, &["sdr-jpeg", "*.png", "--overwrite"]);
    let said = text(&png);
    assert!(png.status.success(), "{said}");
    assert!(
        said.contains("Converted 1 image ") && said.contains("1 SDR image"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// The line the dialog's Copy command gives writes the file the dialog
/// would: the same bytes.
#[test]
fn flags_write_the_dialogs_file() {
    let folder = captures("flags");
    let done = theia_cli(
        &folder,
        &[
            "sdr-jpeg",
            "--sdr-white",
            "250",
            "--peak-cap",
            "1000",
            "--quality",
            "90",
            "hdr-chart-pq.png",
        ],
    );
    assert!(done.status.success(), "{}", text(&done));
    let from_cli = std::fs::read(
        folder
            .join(sdr_jpeg::FOLDER)
            .join("hdr-chart-pq white250 peak1000 q90.jpg"),
    )
    .unwrap();

    let settings = Settings {
        sdr_white_nits: 250,
        peak_cap_nits: 1000,
        quality: 90,
        ..Settings::default()
    };
    let input = folder.join("hdr-chart-pq.png");
    let output = folder.join("dialog.jpg");
    let stop = AtomicBool::new(false);
    sdr_jpeg::convert(
        &input,
        &output,
        &settings,
        &theia_plugins::Job::new(&|_| {}, &stop),
    )
    .unwrap();
    assert!(
        std::fs::read(&output).unwrap() == from_cli,
        "the files differ"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// The same for Ultra HDR, with each of its settings away from its
/// default.
#[test]
fn ultra_hdr_flags_write_the_dialogs_file() {
    let folder = captures("ultra hdr flags");
    let done = theia_cli(
        &folder,
        &[
            "ultra-hdr",
            "--sdr-white",
            "250",
            "--peak-cap",
            "1000",
            "--quality",
            "90",
            "--gain-map-quality",
            "80",
            "--gain-map-scale",
            "2",
            "hdr-chart-pq.png",
        ],
    );
    assert!(done.status.success(), "{}", text(&done));
    let from_cli = std::fs::read(
        folder
            .join(ultra_hdr::FOLDER)
            .join("hdr-chart-pq white250 peak1000 q90 gm80 s2.jpg"),
    )
    .unwrap();

    let settings = ultra_hdr::Settings {
        sdr_white_nits: 250,
        peak_cap_nits: 1000,
        quality: 90,
        map_quality: 80,
        map_scale: 2,
    };
    let input = folder.join("hdr-chart-pq.png");
    let output = folder.join("dialog.jpg");
    let stop = AtomicBool::new(false);
    ultra_hdr::convert(
        &input,
        &output,
        &settings,
        &theia_plugins::Job::new(&|_| {}, &stop),
    )
    .unwrap();
    assert!(
        std::fs::read(&output).unwrap() == from_cli,
        "the files differ"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_setting_out_of_range_is_refused() {
    let folder = captures("range");
    let refused = theia_cli(&folder, &["sdr-jpeg", "--sdr-white", "5000", "."]);
    assert_eq!(refused.status.code(), Some(2), "a usage error");
    assert!(
        text(&refused).contains("--sdr-white goes from 80 to 1000"),
        "{}",
        text(&refused)
    );
    assert!(converted(&folder).is_empty());
    let nothing = theia_cli(&folder, &["sdr-jpeg", "*.webp"]);
    assert!(!nothing.status.success());
    assert!(
        text(&nothing).contains("No image matches"),
        "{}",
        text(&nothing)
    );
    let _ = std::fs::remove_dir_all(&folder);
}
