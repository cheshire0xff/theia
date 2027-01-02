//! What Settings' About tab shows (docs/design/README.md, Settings): this
//! build, the display and graphics card Theia draws with, and where it
//! keeps its files. Copy details gives the first two as text, for a bug
//! report; the folders stay out of it, as their paths hold the user's name.

use std::path::PathBuf;

use egui_wgpu::wgpu;
use theia_core::color::{DEFAULT_SDR_WHITE_NITS, Output};
use theia_render_wgpu::gfx::swapchain::SurfaceMode;

use crate::folder;
use crate::gpu::ApiChoice;
use crate::own_settings::Limit;
use crate::temp_folder::Usage;

/// The version and `git describe` of the checkout it was built from, such
/// as "0.2.0 (b5a8315)" or "0.2.0 (b5a8315-dirty)"; the version alone
/// without git (build.rs).
pub const VERSION: &str = env!("THEIA_VERSION");

/// How this copy of Theia was built.
#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    /// As [`VERSION`].
    pub version: String,
    /// The branch it was built from; empty off one.
    pub branch: String,
    /// The day it was built, YYYY-MM-DD.
    pub built: String,
    /// A debug build: unoptimized, so images load several times slower.
    pub debug: bool,
}

impl Build {
    pub fn this() -> Self {
        Self {
            version: VERSION.to_owned(),
            branch: env!("THEIA_BRANCH").to_owned(),
            built: env!("THEIA_BUILT").to_owned(),
            debug: cfg!(debug_assertions),
        }
    }

    /// Whether it had changes not committed yet.
    fn dirty(&self) -> bool {
        self.version.ends_with("-dirty)")
    }

    /// Whether `git describe` named its commit.
    fn has_commit(&self) -> bool {
        self.version.ends_with(')')
    }
}

/// Who tells Theia about the display, as About's notes name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reporter {
    Windows,
    /// KDE Plasma's compositor.
    KWin,
    /// Another Wayland compositor.
    Compositor,
}

impl Reporter {
    pub fn this() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
            desktop
                .split(':')
                .any(|name| name.eq_ignore_ascii_case("KDE"))
        }) {
            Self::KWin
        } else {
            Self::Compositor
        }
    }

    fn sdr_white(self) -> &'static str {
        match self {
            Self::Windows => "Windows' SDR content brightness for this display",
            Self::KWin => "KWin's SDR brightness for this display",
            Self::Compositor => "The compositor's SDR white for this display",
        }
    }

    fn peak(self) -> &'static str {
        match self {
            Self::Windows => "As the display reports it.",
            Self::KWin => "The peak KWin targets.",
            Self::Compositor => "The peak the compositor targets.",
        }
    }

    fn hdr_off(self) -> &'static str {
        match self {
            Self::Windows => "Use HDR is off for this display in Windows' display settings.",
            Self::KWin => "HDR is off for this display in KDE's display settings.",
            Self::Compositor => "The compositor shows this display in SDR.",
        }
    }
}

/// The system, for Copy details: "Windows", or "Linux (KDE, wayland)".
pub fn system() -> String {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    };
    let desktop: Vec<String> = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .filter(|value| !value.is_empty())
        .collect();
    if desktop.is_empty() {
        os.to_owned()
    } else {
        format!("{os} ({})", desktop.join(", "))
    }
}

/// The graphics card Theia draws with.
#[derive(Clone, Debug, PartialEq)]
pub struct Graphics {
    /// Such as "NVIDIA GeForce RTX 5090".
    pub card: String,
    /// The graphics API, such as "DirectX 12".
    pub api: &'static str,
    /// The driver's version as its maker numbers it, such as "621.47".
    pub driver: String,
    /// What kind of card it is, when it isn't one of its own.
    pub kind: Option<&'static str>,
    /// What chose the API.
    pub choice: ApiChoice,
}

