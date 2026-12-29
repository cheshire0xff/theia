//! Theia's built-in plugins (FR-7.5): conversions Theia runs itself. Each
//! is a settings page, as data, and a function that converts one image.
//! The viewer shows the page as a dialog and runs the function on a worker
//! thread; `theia-cli` takes the same settings as flags and runs it over
//! whole folders ([`batch`]). Nothing here draws or knows about windows.
//!
//! - [`sdr_jpeg`]: an SDR JPEG with Theia's SDR look, the one SDR preview
//!   shows, from `theia-core`.
//! - [`ultra_hdr`]: an Ultra HDR JPEG, whose base is the SDR JPEG and
//!   whose gain map brings back the HDR image.
//! - [`sdr_to_hdr`]: an Ultra HDR JPEG of an SDR image, whose base is the
//!   image and whose gain map GMNet, a neural network, predicts.
//!
//! All three say in EXIF ([`exif`]) that Theia made them and how, and
//! carry the image's capture date, camera and exposure.

use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub mod batch;
pub mod exif;
pub mod looks;
pub mod page;
pub mod programs;
pub mod sdr_jpeg;
pub mod sdr_to_hdr;
pub mod ultra_hdr;

pub use page::{Page, Setting, Values};

/// What a conversion reports while it works, and how it is told to stop.
#[derive(Clone, Copy)]
pub struct Job<'a> {
    progress: &'a (dyn Fn(&str) + Sync),
    stop: &'a AtomicBool,
}

impl<'a> Job<'a> {
    /// `progress` gets a short line at each stage, such as "Tone mapping".
    /// Setting `stop` ends the conversion at its next check, with
    /// [`Error::Stopped`].
    pub fn new(progress: &'a (dyn Fn(&str) + Sync), stop: &'a AtomicBool) -> Self {
        Self { progress, stop }
    }

    pub fn say(&self, line: &str) {
        (self.progress)(line);
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// [`Error::Stopped`] once stop was asked for.
    pub fn check(&self) -> Result<(), Error> {
        if self.is_stopped() {
            Err(Error::Stopped)
        } else {
            Ok(())
        }
    }
}

/// Why a conversion didn't write its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The image couldn't be read.
    Read(String),
    /// The image is SDR already, so it has no highlights to roll off.
    NotHdr,
    /// The image is HDR already, so it has its highlights.
    NotSdr,
    /// The file would be the image itself.
    SameAsInput,
    /// The file couldn't be made or written.
    Write(String),
    /// Stopped before it was done.
    Stopped,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(message) => write!(f, "Couldn't read the image: {message}"),
            Self::NotHdr => f.write_str("It's an SDR image already"),
            Self::NotSdr => f.write_str("It's an HDR image already"),
            Self::SameAsInput => f.write_str("The output would be the image itself"),
            Self::Write(message) => f.write_str(message),
            Self::Stopped => f.write_str("Stopped"),
        }
    }
}

impl std::error::Error for Error {}

/// Whether `output` is `input` itself, so writing it would replace the
/// image. Only a file that is there can be the same.
pub fn is_same_file(input: &Path, output: &Path) -> bool {
    match (std::fs::canonicalize(input), std::fs::canonicalize(output)) {
        (Ok(input), Ok(output)) => input == output,
        _ => false,
    }
}

/// `pattern` with `{name}` as the input's name without its extension and
/// `{settings}` as `label`: a file name without its extension.
pub fn file_name(pattern: &str, input: &Path, label: &str) -> String {
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    // The label first: it has no braces, while a name can.
    pattern
        .replace("{settings}", label)
        .replace("{name}", &stem)
}

/// The file name pattern when none is given: "shot white203 peak800 q95".
pub const DEFAULT_NAME: &str = "{name} {settings}";
