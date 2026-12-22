//! Stamps the build for Settings' About tab and `--version`: the version
//! with `git describe` of the checkout, its branch and the day it was built
//! (docs/design/README.md, Settings). On Windows, also puts the app's icon
//! and name into theia.exe's resources, so Explorer, shortcuts and the
//! Start menu show the icon and Task Manager shows "Theia". The window sets
//! its own icon at run time (src/app_icon.rs).

use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    stamp();
    resources();
}

/// THEIA_VERSION, such as "0.2.0 (b5a8315)", or the version alone when not
/// built from a git checkout; THEIA_BRANCH, empty off a branch; THEIA_BUILT,
/// the day, as YYYY-MM-DD in UTC.
fn stamp() {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let describe = git(&["describe", "--always", "--dirty", "--abbrev=7"]);
    let shown = match &describe {
        Some(commit) => format!("{version} ({commit})"),
        None => version,
    };
    let branch = git(&["branch", "--show-current"]).unwrap_or_default();
    println!("cargo::rustc-env=THEIA_VERSION={shown}");
    println!("cargo::rustc-env=THEIA_BRANCH={branch}");
    println!("cargo::rustc-env=THEIA_BUILT={}", today());
    // Run again when HEAD moves (a commit, a switch, a reset: HEAD's log
    // gets a line for each) and when a source changes, which may make the
    // checkout dirty and the day new. Not the index: describe --dirty
    // rewrites it, which would run this again.
    for name in ["HEAD", "logs/HEAD"] {
        watch_git_path(name);
    }
    if let Some(head) = git(&["symbolic-ref", "-q", "HEAD"]) {
        watch_git_path(&head);
    }
    for path in ["../../Cargo.toml", "../../Cargo.lock", "../../crates"] {
        println!("cargo::rerun-if-changed={path}");
    }
}

/// Run git in the crate's folder; its output, trimmed, if it worked.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

/// Rerun when a file of the repository changes, such as HEAD or a branch's
/// ref, wherever git keeps it (a worktree keeps HEAD apart). A file that
/// doesn't exist is left out: Cargo would rerun every build.
fn watch_git_path(name: &str) {
    if let Some(path) = git(&["rev-parse", "--path-format=absolute", "--git-path", name])
        && Path::new(&path).exists()
    {
        println!("cargo::rerun-if-changed={path}");
    }
}

/// Today in UTC as YYYY-MM-DD, from the days since 1970 (Howard Hinnant's
/// civil_from_days).
fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The icon and name in theia.exe's resources, on Windows.
fn resources() {
    const ICON: &str = "assets/app-icon/theia.ico";
    println!("cargo::rerun-if-changed={ICON}");
    // The build script runs on the host, so ask about the target.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resources = winresource::WindowsResource::new();
    resources
        .set_icon(ICON)
        .set("FileDescription", "Theia")
        .set("ProductName", "Theia");
    resources
        .compile()
        .expect("failed to embed the Windows resources");
}