impl Graphics {
    pub fn of(info: &wgpu::AdapterInfo, choice: ApiChoice) -> Self {
        Self {
            card: info.name.clone(),
            api: match info.backend {
                wgpu::Backend::Dx12 => "DirectX 12",
                wgpu::Backend::Vulkan => "Vulkan",
                wgpu::Backend::Metal => "Metal",
                wgpu::Backend::Gl => "OpenGL",
                _ => "another graphics API",
            },
            driver: driver_version(info.vendor, &info.driver, &info.driver_info),
            kind: match info.device_type {
                wgpu::DeviceType::IntegratedGpu => Some("Built into the processor."),
                wgpu::DeviceType::VirtualGpu => Some("A virtual graphics card."),
                wgpu::DeviceType::Cpu => Some("Drawn by the processor, without a graphics card."),
                wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::Other => None,
            },
            choice,
        }
    }
}

/// The driver's version as its maker numbers it. Vulkan gives it, such as
/// "580.95.05"; DirectX gives the file's version, from which NVIDIA's own
/// number comes: 621.47 from 32.0.16.2147.
pub fn driver_version(vendor: u32, driver: &str, driver_info: &str) -> String {
    const NVIDIA: u32 = 0x10de;
    if !driver_info.is_empty() {
        return driver_info.to_owned();
    }
    let parts: Vec<u32> = driver
        .split('.')
        .map_while(|part| part.parse().ok())
        .collect();
    match parts[..] {
        [_, _, third, fourth] if vendor == NVIDIA && fourth < 10_000 => {
            let number = (third % 10) * 10_000 + fourth;
            format!("{}.{:02}", number / 100, number % 100)
        }
        _ => driver.to_owned(),
    }
}

/// Everything About shows that the app knows; the frame adds the output
/// and the peak.
pub struct About {
    pub build: Build,
    pub reporter: Reporter,
    /// For Copy details: see [`system`].
    pub system: String,
    pub graphics: Graphics,
    /// The rest can change while Theia runs, and is set before each frame.
    /// The window's surface: its kind and format.
    pub surface: (SurfaceMode, wgpu::TextureFormat),
    /// Whether the display is in HDR mode, if the system says.
    pub hdr_enabled: Option<bool>,
    /// SDR white as the system reports it for the display, in HDR mode.
    pub sdr_white_nits: Option<f32>,
    /// The library's folder list, the tools file, Theia's settings and the
    /// plugins' values.
    pub config_dir: Option<PathBuf>,
    pub thumbnails_dir: Option<PathBuf>,
    /// The thumbnail cache's size in bytes, once measured.
    pub thumbnails_size: Option<u64>,
    /// How much it may hold (since 2027-01-02).
    pub thumbnail_limit: Limit,
    /// Theia's folder in the system's temporary folder, for files from
    /// trying settings (since 2026-12-22).
    pub temp_folder: PathBuf,
    /// What it holds, once measured.
    pub temp_usage: Option<Usage>,
}

#[cfg(test)]
impl About {
    /// The values on the approved boards, so views and screenshots don't
    /// change with the commit or the machine.
    pub fn test() -> Self {
        Self {
            build: Build {
                version: "0.2.0 (b5a8315)".to_owned(),
                branch: "design/recent-and-visits".to_owned(),
                built: "2026-12-22".to_owned(),
                debug: false,
            },
            reporter: Reporter::Windows,
            system: "Windows".to_owned(),
            graphics: Graphics {
                card: "NVIDIA GeForce RTX 5090".to_owned(),
                api: "DirectX 12",
                driver: "621.47".to_owned(),
                kind: None,
                choice: ApiChoice::Dx12,
            },
            surface: (SurfaceMode::ScRgb, wgpu::TextureFormat::Rgba16Float),
            hdr_enabled: Some(true),
            sdr_white_nits: Some(203.0),
            config_dir: Some(PathBuf::from(r"C:\Users\me\AppData\Roaming\Theia")),
            thumbnails_dir: Some(PathBuf::from(r"C:\Users\me\AppData\Local\Theia\thumbnails")),
            thumbnails_size: Some(386 << 20),
            thumbnail_limit: Ok(1),
            temp_folder: PathBuf::from(r"C:\Users\me\AppData\Local\Temp\Theia"),
            temp_usage: Some(Usage {
                files: 23,
                bytes: 118 << 20,
            }),
        }
    }
}

/// How a row's value is marked before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    None,
    /// The output's dot, as in the top bar.
    Output(Output),
    /// A warning icon, and the value in the warning tone.
    Warning,
}

/// One of About's rows: a name, its value and a note under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: &'static str,
    pub value: String,
    pub mark: Mark,
    /// Numbers and paths, in mono.
    pub mono: bool,
    pub note: String,
    /// A folder, for Open folder and Copy path.
    pub folder: Option<PathBuf>,
    /// The thumbnails' limit, to choose under the note.
    pub limit: Option<Limit>,
}

impl Row {
    fn new(name: &'static str, value: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            name,
            value: value.into(),
            mark: Mark::None,
            mono: false,
            note: note.into(),
            folder: None,
            limit: None,
        }
    }

    fn mono(self) -> Self {
        Self { mono: true, ..self }
    }

    fn marked(self, mark: Mark) -> Self {
        Self { mark, ..self }
    }
}

/// A heading and its rows.
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<Row>,
}

/// What the frame knows that About shows.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub output: Output,
    /// The display's peak as the system reports it.
    pub system_peak_nits: Option<f32>,
    /// The peak set in the Viewing tab, if any.
    pub peak_override: Option<f32>,
}

/// About's three sections: Theia, Display and graphics, Data locations.
pub fn sections(about: &About, shown: Shown) -> [Section; 3] {
    [
        Section {
            title: "Theia",
            rows: build_rows(&about.build),
        },
        Section {
            title: "Display and graphics",
            rows: display_rows(about, shown),
        },
        Section {
            title: "Data locations",
            rows: folder_rows(about),
        },
    ]
}

fn build_rows(build: &Build) -> Vec<Row> {
    let source = if !build.has_commit() {
        "Built without git, so the commit is unknown".to_owned()
    } else {
        let mut source = if build.branch.is_empty() {
            "From a commit on no branch".to_owned()
        } else {
            format!("From the branch {}", build.branch)
        };
        if build.dirty() {
            source.push_str(", with changes not committed yet");
        }
        source
    };
    let kind = if build.debug {
        Row::new(
            "Build",
            "Debug",
            "Images load several times slower. cargo build --release makes the fast one.",
        )
        .marked(Mark::Warning)
    } else {
        Row::new("Build", "Release", format!("Built on {}", build.built))
    };
    vec![Row::new("Version", &build.version, source).mono(), kind]
}

fn display_rows(about: &About, shown: Shown) -> Vec<Row> {
    let (mode, format) = about.surface;
    let mut output_note = surface_text(mode, format);
    let value = match shown.output {
        Output::ScRgb => "HDR",
        Output::Sdr => {
            output_note.push_str(". ");
            output_note.push_str(if about.hdr_enabled == Some(false) {
                about.reporter.hdr_off()
            } else {
                "The graphics card gave this window no HDR surface."
            });
            "SDR"
        }
    };
    let output = Row::new("Output", value, output_note).marked(Mark::Output(shown.output));
    let white = match about.sdr_white_nits {
        Some(nits) => Row::new("SDR white", nits_text(nits), about.reporter.sdr_white()).mono(),
        None => Row::new(
            "SDR white",
            "Not reported",
            format!("Theia starts at {DEFAULT_SDR_WHITE_NITS:.0} nits, the BT.2408 reference"),
        ),
    };
    let used = "gain maps and the charts use";
    let peak = match (shown.system_peak_nits, shown.peak_override) {
        _ if shown.output == Output::Sdr => match shown.system_peak_nits {
            Some(nits) => Row::new(
                "Peak",
                nits_text(nits),
                format!(
                    "{} Not used while the output is SDR.",
                    about.reporter.peak()
                ),
            )
            .mono(),
            None => Row::new("Peak", "Not reported", "Not used while the output is SDR."),
        },
        (Some(nits), None) => Row::new(
            "Peak",
            nits_text(nits),
            format!("{} Gain maps and the charts use it.", about.reporter.peak()),
        )
        .mono(),
        (Some(nits), Some(set)) => Row::new(
            "Peak",
            nits_text(nits),
            format!(
                "{} The Viewing tab sets {}, which {used}.",
                about.reporter.peak(),
                nits_text(set)
            ),
        )
        .mono(),
        (None, Some(set)) => Row::new(
            "Peak",
            "Not reported",
            format!("The Viewing tab sets {}, which {used}.", nits_text(set)),
        ),
        (None, None) => Row::new(
            "Peak",
            "Not reported",
            "Set it in the Viewing tab for gain maps and the charts.",
        ),
    };
    let graphics = &about.graphics;
    let mut card_note = format!("Driver {}", graphics.driver);
    if let Some(kind) = graphics.kind {
        card_note.push_str(". ");
        card_note.push_str(kind);
    }
    vec![
        output,
        white,
        peak,
        Row::new("Graphics card", &graphics.card, card_note),
        Row::new("Graphics API", graphics.api, api_note(&graphics.choice)),
    ]
}

/// What chose the graphics API: WGPU_BACKEND, Theia, or else wgpu itself.
/// On Windows Theia asks for DirectX 12, and the note says how to use
/// Vulkan; on Linux wgpu picks, and the note offers no choice, as on the
/// approved KDE board.
fn api_note(choice: &ApiChoice) -> String {
    const PICKED: &str = "Picked by wgpu, Theia's graphics library.";
    match choice {
        ApiChoice::Variable(value) => format!("Set by WGPU_BACKEND={value}."),
        ApiChoice::Dx12 => {
            "Theia asks for DirectX 12 on Windows. Set WGPU_BACKEND to vulkan to use Vulkan."
                .to_owned()
        }
        ApiChoice::NoDx12Card => format!("{PICKED} DirectX 12 found no graphics card."),
        ApiChoice::Wgpu => PICKED.to_owned(),
    }
}

fn folder_rows(about: &About) -> Vec<Row> {
    // On Linux "~" stands for the home folder, as Dolphin writes it; Copy
    // path copies it whole.
    let folder = |name, path: &Option<PathBuf>, note: String| match path {
        Some(path) => Row {
            folder: Some(path.clone()),
            ..Row::new(
                name,
                folder::home_as_tilde(&path.display().to_string()),
                note,
            )
            .mono()
        },
        None => Row::new(name, "None", "The system names no folder for it"),
    };
    vec![
        folder(
            "Library and settings",
            &about.config_dir,
            "The library's folders and Recent, the tools file, Theia's settings, and the plugins' \
             last settings"
                .to_owned(),
        ),
        Row {
            limit: Some(about.thumbnail_limit.clone()),
            ..folder(
                "Thumbnails",
                &about.thumbnails_dir,
                thumbnails_note(about.thumbnails_size, &about.thumbnail_limit),
            )
        },
        folder(
            "Temporary folder",
            &Some(about.temp_folder.clone()),
            temp_note(about.temp_usage),
        ),
    ]
}

/// What the thumbnails take, and when they go: at a start, so a lower
/// limit deletes nothing while Theia runs.
fn thumbnails_note(size: Option<u64>, limit: &Limit) -> String {
    const MISTAKE: &str = "The limit in settings.toml has a mistake, so nothing is deleted.";
    const FULL: &str = "When it's full, the ones used longest ago go first.";
    match (size, limit) {
        (Some(size), Err(_)) => format!("{}. {MISTAKE}", size_text(size)),
        (None, Err(_)) => MISTAKE.to_owned(),
        (Some(size), Ok(gb)) if size > gb.saturating_mul(1 << 30) => format!(
            "{}, over the limit. When Theia next starts, the ones used longest ago go.",
            size_text(size)
        ),
        (Some(size), Ok(gb)) => format!("{} of {gb} GB. {FULL}", size_text(size)),
        (None, Ok(gb)) => format!("Up to {gb} GB. {FULL}"),
    }
}

/// What the temporary folder holds, and that it empties itself.
fn temp_note(usage: Option<Usage>) -> String {
    const OLDER: &str = "Theia deletes the ones older than a week.";
    match usage {
        Some(Usage { files: 0, .. }) => {
            "Empty. Files from trying settings go here, and Theia deletes them after a week."
                .to_owned()
        }
        Some(Usage { files, bytes }) => format!(
            "{files} {}, {}, from trying settings. {OLDER}",
            if files == 1 { "file" } else { "files" },
            size_text(bytes)
        ),
        None => format!("Files from trying settings. {OLDER}"),
    }
}

/// The surface, for the output's note.
fn surface_text(mode: SurfaceMode, format: wgpu::TextureFormat) -> String {
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};
    match mode {
        SurfaceMode::ScRgb => "A 16-bit float surface in linear scRGB".to_owned(),
        SurfaceMode::Pq => "A 10-bit surface in BT.2100 PQ".to_owned(),
        SurfaceMode::SdrFallback => match format {
            Bgra8Unorm | Bgra8UnormSrgb | Rgba8Unorm | Rgba8UnormSrgb => {
                "An 8-bit surface in sRGB".to_owned()
            }
            other => format!("A surface in {other:?}, in SDR"),
        },
    }
}

fn nits_text(nits: f32) -> String {
    format!("{nits:.0} nits")
}

/// A size in the binary units Explorer counts in: "386 MB", "1 GB",
/// "2.5 MB".
pub fn size_text(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    if bytes >= GB {
        let tenths = (bytes * 10 + GB / 2) / GB;
        if tenths.is_multiple_of(10) {
            format!("{} GB", tenths / 10)
        } else {
            format!("{}.{} GB", tenths / 10, tenths % 10)
        }
    } else if bytes == 0 {
        "0 MB".to_owned()
    } else if bytes >= 10 * MB {
        format!("{} MB", (bytes + MB / 2) / MB)
    } else {
        let tenths = (bytes * 10 + MB / 2) / MB;
        format!("{}.{} MB", tenths / 10, tenths % 10)
    }
}

/// Copy details: the build and the display as text, one line a row.
pub fn details(about: &About, shown: Shown) -> String {
    let [theia, display, _] = sections(about, shown);
    let line = |row: &Row| format!("{}: {}. {}", row.name, row.value, row.note);
    let mut lines = vec!["Theia".to_owned()];
    lines.extend(theia.rows.iter().map(line));
    lines.push(format!("System: {}", about.system));
    lines.extend(display.rows.iter().map(line));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: Shown = Shown {
        output: Output::ScRgb,
        system_peak_nits: Some(1015.0),
        peak_override: None,
    };

    #[test]
    fn nvidia_numbers_its_driver_from_the_file_version() {
        assert_eq!(driver_version(0x10de, "32.0.16.2147", ""), "621.47");
        assert_eq!(driver_version(0x10de, "31.0.15.5222", ""), "552.22");
        assert_eq!(driver_version(0x10de, "30.0.15.1179", ""), "511.79");
        // Vulkan gives the number itself; others keep the file version.
        assert_eq!(driver_version(0x10de, "NVIDIA", "580.95.05"), "580.95.05");
        assert_eq!(
            driver_version(0x1002, "32.0.21030.2001", ""),
            "32.0.21030.2001"
        );
        assert_eq!(driver_version(0x10de, "", ""), "");
    }

    #[test]
    fn sizes_read_as_explorer_counts_them() {
        assert_eq!(size_text(0), "0 MB");
        assert_eq!(size_text(2_621_440), "2.5 MB");
        assert_eq!(size_text(386 << 20), "386 MB");
        assert_eq!(size_text(1 << 30), "1 GB");
        assert_eq!(size_text(3 << 29), "1.5 GB");
    }

    #[test]
    fn the_thumbnails_note_follows_the_limit() {
        let note = |size, limit| thumbnails_note(size, &limit);
        assert_eq!(
            note(Some(386 << 20), Ok(1)),
            "386 MB of 1 GB. When it's full, the ones used longest ago go first."
        );
        assert_eq!(
            note(None, Ok(10)),
            "Up to 10 GB. When it's full, the ones used longest ago go first."
        );
        assert_eq!(
            note(Some(5 << 30), Ok(1)),
            "5 GB, over the limit. When Theia next starts, the ones used longest ago go."
        );
        assert_eq!(
            note(Some(5 << 30), Err("no".to_owned())),
            "5 GB. The limit in settings.toml has a mistake, so nothing is deleted."
        );
    }

    /// The version names its commit and branch, and says when the build had
    /// changes not committed.
    #[test]
    fn the_version_says_where_it_comes_from() {
        let mut build = About::test().build;
        assert_eq!(
            build_rows(&build)[0].note,
            "From the branch design/recent-and-visits"
        );
        build.version = "0.2.0 (b5a8315-dirty)".to_owned();
        assert_eq!(
            build_rows(&build)[0].note,
            "From the branch design/recent-and-visits, with changes not committed yet"
        );
        build.branch.clear();
        assert_eq!(
            build_rows(&build)[0].note,
            "From a commit on no branch, with changes not committed yet"
        );
        build.version = "0.2.0".to_owned();
        assert_eq!(
            build_rows(&build)[0].note,
            "Built without git, so the commit is unknown"
        );
    }

    /// A debug build is flagged, as it is much slower.
    #[test]
    fn a_debug_build_is_flagged() {
        let mut build = About::test().build;
        let release = &build_rows(&build)[1];
        assert_eq!(
            (release.value.as_str(), release.mark),
            ("Release", Mark::None)
        );
        assert_eq!(release.note, "Built on 2026-12-22");
        build.debug = true;
        let debug = &build_rows(&build)[1];
        assert_eq!((debug.value.as_str(), debug.mark), ("Debug", Mark::Warning));
    }

    /// The peak's note says which peak gain maps and the charts use.
    #[test]
    fn the_peak_says_which_is_used() {
        let about = About::test();
        let note = |system_peak_nits, peak_override| {
            let shown = Shown {
                system_peak_nits,
                peak_override,
                ..SHOWN
            };
            let row = &display_rows(&about, shown)[2];
            format!("{}: {}", row.value, row.note)
        };
        assert_eq!(
            note(Some(1015.0), None),
            "1015 nits: As the display reports it. Gain maps and the charts use it."
        );
        assert_eq!(
            note(Some(1015.0), Some(800.0)),
            "1015 nits: As the display reports it. The Viewing tab sets 800 nits, which gain \
             maps and the charts use."
        );
        assert_eq!(
            note(None, None),
            "Not reported: Set it in the Viewing tab for gain maps and the charts."
        );
    }

    /// Copy details has the build and the display, and no folders: their
    /// paths hold the user's name.
    #[test]
    fn details_leave_out_the_folders() {
        let text = details(&About::test(), SHOWN);
        assert_eq!(
            text,
            "Theia\n\
             Version: 0.2.0 (b5a8315). From the branch design/recent-and-visits\n\
             Build: Release. Built on 2026-12-22\n\
             System: Windows\n\
             Output: HDR. A 16-bit float surface in linear scRGB\n\
             SDR white: 203 nits. Windows' SDR content brightness for this display\n\
             Peak: 1015 nits. As the display reports it. Gain maps and the charts use it.\n\
             Graphics card: NVIDIA GeForce RTX 5090. Driver 621.47\n\
             Graphics API: DirectX 12. Theia asks for DirectX 12 on Windows. Set WGPU_BACKEND \
             to vulkan to use Vulkan.\n"
        );
        assert!(!text.contains(r"Users\me"));
    }

    #[test]
    fn the_temporary_folder_says_what_it_holds() {
        let row = |usage| {
            let about = About {
                temp_usage: usage,
                ..About::test()
            };
            folder_rows(&about).pop().unwrap()
        };
        let folder = r"C:\Users\me\AppData\Local\Temp\Theia";
        let shown = row(Some(Usage {
            files: 23,
            bytes: 118 << 20,
        }));
        assert_eq!(
            (shown.name, shown.value.as_str(), shown.note.as_str()),
            (
                "Temporary folder",
                folder,
                "23 files, 118 MB, from trying settings. Theia deletes the ones older than a \
                 week."
            )
        );
        assert_eq!(shown.folder, Some(PathBuf::from(folder)));
        assert_eq!(
            row(Some(Usage {
                files: 1,
                bytes: 5 << 19
            }))
            .note,
            "1 file, 2.5 MB, from trying settings. Theia deletes the ones older than a week."
        );
        assert_eq!(
            row(Some(Usage::default())).note,
            "Empty. Files from trying settings go here, and Theia deletes them after a week."
        );
        assert_eq!(
            row(None).note,
            "Files from trying settings. Theia deletes the ones older than a week."
        );
    }

    #[test]
    fn the_surface_is_named_for_its_kind() {
        let about = About {
            surface: (SurfaceMode::Pq, wgpu::TextureFormat::Rgb10a2Unorm),
            ..About::test()
        };
        assert_eq!(
            display_rows(&about, SHOWN)[0].note,
            "A 10-bit surface in BT.2100 PQ"
        );
        let sdr = About {
            surface: (
                SurfaceMode::SdrFallback,
                wgpu::TextureFormat::Bgra8UnormSrgb,
            ),
            ..About::test()
        };
        let shown = Shown {
            output: Output::Sdr,
            ..SHOWN
        };
        let row = &display_rows(&sdr, shown)[0];
        assert_eq!(
            (row.value.as_str(), row.note.as_str()),
            (
                "SDR",
                "An 8-bit surface in sRGB. The graphics card gave this window no HDR surface."
            )
        );
        // With HDR off, the note says where to turn it on, and the peak
        // isn't used.
        let off = About {
            hdr_enabled: Some(false),
            ..About::test()
        };
        let rows = display_rows(&off, shown);
        assert_eq!(
            rows[0].note,
            "A 16-bit float surface in linear scRGB. Use HDR is off for this display in \
             Windows' display settings."
        );
        assert_eq!(
            rows[2].note,
            "As the display reports it. Not used while the output is SDR."
        );
    }

    /// The API has a row of its own, after the card, saying what chose
    /// it.
    #[test]
    fn the_api_says_what_chose_it() {
        let api = |api: &'static str, choice: ApiChoice| {
            let about = About {
                graphics: Graphics {
                    api,
                    choice,
                    ..About::test().graphics
                },
                ..About::test()
            };
            let rows = display_rows(&about, SHOWN);
            let row = rows.last().unwrap();
            assert_eq!(row.name, "Graphics API");
            format!("{}: {}", row.value, row.note)
        };
        assert_eq!(
            api("DirectX 12", ApiChoice::Dx12),
            "DirectX 12: Theia asks for DirectX 12 on Windows. Set WGPU_BACKEND to vulkan to \
             use Vulkan."
        );
        assert_eq!(
            api("Vulkan", ApiChoice::Variable("vulkan".to_owned())),
            "Vulkan: Set by WGPU_BACKEND=vulkan."
        );
        assert_eq!(
            api("OpenGL", ApiChoice::NoDx12Card),
            "OpenGL: Picked by wgpu, Theia's graphics library. DirectX 12 found no graphics \
             card."
        );
        assert_eq!(
            api("Vulkan", ApiChoice::Wgpu),
            "Vulkan: Picked by wgpu, Theia's graphics library."
        );
    }
}
